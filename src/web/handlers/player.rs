//! Session-only media Player page and transient subtitle tokenization.

use std::io::{self, Read};

use askama::Template;
use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::Json;
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};

use crate::i18n::Lang;
use crate::services::{
    build_player_cues, extract_mkv_subtitles as extract_mkv_stream, parse_subtitles,
    probe_mkv_tracks as probe_mkv_prefix, MkvError, MkvExtraction, MkvProbe, MkvTrackInfo,
    SubtitleCue,
};
use crate::web::error::{render_with_lang as render, AppError};
use crate::web::state::AppState;
use crate::web::views::{PlayerCuesTemplate, PlayerTemplate, PlayerTranslationCuesTemplate};

/// Subtitle upload cap; media never reaches the server for regular sidecars.
pub(crate) const SUBTITLE_BODY_LIMIT_BYTES: usize = 2 * 1024 * 1024;

/// Prefix cap for probing embedded MKV subtitle tracks.
pub(crate) const MKV_PROBE_BODY_LIMIT_BYTES: usize = 32 * 1024 * 1024;

/// Shows the Player page. Media and subtitles are chosen locally in the browser.
pub async fn player_page(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    render(
        PlayerTemplate {
            lang,
            shortcuts: state.shortcuts(),
        },
        lang,
    )
    .await
}

#[derive(Serialize)]
struct SubtitleSuccess {
    ok: bool,
    cue_count: usize,
    skipped: usize,
    html: String,
}

#[derive(Serialize)]
struct SubtitleError {
    ok: bool,
    error: String,
}

#[derive(Serialize)]
struct MkvTracksSuccess {
    ok: bool,
    need_more: bool,
    tracks: Vec<MkvTrackJson>,
}

#[derive(Serialize)]
struct MkvTrackJson {
    track_number: u64,
    codec: String,
    language: Option<String>,
    name: Option<String>,
    is_default: bool,
    is_forced: bool,
    supported: bool,
    unsupported: Option<&'static str>,
}

#[derive(Serialize)]
struct MkvTrackHtml {
    html: String,
    cue_count: usize,
}

#[derive(Serialize)]
struct MkvExtractSuccess {
    ok: bool,
    primary: Option<MkvTrackHtml>,
    translation: Option<MkvTrackHtml>,
}

impl From<MkvTrackInfo> for MkvTrackJson {
    fn from(track: MkvTrackInfo) -> Self {
        Self {
            track_number: track.track_number,
            codec: track.codec,
            language: track.language,
            name: track.name,
            is_default: track.is_default,
            is_forced: track.is_forced,
            supported: track.unsupported.is_none(),
            unsupported: track.unsupported.map(|reason| reason.kind()),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SubtitleQuery {
    pub track: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct MkvExtractQuery {
    pub primary: Option<String>,
    pub translation: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubtitleTrack {
    Primary,
    Translation,
}

fn subtitle_error(_lang: Lang, status: StatusCode, error: String) -> Response {
    (status, Json(SubtitleError { ok: false, error })).into_response()
}

fn parse_track(raw: Option<&str>) -> Option<SubtitleTrack> {
    match raw.map(str::trim).filter(|value| !value.is_empty()) {
        None | Some("primary") => Some(SubtitleTrack::Primary),
        Some("translation") => Some(SubtitleTrack::Translation),
        Some(_) => None,
    }
}

fn parse_mkv_track_number(raw: Option<&str>) -> Result<Option<u64>, ()> {
    match raw.map(str::trim).filter(|value| !value.is_empty()) {
        None => Ok(None),
        Some(value) => value
            .parse::<u64>()
            .ok()
            .filter(|number| *number > 0)
            .map(Some)
            .ok_or(()),
    }
}

fn mkv_error_response(lang: Lang, error: MkvError) -> Response {
    tracing::warn!("MKV processing failed: {error:#}");
    let (status, english, german) = match error {
        MkvError::TrackNotFound(_) | MkvError::UnsupportedTrack(_) => (
            StatusCode::BAD_REQUEST,
            "The selected subtitle track is not available as a text subtitle track.",
            "Die gewählte Untertitelspur ist nicht als Text-Untertitelspur verfügbar.",
        ),
        MkvError::Limit(_) => (
            StatusCode::BAD_REQUEST,
            "The subtitle data in this MKV file is too large to process.",
            "Die Untertitel dieses MKV-Files sind zu groß, um sie zu verarbeiten.",
        ),
        _ => (
            StatusCode::BAD_REQUEST,
            "The MKV file could not be read. Use a valid Matroska (MKV) file with text subtitles.",
            "Die MKV-Datei konnte nicht gelesen werden. Verwende eine gültige Matroska-Datei (MKV) mit Text-Untertiteln.",
        ),
    };
    subtitle_error(lang, status, lang.pick(english, german).to_string())
}

async fn render_primary_cues(state: &AppState, cues: Vec<SubtitleCue>) -> Result<String, ()> {
    let hover_meaning = state.hover_meaning();
    let pool = state.pool.clone();
    let views = crate::db::with_conn(&pool, move |conn| build_player_cues(conn, &cues))
        .await
        .map_err(|error| {
            tracing::error!("Subtitle tokenization failed: {error:#}");
        })?;
    (PlayerCuesTemplate {
        cues: views,
        hover_meaning,
    })
    .render()
    .map_err(|error| {
        tracing::error!("Subtitle rendering failed: {error:#}");
    })
}

fn render_plain_cues(cues: Vec<SubtitleCue>) -> Result<String, ()> {
    (PlayerTranslationCuesTemplate { cues })
        .render()
        .map_err(|error| {
            tracing::error!("Subtitle rendering failed: {error:#}");
        })
}

/// Parses a local SRT/VTT subtitle file transiently. `track=primary` (default)
/// tokenizes interactive word spans; `track=translation` renders plain
/// translated cue text. No media or subtitle bytes are persisted.
pub async fn tokenize_subtitles(
    State(state): State<AppState>,
    Query(query): Query<SubtitleQuery>,
    body: Bytes,
) -> Response {
    let lang = state.lang();
    let Some(track) = parse_track(query.track.as_deref()) else {
        return subtitle_error(
            lang,
            StatusCode::BAD_REQUEST,
            lang.pick("Unknown subtitle track.", "Unbekannte Untertitelspur.")
                .to_string(),
        );
    };
    if body.is_empty() {
        return subtitle_error(
            lang,
            StatusCode::BAD_REQUEST,
            lang.pick(
                "Please choose an SRT or VTT subtitle file.",
                "Bitte wähle eine SRT- oder VTT-Untertiteldatei.",
            )
            .to_string(),
        );
    }
    let parsed = match parse_subtitles(&body) {
        Ok(parsed) => parsed,
        Err(error) => {
            tracing::warn!("Subtitle parse failed: {error:#}");
            return subtitle_error(
                lang,
                StatusCode::BAD_REQUEST,
                lang.pick(
                    "The subtitle file could not be read. Use a valid SRT or VTT file.",
                    "Die Untertiteldatei konnte nicht gelesen werden. Verwende eine gültige SRT- oder VTT-Datei.",
                )
                .to_string(),
            );
        }
    };
    let cue_count = parsed.cues.len();
    let skipped = parsed.skipped;
    let html_result = match track {
        SubtitleTrack::Translation => render_plain_cues(parsed.cues),
        SubtitleTrack::Primary => render_primary_cues(&state, parsed.cues).await,
    };
    let html = match html_result {
        Ok(html) => html,
        Err(()) => {
            return subtitle_error(
                lang,
                StatusCode::INTERNAL_SERVER_ERROR,
                lang.pick(
                    "The subtitles could not be prepared.",
                    "Die Untertitel konnten nicht vorbereitet werden.",
                )
                .to_string(),
            );
        }
    };
    (
        StatusCode::OK,
        Json(SubtitleSuccess {
            ok: true,
            cue_count,
            skipped,
            html,
        }),
    )
        .into_response()
}

/// Probes an MKV prefix and lists embedded subtitle tracks. Only in-memory
/// parsing is performed; nothing is saved.
pub async fn mkv_subtitle_tracks(State(state): State<AppState>, body: Bytes) -> Response {
    let lang = state.lang();
    if body.is_empty() {
        return subtitle_error(
            lang,
            StatusCode::BAD_REQUEST,
            lang.pick(
                "Please choose an MKV file first.",
                "Bitte wähle zuerst eine MKV-Datei aus.",
            )
            .to_string(),
        );
    }
    match probe_mkv_prefix(&body) {
        Ok(MkvProbe::Incomplete) => (
            StatusCode::OK,
            Json(MkvTracksSuccess {
                ok: true,
                need_more: true,
                tracks: Vec::new(),
            }),
        )
            .into_response(),
        Ok(MkvProbe::Tracks(tracks)) => (
            StatusCode::OK,
            Json(MkvTracksSuccess {
                ok: true,
                need_more: false,
                tracks: tracks.into_iter().map(MkvTrackJson::from).collect(),
            }),
        )
            .into_response(),
        Err(error) => mkv_error_response(lang, error),
    }
}

/// Streams an MKV body once, extracting the chosen primary and/or translation
/// subtitle tracks in memory and returning their rendered cue HTML.
pub async fn mkv_extract_subtitles(
    State(state): State<AppState>,
    Query(query): Query<MkvExtractQuery>,
    body: Body,
) -> Response {
    let lang = state.lang();
    let primary = match parse_mkv_track_number(query.primary.as_deref()) {
        Ok(number) => number,
        Err(()) => {
            return subtitle_error(
                lang,
                StatusCode::BAD_REQUEST,
                lang.pick(
                    "Invalid MKV subtitle track selection.",
                    "Ungültige MKV-Untertitelspur ausgewählt.",
                )
                .to_string(),
            );
        }
    };
    let translation = match parse_mkv_track_number(query.translation.as_deref()) {
        Ok(number) => number,
        Err(()) => {
            return subtitle_error(
                lang,
                StatusCode::BAD_REQUEST,
                lang.pick(
                    "Invalid MKV subtitle track selection.",
                    "Ungültige MKV-Untertitelspur ausgewählt.",
                )
                .to_string(),
            );
        }
    };
    if primary.is_none() && translation.is_none() {
        return subtitle_error(
            lang,
            StatusCode::BAD_REQUEST,
            lang.pick(
                "Choose at least one MKV subtitle track.",
                "Wähle mindestens eine MKV-Untertitelspur aus.",
            )
            .to_string(),
        );
    }
    if primary.is_some() && primary == translation {
        return subtitle_error(
            lang,
            StatusCode::BAD_REQUEST,
            lang.pick(
                "Choose two different MKV subtitle tracks.",
                "Wähle zwei verschiedene MKV-Untertitelspuren aus.",
            )
            .to_string(),
        );
    }

    let (sender, receiver) = tokio::sync::mpsc::channel::<Result<Vec<u8>, io::Error>>(8);
    let reader = ChannelReader::new(receiver);
    let parse_task =
        tokio::task::spawn_blocking(move || extract_mkv_stream(reader, primary, translation));

    let mut body = body;
    while let Some(frame) = body.frame().await {
        match frame {
            Ok(frame) => {
                if let Ok(data) = frame.into_data() {
                    if !data.is_empty() && sender.send(Ok(data.to_vec())).await.is_err() {
                        break;
                    }
                }
            }
            Err(error) => {
                let _ = sender.send(Err(io::Error::other(error.to_string()))).await;
                break;
            }
        }
    }
    drop(sender);

    let extraction = match parse_task.await {
        Ok(Ok(extraction)) => extraction,
        Ok(Err(error)) => return mkv_error_response(lang, error),
        Err(error) => {
            tracing::error!("MKV parser task failed: {error}");
            return subtitle_error(
                lang,
                StatusCode::INTERNAL_SERVER_ERROR,
                lang.pick(
                    "The MKV subtitles could not be prepared.",
                    "Die MKV-Untertitel konnten nicht vorbereitet werden.",
                )
                .to_string(),
            );
        }
    };

    let MkvExtraction {
        primary: primary_cues,
        translation: translation_cues,
        ..
    } = extraction;
    let mut primary_html = None;
    if let Some(cues) = primary_cues {
        let cue_count = cues.len();
        match render_primary_cues(&state, cues).await {
            Ok(html) => primary_html = Some(MkvTrackHtml { html, cue_count }),
            Err(()) => {
                return subtitle_error(
                    lang,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    lang.pick(
                        "The MKV subtitles could not be prepared.",
                        "Die MKV-Untertitel konnten nicht vorbereitet werden.",
                    )
                    .to_string(),
                );
            }
        }
    }
    let mut translation_html = None;
    if let Some(cues) = translation_cues {
        let cue_count = cues.len();
        match render_plain_cues(cues) {
            Ok(html) => translation_html = Some(MkvTrackHtml { html, cue_count }),
            Err(()) => {
                return subtitle_error(
                    lang,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    lang.pick(
                        "The MKV subtitles could not be prepared.",
                        "Die MKV-Untertitel konnten nicht vorbereitet werden.",
                    )
                    .to_string(),
                );
            }
        }
    }

    (
        StatusCode::OK,
        Json(MkvExtractSuccess {
            ok: true,
            primary: primary_html,
            translation: translation_html,
        }),
    )
        .into_response()
}

/// Blocking `Read` adapter fed by HTTP body frames through a bounded channel.
struct ChannelReader {
    receiver: tokio::sync::mpsc::Receiver<Result<Vec<u8>, io::Error>>,
    chunk: Vec<u8>,
    offset: usize,
}

impl ChannelReader {
    fn new(receiver: tokio::sync::mpsc::Receiver<Result<Vec<u8>, io::Error>>) -> Self {
        Self {
            receiver,
            chunk: Vec::new(),
            offset: 0,
        }
    }
}

impl Read for ChannelReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            if self.offset < self.chunk.len() {
                let available = self.chunk.len() - self.offset;
                let count = available.min(buffer.len());
                buffer[..count].copy_from_slice(&self.chunk[self.offset..self.offset + count]);
                self.offset += count;
                if self.offset == self.chunk.len() {
                    self.chunk.clear();
                    self.offset = 0;
                }
                return Ok(count);
            }
            match self.receiver.blocking_recv() {
                Some(Ok(chunk)) => {
                    if chunk.is_empty() {
                        continue;
                    }
                    self.chunk = chunk;
                    self.offset = 0;
                }
                Some(Err(error)) => return Err(error),
                None => return Ok(0),
            }
        }
    }
}
