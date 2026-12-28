//! EPUB content documents: extracting clean text blocks from XHTML and
//! the small path/encoding helpers shared by the other EPUB modules.

use std::collections::HashMap;
use std::io::Read;

use anyhow::Context;

use super::Result;
use scraper::{ElementRef, Html, Node, Selector};

use super::MAX_ENTRY_BYTES;

#[derive(Debug, Clone)]
pub(crate) struct Block {
    pub(crate) tag: String,
    pub(crate) text: String,
}

pub(crate) fn extract_blocks(html: &str) -> Vec<Block> {
    let document = Html::parse_document(html);
    // Static selector; fall back to the document root if it ever fails to parse.
    let body = Selector::parse("body")
        .ok()
        .and_then(|selector| document.select(&selector).next())
        .unwrap_or_else(|| document.root_element());
    let mut blocks = Vec::new();
    let mut current = String::new();
    let mut current_tag = None;
    walk(body, &mut current, &mut current_tag, &mut blocks);
    flush(&mut current, &mut current_tag, &mut blocks);
    blocks
}

pub(crate) fn walk(
    element: ElementRef<'_>,
    current: &mut String,
    current_tag: &mut Option<String>,
    blocks: &mut Vec<Block>,
) {
    let tag = element.value().name();
    if is_ignored(tag) {
        return;
    }
    let block = is_block(tag);
    if block {
        flush(current, current_tag, blocks);
        *current_tag = Some(tag.to_string());
    }
    if tag == "br" {
        current.push(' ');
    }
    for child in element.children() {
        if let Some(child) = ElementRef::wrap(child) {
            walk(child, current, current_tag, blocks);
        } else if let Node::Text(text) = child.value() {
            current.push_str(&text.text);
        }
    }
    if block {
        flush(current, current_tag, blocks);
        *current_tag = None;
    }
}

pub(crate) fn flush(
    current: &mut String,
    current_tag: &mut Option<String>,
    blocks: &mut Vec<Block>,
) {
    let text = clean_text(current);
    current.clear();
    if text.is_empty() {
        *current_tag = None;
        return;
    }
    blocks.push(Block {
        tag: current_tag.take().unwrap_or_else(|| "p".to_string()),
        text,
    });
}

pub(crate) fn clean_text(text: &str) -> String {
    let text = text
        .replace('\u{00A0}', " ")
        .replace('\u{00AD}', "")
        .replace(['\u{200B}', '\u{200C}', '\u{200D}'], "");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn clean_title(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars = collapsed.chars().collect::<Vec<_>>();
    let mut cleaned = String::with_capacity(collapsed.len());
    for (index, character) in chars.iter().enumerate() {
        if *character == ' '
            && chars
                .get(index + 1)
                .is_some_and(|next| matches!(next, '.' | ',' | ';' | ':' | '!' | '?'))
        {
            continue;
        }
        cleaned.push(*character);
    }
    cleaned.trim().to_string()
}

pub(crate) fn is_ignored(tag: &str) -> bool {
    matches!(
        tag,
        "head"
            | "script"
            | "style"
            | "noscript"
            | "template"
            | "svg"
            | "math"
            | "canvas"
            | "audio"
            | "video"
            | "iframe"
            | "object"
            | "embed"
            | "img"
            | "picture"
            | "source"
            | "track"
            | "map"
            | "area"
            | "form"
            | "input"
            | "button"
            | "select"
            | "option"
            | "textarea"
            | "rt"
            | "rp"
            | "nav"
    )
}

pub(crate) fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "caption"
            | "dd"
            | "details"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "hr"
            | "li"
            | "main"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "ul"
    )
}

pub(crate) fn is_content_document(media_type: &str) -> bool {
    media_type.contains("html") || media_type == "text/x-oeb1-document"
}

pub(crate) fn read_entry<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    names: &HashMap<String, String>,
    path: &str,
) -> Result<Option<Vec<u8>>> {
    let normalized = normalize_path(path);
    if let Some(actual) = names.get(&normalized) {
        let mut entry = archive
            .by_name(actual)
            .with_context(|| format!("EPUB-Eintrag {actual} fehlt."))?;
        if entry.size() > MAX_ENTRY_BYTES {
            return Err(super::EpubError::EntryTooLarge {
                path: actual.to_string(),
            });
        }
        let mut bytes = Vec::new();
        entry
            .by_ref()
            .take(MAX_ENTRY_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_ENTRY_BYTES {
            return Err(super::EpubError::EntryTooLarge {
                path: actual.to_string(),
            });
        }
        return Ok(Some(bytes));
    }
    // ZIP names are case-sensitive. A malformed book may still differ only in
    // case, which is common enough to try before giving up.
    let lower = normalized.to_ascii_lowercase();
    if let Some((_, actual)) = names
        .iter()
        .find(|(name, _)| name.to_ascii_lowercase() == lower)
    {
        let mut entry = archive
            .by_name(actual)
            .with_context(|| format!("EPUB-Eintrag {actual} fehlt."))?;
        if entry.size() > MAX_ENTRY_BYTES {
            return Err(super::EpubError::EntryTooLarge {
                path: actual.to_string(),
            });
        }
        let mut bytes = Vec::new();
        entry
            .by_ref()
            .take(MAX_ENTRY_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_ENTRY_BYTES {
            return Err(super::EpubError::EntryTooLarge {
                path: actual.to_string(),
            });
        }
        return Ok(Some(bytes));
    }
    Ok(None)
}

pub(crate) fn decode_text(bytes: &[u8]) -> String {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, _, _) = encoding.decode(bytes);
        return text.into_owned();
    }
    let prefix_len = bytes.len().min(512);
    let prefix = String::from_utf8_lossy(&bytes[..prefix_len]);
    if let Some(label) = xml_encoding(&prefix) {
        if let Some(encoding) = encoding_rs::Encoding::for_label(label.as_bytes()) {
            let (text, _, _) = encoding.decode(bytes);
            return text.into_owned();
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

pub(crate) fn xml_encoding(prefix: &str) -> Option<String> {
    let lower = prefix.to_ascii_lowercase();
    let index = lower.find("encoding")?;
    let rest = prefix[index + "encoding".len()..].trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &rest[quote.len_utf8()..];
    let end = rest.find(quote)?;
    Some(rest[..end].to_string())
}

pub(crate) fn resolve_href(base_dir: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let decoded = urlencoding::decode(href)
        .map(|value| value.into_owned())
        .unwrap_or_else(|_| href.to_string());
    let joined = if base_dir.is_empty() {
        decoded
    } else {
        format!("{base_dir}/{decoded}")
    };
    normalize_path(&joined)
}

pub(crate) fn normalize_path(path: &str) -> String {
    let mut parts = Vec::new();
    let normalized = path.replace('\\', "/");
    for part in normalized.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

pub(crate) fn parent_path(path: &str) -> String {
    path.rsplit_once('/')
        .map(|(parent, _)| parent.to_string())
        .unwrap_or_default()
}
