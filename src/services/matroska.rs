//! Pure-Rust Matroska (MKV) subtitle track probing and extraction.
//!
//! Files are processed as a bounded-memory stream. Only text subtitle tracks
//! can be selected; image-based subtitle tracks are reported as unsupported.
//! Nothing is persisted.

use std::collections::HashMap;
use std::io::{self, Read};

use flate2::read::ZlibDecoder;
use mkv_element::io::blocking_impl::ReadFrom;
use mkv_element::prelude::*;
use mkv_element::Lacer;

use crate::services::subtitles::{clean_subtitle_line, decode_subtitle_bytes, SubtitleCue};

const SUBTITLE_TRACK_TYPE: u64 = 17;
const DEFAULT_TIMESTAMP_SCALE_NS: u64 = 1_000_000;
const DEFAULT_SUBTITLE_MS: i64 = 3_000;

const MAX_TRACKS_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_INFO_BODY_BYTES: usize = 1024 * 1024;
const MAX_SUBTITLE_BLOCK_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SUBTITLE_FRAME_BYTES: usize = 4 * 1024 * 1024;
const MAX_SUBTITLE_TEXT_BYTES: usize = 16 * 1024 * 1024;
const MAX_CUES_PER_TRACK: usize = 100_000;

/// Result of probing an MKV prefix for subtitle tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MkvProbe {
    /// The track list was found and parsed.
    Tracks(Vec<MkvTrackInfo>),
    /// The supplied prefix ended before the track list was complete.
    Incomplete,
}

/// Why a subtitle track cannot be used interactively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MkvUnsupportedReason {
    /// PGS, VobSub, or another bitmap subtitle format.
    ImageSubtitle,
    /// A text subtitle codec this parser does not decode.
    UnsupportedCodec,
    /// Compressed or encrypted subtitle data other than plain zlib blocks.
    UnsupportedCompression,
}

impl MkvUnsupportedReason {
    /// Stable client-facing identifier for the reason.
    pub fn kind(self) -> &'static str {
        match self {
            MkvUnsupportedReason::ImageSubtitle => "image_subtitle",
            MkvUnsupportedReason::UnsupportedCodec => "unsupported_codec",
            MkvUnsupportedReason::UnsupportedCompression => "unsupported_compression",
        }
    }
}

/// Metadata for one subtitle track found in an MKV file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MkvTrackInfo {
    pub track_number: u64,
    pub codec: String,
    pub language: Option<String>,
    pub name: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    pub unsupported: Option<MkvUnsupportedReason>,
}

/// Parsed primary and translation subtitle cues extracted from an MKV stream.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MkvExtraction {
    pub tracks: Vec<MkvTrackInfo>,
    pub primary: Option<Vec<SubtitleCue>>,
    pub translation: Option<Vec<SubtitleCue>>,
}

/// Errors during MKV probing or extraction.
#[derive(Debug, thiserror::Error)]
pub enum MkvError {
    #[error("the MKV data ended before the track list was complete")]
    Truncated,
    #[error("the MKV file is not valid: {0}")]
    Invalid(String),
    #[error("the MKV file exceeds the {0} limit")]
    Limit(&'static str),
    #[error("MKV subtitle track {0} was not found")]
    TrackNotFound(u64),
    #[error("MKV subtitle track {0} is not a supported text subtitle track")]
    UnsupportedTrack(u64),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

/// Probes a prefix of an MKV file for its subtitle tracks.
pub fn probe_mkv_tracks(bytes: &[u8]) -> Result<MkvProbe, MkvError> {
    let mut reader = bytes;
    let mut ctx = ScanContext::new(ScanMode::Probe);
    match scan(&mut reader, &mut ctx, true) {
        Ok(()) => {
            let tracks = ctx
                .tracks
                .as_ref()
                .map(|tracks| track_infos(tracks))
                .unwrap_or_default();
            Ok(MkvProbe::Tracks(tracks))
        }
        Err(MkvError::Truncated) => Ok(MkvProbe::Incomplete),
        Err(error) => Err(error),
    }
}

/// Extracts the requested primary and/or translation subtitle tracks from a
/// complete MKV stream. At least one track number must be provided.
pub fn extract_mkv_subtitles<R: Read>(
    mut reader: R,
    primary: Option<u64>,
    translation: Option<u64>,
) -> Result<MkvExtraction, MkvError> {
    if primary.is_none() && translation.is_none() {
        return Err(MkvError::Invalid(
            "choose at least one subtitle track".to_string(),
        ));
    }
    if primary.is_some() && primary == translation {
        return Err(MkvError::Invalid(
            "the same subtitle track cannot fill both slots".to_string(),
        ));
    }

    let mut ctx = ScanContext::new(ScanMode::Extract {
        primary,
        translation,
    });
    scan(&mut reader, &mut ctx, false)?;
    let internal_tracks = ctx
        .tracks
        .as_ref()
        .ok_or_else(|| MkvError::Invalid("the MKV file has no track list".to_string()))?;
    let tracks = track_infos(internal_tracks);
    let scale = ctx.timestamp_scale_ns;

    let mut result = MkvExtraction {
        tracks,
        primary: primary.map(|_| Vec::new()),
        translation: translation.map(|_| Vec::new()),
    };
    for selected in ctx.selected.into_values() {
        let cues = finalize_cues(selected.cues, scale, selected.default_duration_ns);
        if selected.primary {
            result.primary = Some(cues);
        } else if selected.translation {
            result.translation = Some(cues);
        }
    }
    Ok(result)
}

#[derive(Debug, Clone)]
enum TrackDecoder {
    Utf8,
    Ass {
        field_count: usize,
        text_index: usize,
    },
    WebVtt,
    Unsupported(MkvUnsupportedReason),
}

#[derive(Debug, Clone)]
struct InternalTrack {
    info: MkvTrackInfo,
    decoder: TrackDecoder,
    zlib: bool,
    default_duration_ns: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingCue {
    start_ticks: i64,
    duration_ticks: Option<u64>,
    lines: Vec<String>,
}

#[derive(Debug, Clone)]
struct SelectedTrack {
    decoder: TrackDecoder,
    zlib: bool,
    default_duration_ns: u64,
    primary: bool,
    translation: bool,
    cues: Vec<PendingCue>,
}

#[derive(Debug, Clone, Copy)]
enum ScanMode {
    Probe,
    Extract {
        primary: Option<u64>,
        translation: Option<u64>,
    },
}

struct ScanContext {
    mode: ScanMode,
    timestamp_scale_ns: u64,
    cluster_timestamp_ticks: i64,
    tracks: Option<Vec<InternalTrack>>,
    selected: HashMap<u64, SelectedTrack>,
    pending_header: Option<Header>,
    total_text_bytes: usize,
}

impl ScanContext {
    fn new(mode: ScanMode) -> Self {
        Self {
            mode,
            timestamp_scale_ns: DEFAULT_TIMESTAMP_SCALE_NS,
            cluster_timestamp_ticks: 0,
            tracks: None,
            selected: HashMap::new(),
            pending_header: None,
            total_text_bytes: 0,
        }
    }
}

fn track_infos(tracks: &[InternalTrack]) -> Vec<MkvTrackInfo> {
    tracks.iter().map(|track| track.info.clone()).collect()
}

fn scan<R: Read>(
    reader: &mut R,
    ctx: &mut ScanContext,
    stop_after_tracks: bool,
) -> Result<(), MkvError> {
    let ebml = read_header(reader)?.ok_or(MkvError::Truncated)?;
    if ebml.id != Ebml::ID {
        return Err(MkvError::Invalid(
            "the file is not an EBML/Matroska file".to_string(),
        ));
    }
    skip_known_body(reader, &ebml, "EBML header")?;

    let segment = loop {
        match read_header(reader)? {
            Some(header) if header.id == Segment::ID => break header,
            Some(header) => skip_known_body(reader, &header, "top-level element")?,
            None => return Err(MkvError::Truncated),
        }
    };

    if segment.size.is_unknown {
        parse_segment_children(reader, ctx, stop_after_tracks)?;
        if stop_after_tracks && ctx.tracks.is_none() {
            // An unknown-size segment has no definitive end; a larger prefix
            // may still contain the track list.
            return Err(MkvError::Truncated);
        }
    } else {
        let mut limited = LimitedReader::new(reader, segment.size.value);
        parse_segment_children(&mut limited, ctx, stop_after_tracks)?;
        if stop_after_tracks && ctx.tracks.is_none() {
            return Err(MkvError::Invalid(
                "the MKV file has no track list".to_string(),
            ));
        }
    }
    Ok(())
}

fn parse_segment_children<R: Read>(
    reader: &mut R,
    ctx: &mut ScanContext,
    stop_after_tracks: bool,
) -> Result<(), MkvError> {
    loop {
        let header = match ctx.pending_header.take() {
            Some(header) => header,
            None => match read_header(reader)? {
                Some(header) => header,
                None => break,
            },
        };

        if header.id == Tracks::ID {
            if ctx.tracks.is_some() {
                skip_known_body(reader, &header, "Tracks")?;
            } else {
                parse_tracks(reader, &header, ctx)?;
            }
            if stop_after_tracks {
                return Ok(());
            }
        } else if header.id == Info::ID {
            if stop_after_tracks {
                skip_known_body(reader, &header, "Info")?;
            } else {
                parse_info(reader, &header, ctx)?;
            }
        } else if header.id == Cluster::ID {
            if stop_after_tracks {
                if header.size.is_unknown {
                    parse_cluster(reader, &header, ctx)?;
                } else {
                    skip_known_body(reader, &header, "Cluster")?;
                }
            } else if ctx.tracks.is_none() {
                return Err(MkvError::Invalid(
                    "the MKV track list must appear before media data".to_string(),
                ));
            } else {
                parse_cluster(reader, &header, ctx)?;
            }
        } else {
            skip_known_body(reader, &header, "Matroska element")?;
        }
    }
    Ok(())
}

fn parse_tracks<R: Read>(
    reader: &mut R,
    header: &Header,
    ctx: &mut ScanContext,
) -> Result<(), MkvError> {
    let body = read_known_body(reader, header, MAX_TRACKS_BODY_BYTES, "MKV track list")?;
    let tracks: Tracks = decode_typed(&body)?;
    let mut internal = Vec::new();
    for entry in &tracks.track_entry {
        if *entry.track_type == SUBTITLE_TRACK_TYPE {
            internal.push(build_internal_track(entry));
        }
    }
    ctx.tracks = Some(internal);

    if let ScanMode::Extract {
        primary,
        translation,
    } = ctx.mode
    {
        if let Some(number) = primary {
            select_track(ctx, number, true, false)?;
        }
        if let Some(number) = translation {
            select_track(ctx, number, false, true)?;
        }
    }
    Ok(())
}

fn select_track(
    ctx: &mut ScanContext,
    number: u64,
    primary: bool,
    translation: bool,
) -> Result<(), MkvError> {
    let track = ctx
        .tracks
        .as_ref()
        .and_then(|tracks| {
            tracks
                .iter()
                .find(|track| track.info.track_number == number)
        })
        .cloned()
        .ok_or(MkvError::TrackNotFound(number))?;
    if track.info.unsupported.is_some() || matches!(track.decoder, TrackDecoder::Unsupported(_)) {
        return Err(MkvError::UnsupportedTrack(number));
    }
    let selected = ctx.selected.entry(number).or_insert_with(|| SelectedTrack {
        decoder: track.decoder,
        zlib: track.zlib,
        default_duration_ns: track.default_duration_ns,
        primary: false,
        translation: false,
        cues: Vec::new(),
    });
    if primary {
        selected.primary = true;
    }
    if translation {
        selected.translation = true;
    }
    Ok(())
}

fn parse_info<R: Read>(
    reader: &mut R,
    header: &Header,
    ctx: &mut ScanContext,
) -> Result<(), MkvError> {
    let body = read_known_body(reader, header, MAX_INFO_BODY_BYTES, "MKV info section")?;
    let info: Info = decode_typed(&body)?;
    let scale = *info.timestamp_scale;
    if scale > 0 {
        ctx.timestamp_scale_ns = scale;
    }
    Ok(())
}

fn parse_cluster<R: Read>(
    reader: &mut R,
    header: &Header,
    ctx: &mut ScanContext,
) -> Result<(), MkvError> {
    ctx.cluster_timestamp_ticks = 0;
    if header.size.is_unknown {
        loop {
            let Some(child) = read_header(reader)? else {
                break;
            };
            if is_top_level_id(child.id) {
                ctx.pending_header = Some(child);
                break;
            }
            handle_cluster_child(reader, &child, ctx)?;
        }
    } else {
        let mut limited = LimitedReader::new(reader, header.size.value);
        while let Some(child) = read_header(&mut limited)? {
            handle_cluster_child(&mut limited, &child, ctx)?;
        }
    }
    Ok(())
}

fn handle_cluster_child<R: Read>(
    reader: &mut R,
    header: &Header,
    ctx: &mut ScanContext,
) -> Result<(), MkvError> {
    if header.id == Timestamp::ID {
        if header.size.is_unknown || header.size.value > 8 {
            return Err(MkvError::Invalid(
                "invalid MKV cluster timestamp".to_string(),
            ));
        }
        let body = read_small_body(reader, header)?;
        let timestamp: Timestamp = decode_typed(&body)?;
        ctx.cluster_timestamp_ticks = i64::try_from(*timestamp)
            .map_err(|_| MkvError::Invalid("MKV cluster timestamp is too large".to_string()))?;
    } else if header.id == SimpleBlock::ID {
        if header.size.is_unknown {
            return Err(MkvError::Invalid(
                "a SimpleBlock has an unknown size".to_string(),
            ));
        }
        if let Some((track, relative, lacing, payload)) =
            read_block_if_selected(reader, header.size.value, ctx)?
        {
            collect_block_frames(ctx, track, relative, lacing, &payload, None)?;
        }
    } else if header.id == BlockGroup::ID {
        parse_block_group(reader, header, ctx)?;
    } else {
        skip_known_body(reader, header, "cluster child")?;
    }
    Ok(())
}

fn parse_block_group<R: Read>(
    reader: &mut R,
    header: &Header,
    ctx: &mut ScanContext,
) -> Result<(), MkvError> {
    if header.size.is_unknown {
        return Err(MkvError::Invalid(
            "a BlockGroup has an unknown size".to_string(),
        ));
    }
    let mut limited = LimitedReader::new(reader, header.size.value);
    let mut block: Option<(u64, i16, u8, Vec<u8>)> = None;
    let mut duration: Option<u64> = None;

    while let Some(child) = read_header(&mut limited)? {
        if child.id == Block::ID {
            if child.size.is_unknown {
                return Err(MkvError::Invalid("a Block has an unknown size".to_string()));
            }
            if let Some(decoded) = read_block_if_selected(&mut limited, child.size.value, ctx)? {
                block = Some(decoded);
            }
        } else if child.id == BlockDuration::ID {
            if child.size.is_unknown || child.size.value > 8 {
                return Err(MkvError::Invalid("invalid MKV block duration".to_string()));
            }
            let body = read_small_body(&mut limited, &child)?;
            let parsed: BlockDuration = decode_typed(&body)?;
            duration = Some(*parsed);
        } else {
            skip_known_body(&mut limited, &child, "block group child")?;
        }
    }

    if let Some((track, relative, lacing, payload)) = block {
        collect_block_frames(ctx, track, relative, lacing, &payload, duration)?;
    }
    Ok(())
}

fn read_block_if_selected<R: Read>(
    reader: &mut R,
    size: u64,
    ctx: &ScanContext,
) -> Result<Option<(u64, i16, u8, Vec<u8>)>, MkvError> {
    if size < 4 {
        return Err(MkvError::Invalid("invalid MKV block size".to_string()));
    }
    let prefix_len = size.min(12) as usize;
    let mut prefix = vec![0u8; prefix_len];
    read_exact_mapped(reader, &mut prefix)?;
    let (track_number, relative_timestamp, flags, header_len) = decode_block_header(&prefix)?;
    if header_len as u64 > size {
        return Err(MkvError::Invalid(
            "the MKV block header is shorter than its track and timestamp fields".to_string(),
        ));
    }

    if !ctx.selected.contains_key(&track_number) {
        skip_bytes(reader, size - prefix_len as u64)?;
        return Ok(None);
    }
    if size > MAX_SUBTITLE_BLOCK_BYTES {
        return Err(MkvError::Limit("subtitle block"));
    }

    let mut full = Vec::with_capacity(size as usize);
    full.extend_from_slice(&prefix);
    let remaining = size - prefix_len as u64;
    if remaining > 0 {
        let start = full.len();
        full.resize(start + remaining as usize, 0);
        read_exact_mapped(reader, &mut full[start..])?;
    }
    let lacing = (flags >> 1) & 0x03;
    let payload = full[header_len..].to_vec();
    Ok(Some((track_number, relative_timestamp, lacing, payload)))
}

fn decode_block_header(prefix: &[u8]) -> Result<(u64, i16, u8, usize), MkvError> {
    let first = *prefix
        .first()
        .ok_or_else(|| MkvError::Invalid("empty MKV block".to_string()))?;
    if first == 0 {
        return Err(MkvError::Invalid(
            "invalid track number in MKV block".to_string(),
        ));
    }
    let track_vint_len = first.leading_zeros() as usize + 1;
    if prefix.len() < track_vint_len + 3 {
        return Err(MkvError::Invalid("truncated MKV block header".to_string()));
    }
    let mut slice = prefix;
    let track = VInt64::read_from(&mut slice).map_err(map_mkv_error)?;
    if track.is_unknown || track.value == 0 {
        return Err(MkvError::Invalid(
            "invalid track number in MKV block".to_string(),
        ));
    }
    let relative_timestamp = i16::from_be_bytes([slice[0], slice[1]]);
    let flags = slice[2];
    let header_len = prefix.len() - slice.len() + 3;
    Ok((track.value, relative_timestamp, flags, header_len))
}

fn collect_block_frames(
    ctx: &mut ScanContext,
    track_number: u64,
    relative_timestamp: i16,
    lacing: u8,
    payload: &[u8],
    duration_ticks: Option<u64>,
) -> Result<(), MkvError> {
    let Some((decoder, zlib)) = ctx
        .selected
        .get(&track_number)
        .map(|track| (track.decoder.clone(), track.zlib))
    else {
        return Ok(());
    };
    if matches!(decoder, TrackDecoder::Unsupported(_)) {
        return Ok(());
    }

    let frames = delace_frames(lacing, payload)?;
    let start_ticks = ctx
        .cluster_timestamp_ticks
        .checked_add(relative_timestamp as i64)
        .ok_or_else(|| MkvError::Invalid("MKV subtitle timestamp overflow".to_string()))?;

    let mut new_cues = Vec::new();
    for frame in frames {
        if frame.is_empty() {
            continue;
        }
        let decompressed = if zlib {
            let mut out = Vec::new();
            let mut limited = ZlibDecoder::new(frame).take((MAX_SUBTITLE_FRAME_BYTES as u64) + 1);
            limited.read_to_end(&mut out).map_err(|_| {
                MkvError::Invalid("compressed subtitle data is invalid".to_string())
            })?;
            if out.len() > MAX_SUBTITLE_FRAME_BYTES {
                return Err(MkvError::Limit("subtitle frame"));
            }
            Some(out)
        } else {
            None
        };
        let bytes = decompressed.as_deref().unwrap_or(frame);
        let lines = decode_subtitle_frame(&decoder, bytes);
        if lines.is_empty() {
            continue;
        }
        let text_bytes: usize = lines.iter().map(String::len).sum();
        ctx.total_text_bytes = ctx.total_text_bytes.saturating_add(text_bytes);
        if ctx.total_text_bytes > MAX_SUBTITLE_TEXT_BYTES {
            return Err(MkvError::Limit("subtitle text"));
        }
        new_cues.push(PendingCue {
            start_ticks,
            duration_ticks,
            lines,
        });
    }

    let selected = ctx
        .selected
        .get_mut(&track_number)
        .expect("selected track exists");
    for cue in new_cues {
        if selected.cues.len() >= MAX_CUES_PER_TRACK {
            return Err(MkvError::Limit("subtitle cues"));
        }
        selected.cues.push(cue);
    }
    Ok(())
}

fn delace_frames(lacing: u8, payload: &[u8]) -> Result<Vec<&[u8]>, MkvError> {
    match lacing {
        0 => Ok(vec![payload]),
        1 => Lacer::Xiph
            .delace(payload)
            .map_err(|error| MkvError::Invalid(format!("invalid Xiph subtitle lacing: {error}"))),
        2 => Lacer::FixedSize
            .delace(payload)
            .map_err(|error| MkvError::Invalid(format!("invalid fixed subtitle lacing: {error}"))),
        _ => Lacer::Ebml
            .delace(payload)
            .map_err(|error| MkvError::Invalid(format!("invalid EBML subtitle lacing: {error}"))),
    }
}

fn build_internal_track(entry: &TrackEntry) -> InternalTrack {
    let codec = entry.codec_id.0.clone();
    let language = entry
        .language_bcp47
        .as_ref()
        .map(|value| value.0.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            let language = entry.language.0.trim();
            (!language.is_empty()).then(|| language.to_string())
        });
    let name = entry
        .name
        .as_ref()
        .map(|value| value.0.trim().to_string())
        .filter(|value| !value.is_empty());

    let decoder = match codec.as_str() {
        "S_TEXT/UTF8" | "S_TEXT/ASCII" => TrackDecoder::Utf8,
        "S_TEXT/ASS" | "S_TEXT/SSA" => {
            let (field_count, text_index) =
                ass_event_format(entry.codec_private.as_ref().map(|private| &private.0[..]));
            TrackDecoder::Ass {
                field_count,
                text_index,
            }
        }
        "S_TEXT/WEBVTT" => TrackDecoder::WebVtt,
        _ if is_image_subtitle_codec(&codec) => {
            TrackDecoder::Unsupported(MkvUnsupportedReason::ImageSubtitle)
        }
        _ => TrackDecoder::Unsupported(MkvUnsupportedReason::UnsupportedCodec),
    };
    let compression = detect_zlib(entry);

    let (zlib, unsupported) = match (&decoder, compression) {
        (TrackDecoder::Unsupported(reason), _) => (false, Some(*reason)),
        (_, Err(())) => (false, Some(MkvUnsupportedReason::UnsupportedCompression)),
        (_, Ok(zlib)) => (zlib, None),
    };

    InternalTrack {
        info: MkvTrackInfo {
            track_number: *entry.track_number,
            codec,
            language,
            name,
            is_default: *entry.flag_default != 0,
            is_forced: *entry.flag_forced != 0,
            unsupported,
        },
        decoder,
        zlib,
        default_duration_ns: entry
            .default_duration
            .as_ref()
            .map(|value| **value)
            .unwrap_or(0),
    }
}

fn is_image_subtitle_codec(codec: &str) -> bool {
    matches!(
        codec,
        "S_HDMV/PGS" | "S_VOBSUB" | "S_HDMV/TEXTST" | "S_IMAGE/BMP" | "S_DVBSUB" | "S_ARIBSUB"
    )
}

fn detect_zlib(entry: &TrackEntry) -> Result<bool, ()> {
    let Some(encodings) = &entry.content_encodings else {
        return Ok(false);
    };
    if encodings.content_encoding.is_empty() {
        return Ok(false);
    }
    if encodings.content_encoding.len() != 1 {
        return Err(());
    }
    let encoding = &encodings.content_encoding[0];
    if *encoding.content_encoding_type != 0 || encoding.content_encryption.is_some() {
        return Err(());
    }
    if *encoding.content_encoding_scope != 1 {
        return Err(());
    }
    let Some(compression) = &encoding.content_compression else {
        return Err(());
    };
    if *compression.content_comp_algo != 0 {
        return Err(());
    }
    Ok(true)
}

fn ass_event_format(codec_private: Option<&[u8]>) -> (usize, usize) {
    const DEFAULT_FORMAT: (usize, usize) = (10, 9);
    let Some(bytes) = codec_private else {
        return DEFAULT_FORMAT;
    };
    let text = decode_subtitle_bytes(bytes);
    let mut in_events = false;
    for raw_line in text.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.starts_with('[') && line.ends_with(']') {
            in_events = line.eq_ignore_ascii_case("[events]");
            continue;
        }
        if !in_events {
            continue;
        }
        let Some(rest) = strip_prefix_ignore_case(line, "Format:") else {
            continue;
        };
        let fields: Vec<&str> = rest.split(',').map(str::trim).collect();
        if let Some(text_index) = fields
            .iter()
            .position(|field| field.eq_ignore_ascii_case("Text"))
        {
            if text_index < fields.len() {
                return (fields.len(), text_index);
            }
        }
    }
    DEFAULT_FORMAT
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    if text.len() >= prefix.len()
        && text.is_char_boundary(prefix.len())
        && text[..prefix.len()].eq_ignore_ascii_case(prefix)
    {
        Some(&text[prefix.len()..])
    } else {
        None
    }
}

fn decode_subtitle_frame(decoder: &TrackDecoder, bytes: &[u8]) -> Vec<String> {
    match decoder {
        TrackDecoder::Utf8 => clean_text_lines(&decode_subtitle_bytes(bytes)),
        TrackDecoder::WebVtt => clean_vtt_lines(&decode_subtitle_bytes(bytes)),
        TrackDecoder::Ass {
            field_count,
            text_index,
        } => ass_lines(&decode_subtitle_bytes(bytes), *field_count, *text_index),
        TrackDecoder::Unsupported(_) => Vec::new(),
    }
}

fn clean_text_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for raw_line in text.lines() {
        let cleaned = clean_subtitle_line(raw_line);
        if !cleaned.is_empty() {
            lines.push(cleaned);
        }
    }
    lines
}

fn clean_vtt_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty()
            || trimmed.starts_with("WEBVTT")
            || trimmed.starts_with("NOTE")
            || trimmed.contains("-->")
        {
            continue;
        }
        let cleaned = clean_subtitle_line(trimmed);
        if !cleaned.is_empty() {
            lines.push(cleaned);
        }
    }
    lines
}

fn ass_lines(text: &str, field_count: usize, text_index: usize) -> Vec<String> {
    let field_count = field_count.max(text_index + 1);
    let mut lines = Vec::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim_start_matches('\u{feff}').trim_start();
        let Some(rest) = strip_prefix_ignore_case(trimmed, "Dialogue:") else {
            continue;
        };
        let fields: Vec<&str> = rest.trim_start().splitn(field_count, ',').collect();
        let Some(text_field) = fields.get(text_index) else {
            continue;
        };
        let with_breaks = text_field
            .replace("\\N", "\n")
            .replace("\\n", "\n")
            .replace("\\h", " ");
        for line in with_breaks.lines() {
            let cleaned = clean_subtitle_line(line);
            if !cleaned.is_empty() {
                lines.push(cleaned);
            }
        }
    }
    lines
}

fn finalize_cues(
    mut pending: Vec<PendingCue>,
    timestamp_scale_ns: u64,
    default_duration_ns: u64,
) -> Vec<SubtitleCue> {
    pending.sort_by_key(|cue| cue.start_ticks);
    let scale = if timestamp_scale_ns == 0 {
        DEFAULT_TIMESTAMP_SCALE_NS
    } else {
        timestamp_scale_ns
    };
    let default_ms = (default_duration_ns / 1_000_000) as i64;
    let starts: Vec<i64> = pending
        .iter()
        .map(|cue| ticks_to_ms(cue.start_ticks, scale).max(0))
        .collect();
    let mut cues = Vec::with_capacity(pending.len());
    for (index, pending_cue) in pending.into_iter().enumerate() {
        let start_ms = starts[index];
        let next_start = starts[index + 1..]
            .iter()
            .copied()
            .find(|&start| start > start_ms);
        let explicit_end = pending_cue.duration_ticks.and_then(|duration| {
            let duration_ms = ticks_to_ms(i64::try_from(duration).unwrap_or(i64::MAX), scale);
            (duration_ms > 0).then(|| start_ms.saturating_add(duration_ms))
        });
        let mut end_ms = explicit_end.unwrap_or_else(|| {
            if default_ms > 0 {
                start_ms.saturating_add(default_ms)
            } else if let Some(next) = next_start {
                next
            } else {
                start_ms.saturating_add(DEFAULT_SUBTITLE_MS)
            }
        });
        if end_ms <= start_ms {
            end_ms = next_start
                .filter(|&next| next > start_ms)
                .unwrap_or_else(|| start_ms.saturating_add(DEFAULT_SUBTITLE_MS));
        }
        if end_ms <= start_ms {
            end_ms = start_ms.saturating_add(DEFAULT_SUBTITLE_MS);
        }
        cues.push(SubtitleCue {
            start_ms,
            end_ms,
            lines: pending_cue.lines,
        });
    }
    cues
}

fn ticks_to_ms(ticks: i64, scale_ns: u64) -> i64 {
    let ms = (ticks as i128) * (scale_ns as i128) / 1_000_000i128;
    ms.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

fn is_top_level_id(id: VInt64) -> bool {
    [
        Segment::ID,
        SeekHead::ID,
        Info::ID,
        Tracks::ID,
        Cluster::ID,
        Cues::ID,
        Attachments::ID,
        Chapters::ID,
        Tags::ID,
    ]
    .contains(&id)
}

fn decode_typed<T: Element>(body: &[u8]) -> Result<T, MkvError> {
    let mut slice = body;
    T::decode_body(&mut slice).map_err(map_mkv_error)
}

fn map_mkv_error(error: mkv_element::Error) -> MkvError {
    match error {
        mkv_element::Error::Io(error) => classify_io(error),
        other => MkvError::Invalid(other.to_string()),
    }
}

fn classify_io(error: io::Error) -> MkvError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        MkvError::Truncated
    } else {
        MkvError::Io(error)
    }
}

fn read_small_body<R: Read>(reader: &mut R, header: &Header) -> Result<Vec<u8>, MkvError> {
    if header.size.is_unknown || header.size.value > 64 {
        return Err(MkvError::Invalid(
            "a Matroska metadata element is too large".to_string(),
        ));
    }
    let size = header.size.value as usize;
    let mut body = vec![0u8; size];
    read_exact_mapped(reader, &mut body)?;
    Ok(body)
}

fn read_known_body<R: Read>(
    reader: &mut R,
    header: &Header,
    max_bytes: usize,
    label: &'static str,
) -> Result<Vec<u8>, MkvError> {
    if header.size.is_unknown {
        return Err(MkvError::Invalid(format!(
            "the {label} has an unknown size"
        )));
    }
    if header.size.value > max_bytes as u64 {
        return Err(MkvError::Limit(label));
    }
    let mut body = vec![0u8; header.size.value as usize];
    read_exact_mapped(reader, &mut body)?;
    Ok(body)
}

fn skip_known_body<R: Read>(
    reader: &mut R,
    header: &Header,
    label: &'static str,
) -> Result<(), MkvError> {
    if header.size.is_unknown {
        return Err(MkvError::Invalid(format!(
            "the {label} has an unknown size"
        )));
    }
    skip_bytes(reader, header.size.value)
}

fn skip_bytes<R: Read>(reader: &mut R, mut remaining: u64) -> Result<(), MkvError> {
    let mut buffer = [0u8; 16 * 1024];
    while remaining > 0 {
        let wanted = remaining.min(buffer.len() as u64) as usize;
        let read = read_some(reader, &mut buffer[..wanted])?;
        if read == 0 {
            return Err(MkvError::Truncated);
        }
        remaining -= read as u64;
    }
    Ok(())
}

fn read_exact_mapped<R: Read>(reader: &mut R, mut buffer: &mut [u8]) -> Result<(), MkvError> {
    while !buffer.is_empty() {
        let read = read_some(reader, buffer)?;
        if read == 0 {
            return Err(MkvError::Truncated);
        }
        buffer = &mut buffer[read..];
    }
    Ok(())
}

fn read_some<R: Read>(reader: &mut R, buffer: &mut [u8]) -> Result<usize, MkvError> {
    loop {
        match reader.read(buffer) {
            Ok(read) => return Ok(read),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(classify_io(error)),
        }
    }
}

fn read_byte_required<R: Read>(reader: &mut R) -> Result<u8, MkvError> {
    let mut byte = [0u8; 1];
    read_exact_mapped(reader, &mut byte)?;
    Ok(byte[0])
}

fn read_header<R: Read>(reader: &mut R) -> Result<Option<Header>, MkvError> {
    let mut first = [0u8; 1];
    let read = read_some(reader, &mut first)?;
    if read == 0 {
        return Ok(None);
    }
    let id = read_vint_after_first(reader, first[0], false)?;
    let size_first = read_byte_required(reader)?;
    let size = read_vint_after_first(reader, size_first, true)?;
    Ok(Some(Header { id, size }))
}

fn read_vint_after_first<R: Read>(
    reader: &mut R,
    first: u8,
    allow_unknown: bool,
) -> Result<VInt64, MkvError> {
    if first == 0 {
        return Err(MkvError::Invalid(
            "invalid EBML variable-length integer".to_string(),
        ));
    }
    let length = first.leading_zeros() as usize + 1;
    if length > 8 {
        return Err(MkvError::Invalid(
            "invalid EBML variable-length integer".to_string(),
        ));
    }
    let mask = if length == 8 {
        0u8
    } else {
        (0xFFu16 >> length) as u8
    };
    let mut value = (first & mask) as u64;
    for _ in 1..length {
        value = (value << 8) | read_byte_required(reader)? as u64;
    }
    let data_bits = 7 * length;
    let all_ones = (1u64 << data_bits) - 1;
    let is_unknown = allow_unknown && value == all_ones;
    Ok(VInt64 { value, is_unknown })
}

struct LimitedReader<'a, R: Read> {
    inner: &'a mut R,
    remaining: u64,
}

impl<'a, R: Read> LimitedReader<'a, R> {
    fn new(inner: &'a mut R, remaining: u64) -> Self {
        Self { inner, remaining }
    }
}

impl<R: Read> Read for LimitedReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 || buffer.is_empty() {
            return Ok(0);
        }
        let wanted = self.remaining.min(buffer.len() as u64) as usize;
        let read = self.inner.read(&mut buffer[..wanted])?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated Matroska element",
            ));
        }
        self.remaining -= read as u64;
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    use bytes::Bytes;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use mkv_element::io::blocking_impl::WriteTo;
    use mkv_element::ClusterBlock;

    fn track_entry(
        number: u64,
        track_type: u64,
        codec: &str,
        language: &str,
        name: Option<&str>,
        is_default: bool,
        is_forced: bool,
        codec_private: Option<&[u8]>,
    ) -> TrackEntry {
        TrackEntry {
            track_number: TrackNumber(number),
            track_uid: TrackUid(100 + number),
            track_type: TrackType(track_type),
            flag_enabled: FlagEnabled(1),
            flag_default: FlagDefault(u64::from(is_default)),
            flag_forced: FlagForced(u64::from(is_forced)),
            flag_lacing: FlagLacing(0),
            max_block_addition_id: MaxBlockAdditionId(0),
            language: Language(language.to_string()),
            name: name.map(|value| Name(value.to_string())),
            codec_id: CodecId(codec.to_string()),
            codec_private: codec_private.map(|bytes| CodecPrivate(Bytes::copy_from_slice(bytes))),
            codec_delay: CodecDelay(0),
            seek_pre_roll: SeekPreRoll(0),
            ..Default::default()
        }
    }

    fn base_tracks() -> Vec<TrackEntry> {
        vec![
            track_entry(1, 1, "V_MPEG4/ISO/AVC", "und", None, true, false, None),
            track_entry(
                2,
                SUBTITLE_TRACK_TYPE,
                "S_TEXT/UTF8",
                "ger",
                Some("Deutsch"),
                true,
                false,
                None,
            ),
            track_entry(
                3,
                SUBTITLE_TRACK_TYPE,
                "S_HDMV/PGS",
                "eng",
                Some("English PGS"),
                false,
                false,
                None,
            ),
        ]
    }

    fn encode_track_number(out: &mut Vec<u8>, number: u64) {
        assert!(number > 0 && number < 127);
        out.push(0x80 | number as u8);
    }

    fn block_bytes(track: u64, relative_timestamp: i16, flags: u8, payload: &[u8]) -> Bytes {
        let mut bytes = Vec::with_capacity(payload.len() + 12);
        encode_track_number(&mut bytes, track);
        bytes.extend_from_slice(&relative_timestamp.to_be_bytes());
        bytes.push(flags);
        bytes.extend_from_slice(payload);
        Bytes::from(bytes)
    }

    fn simple_block(
        track: u64,
        relative_timestamp: i16,
        flags: u8,
        payload: &[u8],
    ) -> ClusterBlock {
        ClusterBlock::Simple(SimpleBlock(block_bytes(
            track,
            relative_timestamp,
            flags,
            payload,
        )))
    }

    fn block_group(
        track: u64,
        relative_timestamp: i16,
        duration: u64,
        payload: &[u8],
    ) -> ClusterBlock {
        ClusterBlock::Group(BlockGroup {
            block: Block(block_bytes(track, relative_timestamp, 0, payload)),
            block_duration: Some(BlockDuration(duration)),
            reference_priority: ReferencePriority(0),
            ..Default::default()
        })
    }

    fn cluster(timestamp: u64, blocks: Vec<ClusterBlock>) -> Cluster {
        Cluster {
            timestamp: Timestamp(timestamp),
            blocks,
            ..Default::default()
        }
    }

    fn info() -> Info {
        Info {
            timestamp_scale: TimestampScale(DEFAULT_TIMESTAMP_SCALE_NS),
            muxing_app: MuxingApp("wordbytes-test".to_string()),
            writing_app: WritingApp("wordbytes-test".to_string()),
            ..Default::default()
        }
    }

    fn ebml_header() -> Ebml {
        Ebml {
            ebml_max_id_length: EbmlMaxIdLength(4),
            ebml_max_size_length: EbmlMaxSizeLength(8),
            doc_type: Some(DocType("matroska".to_string())),
            doc_type_version: Some(DocTypeVersion(4)),
            doc_type_read_version: Some(DocTypeReadVersion(2)),
            ..Default::default()
        }
    }

    fn mkv_file(tracks: Vec<TrackEntry>, clusters: Vec<Cluster>) -> Vec<u8> {
        let mut bytes = Vec::new();
        ebml_header().write_to(&mut bytes).unwrap();
        Segment {
            crc32: None,
            void: None,
            seek_head: Vec::new(),
            info: info(),
            cluster: clusters,
            tracks: Some(Tracks {
                track_entry: tracks,
                ..Default::default()
            }),
            cues: None,
            attachments: None,
            chapters: None,
            tags: Vec::new(),
        }
        .write_to(&mut bytes)
        .unwrap();
        bytes
    }

    fn unknown_size_mkv(tracks: Vec<TrackEntry>, clusters: Vec<Cluster>) -> Vec<u8> {
        let mut bytes = Vec::new();
        ebml_header().write_to(&mut bytes).unwrap();
        bytes.extend_from_slice(&[0x18, 0x53, 0x80, 0x67, 0xFF]);
        info().write_to(&mut bytes).unwrap();
        Tracks {
            track_entry: tracks,
            ..Default::default()
        }
        .write_to(&mut bytes)
        .unwrap();
        for cluster in clusters {
            bytes.extend_from_slice(&[0x1F, 0x43, 0xB6, 0x75, 0xFF]);
            cluster.timestamp.write_to(&mut bytes).unwrap();
            for block in cluster.blocks {
                match block {
                    ClusterBlock::Simple(block) => block.write_to(&mut bytes).unwrap(),
                    ClusterBlock::Group(group) => group.write_to(&mut bytes).unwrap(),
                }
            }
        }
        bytes
    }

    #[test]
    fn probes_tracks_and_extracts_utf8_cues_skipping_media_blocks() {
        let file = mkv_file(
            base_tracks(),
            vec![
                cluster(
                    1_000,
                    vec![
                        simple_block(1, 0, 0x80, &vec![0u8; 2048]),
                        block_group(2, 0, 2_000, b"Hallo Welt.\nZweite Zeile."),
                        block_group(3, 0, 2_000, b"\x00PGS"),
                    ],
                ),
                cluster(5_000, vec![simple_block(2, 500, 0x80, b"Guten Tag.")]),
            ],
        );

        let probe = probe_mkv_tracks(&file).unwrap();
        let MkvProbe::Tracks(tracks) = probe else {
            panic!("expected tracks");
        };
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].track_number, 2);
        assert_eq!(tracks[0].codec, "S_TEXT/UTF8");
        assert_eq!(tracks[0].language.as_deref(), Some("ger"));
        assert_eq!(tracks[0].name.as_deref(), Some("Deutsch"));
        assert!(tracks[0].is_default);
        assert!(!tracks[0].is_forced);
        assert_eq!(tracks[0].unsupported, None);
        assert_eq!(tracks[1].track_number, 3);
        assert_eq!(
            tracks[1].unsupported,
            Some(MkvUnsupportedReason::ImageSubtitle)
        );

        let extracted = extract_mkv_subtitles(file.as_slice(), Some(2), None).unwrap();
        let cues = extracted.primary.expect("primary cues");
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].start_ms, 1_000);
        assert_eq!(cues[0].end_ms, 3_000);
        assert_eq!(cues[0].lines, vec!["Hallo Welt.", "Zweite Zeile."]);
        assert_eq!(cues[1].start_ms, 5_500);
        assert_eq!(cues[1].end_ms, 8_500);
        assert_eq!(cues[1].lines, vec!["Guten Tag."]);
        assert!(extracted.translation.is_none());
    }

    #[test]
    fn extracts_ass_and_plain_webvtt_translation() {
        let ass_private = b"[Script Info]\nTitle: Test\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n";
        let vtt_track = track_entry(
            4,
            SUBTITLE_TRACK_TYPE,
            "S_TEXT/WEBVTT",
            "eng",
            None,
            false,
            false,
            None,
        );
        let mut ass_track = track_entry(
            5,
            SUBTITLE_TRACK_TYPE,
            "S_TEXT/ASS",
            "ger",
            Some("ASS"),
            true,
            false,
            Some(ass_private),
        );
        ass_track.language_bcp47 = Some(LanguageBcp47("de-DE".to_string()));
        let file = mkv_file(
            vec![ass_track, vtt_track],
            vec![cluster(
                2_000,
                vec![
                    block_group(
                        5,
                        0,
                        2_500,
                        b"Dialogue: 0,0:00:02.00,0:00:04.50,Default,,0,0,0,,{\\an8}Hallo\\NWelt\\hdu.",
                    ),
                    simple_block(4, 0, 0x80, b"<i>Hello</i> &amp; welcome"),
                ],
            )],
        );

        let extracted = extract_mkv_subtitles(file.as_slice(), Some(5), Some(4)).unwrap();
        let primary = extracted.primary.expect("primary");
        assert_eq!(primary.len(), 1);
        assert_eq!(primary[0].start_ms, 2_000);
        assert_eq!(primary[0].end_ms, 4_500);
        assert_eq!(primary[0].lines, vec!["Hallo", "Welt du."]);
        let translation = extracted.translation.expect("translation");
        assert_eq!(translation.len(), 1);
        assert_eq!(translation[0].start_ms, 2_000);
        assert_eq!(translation[0].end_ms, 5_000);
        assert_eq!(translation[0].lines, vec!["Hello & welcome"]);
        assert_eq!(extracted.tracks[0].language.as_deref(), Some("de-DE"));
        assert_eq!(extracted.tracks[0].name.as_deref(), Some("ASS"));
    }

    #[test]
    fn handles_lacing_and_zlib_compressed_subtitles() {
        let compress = |text: &[u8]| {
            let mut out = Vec::new();
            ZlibEncoder::new(&mut out, Compression::default())
                .write_all(text)
                .unwrap();
            out
        };
        let compressed_one = compress(b"eins");
        let compressed_two = compress(b"zwei");
        let laced = Lacer::Xiph.lace(&[&compressed_one, &compressed_two]);
        let compressed_payload = compress(b"Komprimiert.");

        let mut zlib_track = track_entry(
            6,
            SUBTITLE_TRACK_TYPE,
            "S_TEXT/UTF8",
            "ger",
            None,
            true,
            false,
            None,
        );
        zlib_track.content_encodings = Some(ContentEncodings {
            content_encoding: vec![ContentEncoding {
                content_encoding_order: ContentEncodingOrder(0),
                content_encoding_scope: ContentEncodingScope(1),
                content_encoding_type: ContentEncodingType(0),
                content_compression: Some(ContentCompression {
                    content_comp_algo: ContentCompAlgo(0),
                    ..Default::default()
                }),
                ..Default::default()
            }],
            ..Default::default()
        });
        let file = mkv_file(
            vec![zlib_track],
            vec![cluster(
                100,
                vec![
                    simple_block(6, 0, 0x82, &laced),
                    simple_block(6, 500, 0x80, &compressed_payload),
                ],
            )],
        );

        let probe = probe_mkv_tracks(&file).unwrap();
        let MkvProbe::Tracks(tracks) = probe else {
            panic!("expected tracks");
        };
        assert_eq!(tracks[0].unsupported, None);

        let extracted = extract_mkv_subtitles(file.as_slice(), Some(6), None).unwrap();
        let cues = extracted.primary.unwrap();
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0].start_ms, 100);
        assert_eq!(cues[0].lines, vec!["eins"]);
        assert_eq!(cues[1].start_ms, 100);
        assert_eq!(cues[1].lines, vec!["zwei"]);
        assert_eq!(cues[2].start_ms, 600);
        assert_eq!(cues[2].lines, vec!["Komprimiert."]);
    }

    #[test]
    fn supports_unknown_size_segment_and_cluster() {
        let file = unknown_size_mkv(
            vec![track_entry(
                2,
                SUBTITLE_TRACK_TYPE,
                "S_TEXT/UTF8",
                "ger",
                None,
                true,
                false,
                None,
            )],
            vec![cluster(
                1_500,
                vec![simple_block(2, 0, 0x80, b"Streaming MKV.")],
            )],
        );
        let probe = probe_mkv_tracks(&file).unwrap();
        assert!(matches!(probe, MkvProbe::Tracks(tracks) if tracks.len() == 1));
        let extracted = extract_mkv_subtitles(file.as_slice(), Some(2), None).unwrap();
        let cues = extracted.primary.unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].start_ms, 1_500);
        assert_eq!(cues[0].lines, vec!["Streaming MKV."]);
    }

    #[test]
    fn reports_incomplete_prefixes_and_invalid_or_missing_tracks() {
        let file = mkv_file(
            base_tracks(),
            vec![cluster(1_000, vec![simple_block(2, 0, 0x80, b"Hallo.")])],
        );
        assert_eq!(probe_mkv_tracks(&file[..10]).unwrap(), MkvProbe::Incomplete);
        assert!(matches!(
            probe_mkv_tracks(b"not an mkv file"),
            Err(MkvError::Invalid(_))
        ));

        assert!(matches!(
            extract_mkv_subtitles(file.as_slice(), Some(99), None),
            Err(MkvError::TrackNotFound(99))
        ));
        assert!(matches!(
            extract_mkv_subtitles(file.as_slice(), Some(3), None),
            Err(MkvError::UnsupportedTrack(3))
        ));
        assert!(matches!(
            extract_mkv_subtitles(file.as_slice(), None, None),
            Err(MkvError::Invalid(_))
        ));
        assert!(matches!(
            extract_mkv_subtitles(file.as_slice(), Some(2), Some(2)),
            Err(MkvError::Invalid(_))
        ));

        let truncated = &file[..file.len() - 3];
        assert!(matches!(
            extract_mkv_subtitles(truncated, Some(2), None),
            Err(MkvError::Truncated)
        ));
    }
}
