//! EPUB table of contents (NCX / navigation document) and the strategies
//! that turn spine documents into chapters.

use std::collections::HashMap;
use std::io::Read;

use super::Result;
use roxmltree::Document;
use scraper::{Html, Selector};

use super::html::{self, clean_title};
use super::package::Package;
use crate::i18n::Lang;
use crate::text::word_tokens;

#[derive(Debug, Clone)]
pub(crate) struct TocEntry {
    pub(crate) title: String,
    pub(crate) path: String,
}

#[derive(Debug, Clone)]
pub(crate) struct DocumentDraft {
    pub(crate) blocks: Vec<super::html::Block>,
    pub(crate) toc_title: Option<String>,
}

pub(crate) fn read_toc<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    names: &HashMap<String, String>,
    package: &Package,
    opf_dir: &str,
) -> Result<Vec<TocEntry>> {
    let nav = package.manifest.values().find(|item| {
        item.properties
            .split_whitespace()
            .any(|value| value == "nav")
    });
    if let Some(nav) = nav {
        if let Some(bytes) = html::read_entry(archive, names, &nav.path)? {
            if let Ok(entries) =
                parse_nav(&html::decode_text(&bytes), &html::parent_path(&nav.path))
            {
                if !entries.is_empty() {
                    return Ok(entries);
                }
            }
        }
    }

    let ncx = package
        .ncx_id
        .as_ref()
        .and_then(|id| package.manifest.get(id))
        .or_else(|| {
            package
                .manifest
                .values()
                .find(|item| item.media_type == "application/x-dtbncx+xml")
        });
    if let Some(ncx) = ncx {
        if let Some(bytes) = html::read_entry(archive, names, &ncx.path)? {
            let entries = parse_ncx(&html::decode_text(&bytes), &html::parent_path(&ncx.path))?;
            if !entries.is_empty() {
                return Ok(entries);
            }
        }
    }

    // Some books only expose the package path. Try the conventional name as a
    // last resort instead of failing the whole import.
    let fallback = html::resolve_href(opf_dir, "toc.ncx");
    if let Some(bytes) = html::read_entry(archive, names, &fallback)? {
        if let Ok(entries) = parse_ncx(&html::decode_text(&bytes), &html::parent_path(&fallback)) {
            if !entries.is_empty() {
                return Ok(entries);
            }
        }
    }

    Ok(Vec::new())
}

pub(crate) fn parse_ncx(xml: &str, base_dir: &str) -> Result<Vec<TocEntry>> {
    let document = Document::parse(xml).map_err(super::EpubError::InvalidNcxXml)?;
    let mut entries = Vec::new();
    for nav_point in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "navPoint")
    {
        let title = nav_point
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "text")
            .and_then(|node| node.text())
            .map(clean_title)
            .unwrap_or_default();
        let Some(src) = nav_point
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "content")
            .and_then(|node| node.attribute("src"))
        else {
            continue;
        };
        entries.push(TocEntry {
            title,
            path: html::resolve_href(base_dir, src),
        });
    }
    Ok(entries)
}

pub(crate) fn parse_nav(html: &str, base_dir: &str) -> Result<Vec<TocEntry>> {
    let document = Html::parse_document(html);
    // Static selectors; a nav document without them simply yields no entries.
    let (Ok(nav_selector), Ok(link_selector)) =
        (Selector::parse("nav"), Selector::parse("a[href]"))
    else {
        return Ok(Vec::new());
    };
    let nav = document
        .select(&nav_selector)
        .find(|element| {
            element.value().attrs().any(|(name, value)| {
                (name == "epub:type" || name == "type")
                    && value.split_whitespace().any(|part| part == "toc")
            })
        })
        .or_else(|| document.select(&nav_selector).next());
    let Some(nav) = nav else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for link in nav.select(&link_selector) {
        let Some(href) = link.value().attr("href") else {
            continue;
        };
        let title = clean_title(&link.text().collect::<String>());
        entries.push(TocEntry {
            title,
            path: html::resolve_href(base_dir, href),
        });
    }
    Ok(entries)
}

pub(crate) fn toc_titles_by_path(entries: &[TocEntry]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for entry in entries {
        if entry.title.is_empty() {
            continue;
        }
        map.entry(entry.path.clone())
            .or_insert_with(|| entry.title.clone());
    }
    map
}

pub(crate) fn chapters_from_toc(
    docs: Vec<DocumentDraft>,
    lang: Lang,
) -> Vec<(String, Vec<super::html::Block>)> {
    let mut chapters: Vec<(String, Vec<super::html::Block>)> = Vec::new();
    let mut current: Option<(String, Vec<super::html::Block>)> = None;
    let mut front_matter: Vec<super::html::Block> = Vec::new();

    for doc in docs {
        match doc.toc_title {
            Some(title) => {
                if let Some(chapter) = current.take() {
                    chapters.push(chapter);
                }
                current = Some((title, doc.blocks));
            }
            None => {
                if let Some((_, blocks)) = current.as_mut() {
                    blocks.extend(doc.blocks);
                } else {
                    front_matter.extend(doc.blocks);
                }
            }
        }
    }
    if let Some(chapter) = current.take() {
        chapters.push(chapter);
    }
    if !front_matter.is_empty() {
        chapters.insert(
            0,
            (
                lang.pick("Front matter", "Vorspann").to_string(),
                front_matter,
            ),
        );
    }
    chapters
}

pub(crate) fn chapters_from_headings(
    docs: Vec<DocumentDraft>,
    lang: Lang,
) -> Vec<(String, Vec<super::html::Block>)> {
    let mut chapters = Vec::new();
    for doc in docs {
        let mut sections = split_at_headings(doc.blocks);
        if sections.is_empty() {
            continue;
        }
        if sections.len() == 1 && sections[0].0.is_none() {
            if let Some(title) = doc.toc_title {
                sections[0].0 = Some(title);
            }
        }
        for (title, blocks) in sections {
            let title = title
                .or_else(|| first_heading(&blocks))
                .unwrap_or_else(|| chapter_fallback(lang, chapters.len() + 1));
            chapters.push((title, blocks));
        }
    }
    chapters
}

pub(crate) fn split_at_headings(
    blocks: Vec<super::html::Block>,
) -> Vec<(Option<String>, Vec<super::html::Block>)> {
    let mut sections: Vec<(Option<String>, Vec<super::html::Block>)> = Vec::new();
    let mut current_title = None;
    let mut current_blocks = Vec::new();

    for block in blocks {
        let is_heading = matches!(block.tag.as_str(), "h1" | "h2");
        if is_heading && word_count(&current_blocks) >= 20 {
            sections.push((current_title.take(), std::mem::take(&mut current_blocks)));
            current_title = Some(block.text.clone());
        } else if current_title.is_none() && is_heading {
            current_title = Some(block.text.clone());
        }
        current_blocks.push(block);
    }
    if !current_blocks.is_empty() {
        sections.push((current_title, current_blocks));
    }
    sections
}

pub(crate) fn first_heading(blocks: &[super::html::Block]) -> Option<String> {
    blocks
        .iter()
        .find(|block| is_heading_tag(&block.tag))
        .map(|block| block.text.clone())
}

pub(crate) fn is_heading_tag(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3")
}

pub(crate) fn same_title(left: &str, right: &str) -> bool {
    clean_title(left).to_lowercase() == clean_title(right).to_lowercase()
}

pub(crate) fn word_count(blocks: &[super::html::Block]) -> usize {
    blocks
        .iter()
        .map(|block| word_tokens(&block.text).len())
        .sum()
}

pub(crate) fn chapter_fallback(lang: Lang, number: usize) -> String {
    match lang {
        Lang::En => format!("Chapter {number}"),
        Lang::De => format!("Kapitel {number}"),
    }
}
