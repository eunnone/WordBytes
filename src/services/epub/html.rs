//! EPUB content documents: extracting clean text blocks from XHTML and
//! the small path/encoding helpers shared by the other EPUB modules.

use std::collections::HashMap;
use std::io::Read;

use anyhow::Context;

use super::css::{element_flags, parse_stylesheets, CssRule};
use super::Result;
use crate::text::{
    normalize_segments, BlockKind, FormatRun, FMT_BOLD, FMT_CODE, FMT_ITALIC, FMT_STRIKE, FMT_SUB,
    FMT_SUPER, FMT_UNDERLINE,
};
use scraper::{ElementRef, Html, Node, Selector};

use super::MAX_ENTRY_BYTES;

/// Maximum total stylesheet text honored per content document.
const MAX_CSS_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone)]
pub(crate) struct Block {
    pub(crate) tag: String,
    pub(crate) text: String,
    /// Formatting runs over `text` (byte ranges, see `text::format`).
    pub(crate) runs: Vec<FormatRun>,
    pub(crate) kind: BlockKind,
}

#[derive(Default)]
struct ListCtx {
    ordered: bool,
    next: u32,
}

#[derive(Default)]
struct WalkCtx {
    segments: Vec<(String, u8)>,
    tag: Option<String>,
    quote_depth: usize,
    lists: Vec<ListCtx>,
    items: Vec<BlockKind>,
}

/// Extracts styled blocks from one XHTML document. `loader` resolves a
/// normalized archive path to stylesheet text (for `<link rel=stylesheet>`).
pub(crate) fn extract_blocks(
    html: &str,
    base_dir: &str,
    loader: &mut dyn FnMut(&str) -> Option<String>,
) -> Vec<Block> {
    let document = Html::parse_document(html);
    let rules = collect_rules(&document, base_dir, loader);
    // Static selector; fall back to the document root if it ever fails to parse.
    let body = Selector::parse("body")
        .ok()
        .and_then(|selector| document.select(&selector).next())
        .unwrap_or_else(|| document.root_element());
    let mut blocks = Vec::new();
    let mut ctx = WalkCtx::default();
    walk(body, 0, &rules, &mut ctx, &mut blocks);
    flush(&mut ctx, &mut blocks);
    blocks
}

/// Stylesheets referenced by the document (`<style>` elements and linked
/// sheets), in document order.
fn collect_rules(
    document: &Html,
    base_dir: &str,
    loader: &mut dyn FnMut(&str) -> Option<String>,
) -> Vec<CssRule> {
    let mut texts: Vec<String> = Vec::new();
    let mut total = 0usize;
    for node in document.root_element().descendants() {
        let Some(element) = ElementRef::wrap(node) else {
            continue;
        };
        let name = element.value().name();
        if name == "style" {
            let text: String = element.text().collect();
            total += text.len();
            if total <= MAX_CSS_BYTES {
                texts.push(text);
            }
        } else if name == "link" {
            let rel = element.value().attr("rel").unwrap_or("");
            let is_stylesheet = rel
                .split_whitespace()
                .any(|part| part.eq_ignore_ascii_case("stylesheet"));
            if !is_stylesheet {
                continue;
            }
            let Some(href) = element.value().attr("href") else {
                continue;
            };
            let path = resolve_href(base_dir, href);
            if let Some(mut text) = loader(&path) {
                total += text.len();
                if total > MAX_CSS_BYTES {
                    text.truncate(MAX_CSS_BYTES);
                }
                texts.push(text);
                if total > MAX_CSS_BYTES {
                    break;
                }
            }
        }
    }
    parse_stylesheets(&texts)
}

/// Formatting flags implied by the tag name alone.
fn tag_flags(tag: &str) -> u8 {
    match tag {
        "strong" | "b" => FMT_BOLD,
        "em" | "i" => FMT_ITALIC,
        "u" | "ins" => FMT_UNDERLINE,
        "s" | "del" | "strike" => FMT_STRIKE,
        "sup" => FMT_SUPER,
        "sub" => FMT_SUB,
        "code" | "kbd" | "samp" | "tt" | "pre" => FMT_CODE,
        _ => 0,
    }
}

fn heading_level(tag: &str) -> Option<u8> {
    let level = tag.strip_prefix('h')?.parse::<u8>().ok()?;
    (1..=6).contains(&level).then_some(level)
}

fn walk(
    element: ElementRef<'_>,
    inherited: u8,
    rules: &[CssRule],
    ctx: &mut WalkCtx,
    blocks: &mut Vec<Block>,
) {
    let tag = element.value().name();
    if is_ignored(tag) {
        return;
    }
    let classes: Vec<String> = element
        .value()
        .attr("class")
        .map(|value| value.split_whitespace().map(ToString::to_string).collect())
        .unwrap_or_default();
    let Some(flags) = element_flags(
        rules,
        tag,
        &classes,
        element.value().attr("id"),
        element.value().attr("style"),
        inherited | tag_flags(tag),
    ) else {
        return;
    };

    if tag == "hr" {
        flush(ctx, blocks);
        blocks.push(Block {
            tag: "hr".to_string(),
            text: "* * *".to_string(),
            runs: Vec::new(),
            kind: BlockKind::SceneBreak,
        });
        return;
    }

    let block = is_block(tag);
    if block {
        flush(ctx, blocks);
        ctx.tag = Some(tag.to_string());
    }
    if tag == "br" {
        ctx.segments.push((" ".to_string(), flags));
    }

    let pushed_quote = tag == "blockquote";
    if pushed_quote {
        ctx.quote_depth += 1;
    }
    let pushed_list = tag == "ul" || tag == "ol";
    if pushed_list {
        ctx.lists.push(ListCtx {
            ordered: tag == "ol",
            next: 1,
        });
    }
    let pushed_item = tag == "li";
    if pushed_item {
        let depth = ctx.lists.len().saturating_sub(1) as u8;
        let kind = match ctx.lists.last_mut() {
            Some(list) => {
                let number = list.next;
                if list.ordered {
                    list.next += 1;
                }
                BlockKind::ListItem {
                    ordered: list.ordered,
                    number,
                    depth,
                }
            }
            None => BlockKind::ListItem {
                ordered: false,
                number: 0,
                depth: 0,
            },
        };
        ctx.items.push(kind);
    }

    for child in element.children() {
        if let Some(child) = ElementRef::wrap(child) {
            walk(child, flags, rules, ctx, blocks);
        } else if let Node::Text(text) = child.value() {
            ctx.segments.push((text.text.to_string(), flags));
        }
    }

    if block {
        flush(ctx, blocks);
        ctx.tag = None;
    }
    if pushed_item {
        ctx.items.pop();
    }
    if pushed_list {
        ctx.lists.pop();
    }
    if pushed_quote {
        ctx.quote_depth -= 1;
    }
}

fn flush(ctx: &mut WalkCtx, blocks: &mut Vec<Block>) {
    let tag = ctx.tag.clone().unwrap_or_else(|| "p".to_string());
    let preserve = tag == "pre";
    let segments = std::mem::take(&mut ctx.segments);
    let (text, runs) = normalize_segments(&segments, preserve);
    if text.is_empty() {
        return;
    }
    let kind = if preserve {
        BlockKind::CodeBlock
    } else if let Some(level) = heading_level(&tag) {
        BlockKind::Heading(level)
    } else if let Some(item) = ctx.items.last() {
        *item
    } else if ctx.quote_depth > 0 {
        BlockKind::Blockquote
    } else {
        BlockKind::Normal
    };
    blocks.push(Block {
        tag,
        text,
        runs,
        kind,
    });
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
