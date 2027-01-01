//! Minimal in-memory MKV builders shared by the Matroska unit tests and
//! the player integration tests (`tests/common/mkv.rs` re-exports
//! `sample_mkv` from here). Enabled only under `cfg(test)` or the
//! `test-fixtures` feature (turned on for tests via a dev-dependency
//! self-reference in `Cargo.toml`).

use bytes::Bytes;
use mkv_element::io::blocking_impl::WriteTo;
use mkv_element::prelude::*;
use mkv_element::ClusterBlock;

#[allow(clippy::too_many_arguments)] // mirrors the MKV TrackEntry fields it fills
pub fn track_entry(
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

fn encode_track_number(out: &mut Vec<u8>, number: u64) {
    assert!(number > 0 && number < 127);
    out.push(0x80 | number as u8);
}

pub fn block_bytes(track: u64, relative_timestamp: i16, flags: u8, payload: &[u8]) -> Bytes {
    let mut bytes = Vec::with_capacity(payload.len() + 12);
    encode_track_number(&mut bytes, track);
    bytes.extend_from_slice(&relative_timestamp.to_be_bytes());
    bytes.push(flags);
    bytes.extend_from_slice(payload);
    Bytes::from(bytes)
}

pub fn simple_block(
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

pub fn block_group(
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

pub fn cluster(timestamp: u64, blocks: Vec<ClusterBlock>) -> Cluster {
    Cluster {
        timestamp: Timestamp(timestamp),
        blocks,
        ..Default::default()
    }
}

pub fn info() -> Info {
    Info {
        timestamp_scale: TimestampScale(1_000_000),
        muxing_app: MuxingApp("wordbytes-test".to_string()),
        writing_app: WritingApp("wordbytes-test".to_string()),
        ..Default::default()
    }
}

pub fn ebml_header() -> Ebml {
    Ebml {
        ebml_max_id_length: EbmlMaxIdLength(4),
        ebml_max_size_length: EbmlMaxSizeLength(8),
        doc_type: Some(DocType("matroska".to_string())),
        doc_type_version: Some(DocTypeVersion(4)),
        doc_type_read_version: Some(DocTypeReadVersion(2)),
        ..Default::default()
    }
}

pub fn mkv_file(tracks: Vec<TrackEntry>, clusters: Vec<Cluster>) -> Vec<u8> {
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

/// Builds a small MKV with video, interactive UTF-8, ASS, PGS, and WebVTT
/// subtitle tracks. `video_padding` inflates the video block to exercise
/// streaming bodies above the regular sidecar limit.
pub fn sample_mkv(video_padding: usize) -> Vec<u8> {
    let ass_private =
        b"[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n";
    let tracks = vec![
        track_entry(1, 1, "V_MPEG4/ISO/AVC", "und", None, true, false, None),
        track_entry(
            2,
            17,
            "S_TEXT/UTF8",
            "ger",
            Some("Deutsch"),
            true,
            false,
            None,
        ),
        track_entry(
            3,
            17,
            "S_TEXT/ASS",
            "ger",
            Some("ASS"),
            false,
            false,
            Some(ass_private),
        ),
        track_entry(
            4,
            17,
            "S_HDMV/PGS",
            "eng",
            Some("English PGS"),
            false,
            false,
            None,
        ),
        track_entry(
            5,
            17,
            "S_TEXT/WEBVTT",
            "eng",
            Some("English"),
            false,
            false,
            None,
        ),
    ];
    let video_payload = vec![0x55u8; video_padding.max(16)];
    let clusters = vec![
        cluster(
            1_000,
            vec![
                simple_block(1, 0, 0x80, &video_payload),
                block_group(2, 0, 2_000, b"Das Haus am Baum."),
                block_group(
                    3,
                    0,
                    2_000,
                    b"Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,{\\an8}Nur ASS.",
                ),
                block_group(5, 0, 1_500, b"<i>Hello</i> &amp; welcome."),
            ],
        ),
        cluster(
            4_000,
            vec![simple_block(2, 0, 0x80, "Die Katze schläft.".as_bytes())],
        ),
    ];
    mkv_file(tracks, clusters)
}
