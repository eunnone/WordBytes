//! Minimal in-memory MKV fixtures for Player integration tests.

use bytes::Bytes;
use mkv_element::io::blocking_impl::WriteTo;
use mkv_element::prelude::*;
use mkv_element::ClusterBlock;

fn track_entry(
    number: u64,
    track_type: u64,
    codec: &str,
    language: &str,
    name: Option<&str>,
    is_default: bool,
    codec_private: Option<&[u8]>,
) -> TrackEntry {
    TrackEntry {
        track_number: TrackNumber(number),
        track_uid: TrackUid(100 + number),
        track_type: TrackType(track_type),
        flag_enabled: FlagEnabled(1),
        flag_default: FlagDefault(u64::from(is_default)),
        flag_forced: FlagForced(0),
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

fn block_bytes(track: u64, relative_timestamp: i16, flags: u8, payload: &[u8]) -> Bytes {
    assert!(track > 0 && track < 127);
    let mut bytes = Vec::with_capacity(payload.len() + 4);
    bytes.push(0x80 | track as u8);
    bytes.extend_from_slice(&relative_timestamp.to_be_bytes());
    bytes.push(flags);
    bytes.extend_from_slice(payload);
    Bytes::from(bytes)
}

fn simple_block(track: u64, relative_timestamp: i16, payload: &[u8]) -> ClusterBlock {
    ClusterBlock::Simple(SimpleBlock(block_bytes(
        track,
        relative_timestamp,
        0x80,
        payload,
    )))
}

fn block_group(track: u64, relative_timestamp: i16, duration: u64, payload: &[u8]) -> ClusterBlock {
    ClusterBlock::Group(BlockGroup {
        block: Block(block_bytes(track, relative_timestamp, 0, payload)),
        block_duration: Some(BlockDuration(duration)),
        reference_priority: ReferencePriority(0),
        ..Default::default()
    })
}

/// Builds a small MKV with video, interactive UTF-8, ASS, PGS, and WebVTT
/// subtitle tracks. `video_padding` inflates the video block to exercise
/// streaming bodies above the regular sidecar limit.
pub fn sample_mkv(video_padding: usize) -> Vec<u8> {
    let ass_private =
        b"[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n";
    let tracks = vec![
        track_entry(1, 1, "V_MPEG4/ISO/AVC", "und", None, true, None),
        track_entry(2, 17, "S_TEXT/UTF8", "ger", Some("Deutsch"), true, None),
        track_entry(
            3,
            17,
            "S_TEXT/ASS",
            "ger",
            Some("ASS"),
            false,
            Some(ass_private),
        ),
        track_entry(4, 17, "S_HDMV/PGS", "eng", Some("English PGS"), false, None),
        track_entry(5, 17, "S_TEXT/WEBVTT", "eng", Some("English"), false, None),
    ];
    let video_payload = vec![0x55u8; video_padding.max(16)];
    let clusters = vec![
        Cluster {
            timestamp: Timestamp(1_000),
            blocks: vec![
                simple_block(1, 0, &video_payload),
                block_group(2, 0, 2_000, b"Das Haus am Baum."),
                block_group(
                    3,
                    0,
                    2_000,
                    b"Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,{\\an8}Nur ASS.",
                ),
                block_group(5, 0, 1_500, b"<i>Hello</i> &amp; welcome."),
            ],
            ..Default::default()
        },
        Cluster {
            timestamp: Timestamp(4_000),
            blocks: vec![simple_block(2, 0, "Die Katze schläft.".as_bytes())],
            ..Default::default()
        },
    ];
    let ebml = Ebml {
        ebml_max_id_length: EbmlMaxIdLength(4),
        ebml_max_size_length: EbmlMaxSizeLength(8),
        doc_type: Some(DocType("matroska".to_string())),
        doc_type_version: Some(DocTypeVersion(4)),
        doc_type_read_version: Some(DocTypeReadVersion(2)),
        ..Default::default()
    };
    let segment = Segment {
        crc32: None,
        void: None,
        seek_head: Vec::new(),
        info: Info {
            timestamp_scale: TimestampScale(1_000_000),
            muxing_app: MuxingApp("wordbytes-test".to_string()),
            writing_app: WritingApp("wordbytes-test".to_string()),
            ..Default::default()
        },
        cluster: clusters,
        tracks: Some(Tracks {
            track_entry: tracks,
            ..Default::default()
        }),
        cues: None,
        attachments: None,
        chapters: None,
        tags: Vec::new(),
    };
    let mut bytes = Vec::new();
    ebml.write_to(&mut bytes).expect("write EBML header");
    segment.write_to(&mut bytes).expect("write MKV segment");
    bytes
}
