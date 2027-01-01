//! EPUB import: reads a DRM-free EPUB archive and turns its spine into
//! paragraph-preserving chapters.
//!
//! The parser extracts text plus semantic formatting (emphasis, headings,
//! quotes, lists, code, scene breaks) from tags and the EPUB's own CSS.
//! Presentation (fonts, colors, layout), images, scripts and remote
//! resources are ignored, so an imported book stays a small SQLite text
//! record with a compact formatting sidecar.

use roxmltree::Document;
use std::collections::HashMap;
use std::io::{Cursor, Read};

use crate::i18n::Lang;
use crate::text::{word_tokens, StyledBuilder};

/// Maximum size of one decompressed archive entry.
pub(super) const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum total size of decompressed content documents.
pub(super) const MAX_TOTAL_TEXT_BYTES: u64 = 128 * 1024 * 1024;
/// Maximum number of archive entries, a guard against pathological ZIP files.
pub(super) const MAX_ENTRIES: usize = 10_000;
mod css;
mod html;
mod package;
mod toc;

/// A parsed EPUB ready for page splitting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpubBook {
    pub title: Option<String>,
    pub chapters: Vec<EpubChapter>,
}

/// One chapter with clean paragraph text, paragraphs separated by blank lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpubChapter {
    pub title: String,
    pub content: String,
    /// Formatting sidecar payload for `content` (see `text::format`);
    /// `None` when the chapter carries no formatting.
    pub formats: Option<String>,
}

/// Errors returned by the EPUB parser. Messages keep the original
/// German wording; the web layer maps them for display.
#[derive(Debug, thiserror::Error)]
pub enum EpubError {
    #[error("Die EPUB-Datei konnte nicht geöffnet werden: {0}")]
    InvalidArchive(#[from] zip::result::ZipError),
    #[error("Die EPUB-Datei enthält zu viele Einträge.")]
    TooManyEntries,
    #[error("Die EPUB-Datei enthält keine container.xml.")]
    MissingContainer,
    #[error("Die EPUB-Containerdatei ist kein gültiges XML: {0}")]
    InvalidContainerXml(roxmltree::Error),
    #[error("Die EPUB-Datei verweist auf kein Paketdokument.")]
    MissingPackagePath,
    #[error("Das EPUB-Paketdokument fehlt.")]
    MissingPackage,
    #[error("Das EPUB-Paketdokument ist kein gültiges XML: {0}")]
    InvalidPackageXml(roxmltree::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("NCX ist kein gültiges XML: {0}")]
    InvalidNcxXml(roxmltree::Error),
    #[error("Die EPUB-Datei ist verschlüsselt (DRM) und kann nicht importiert werden.")]
    Encrypted,
    #[error("Der EPUB-Eintrag {path} ist zu groß.")]
    EntryTooLarge { path: String },
    #[error("Der Text der EPUB-Datei ist zu groß.")]
    TextTooLarge,
    #[error("Die EPUB-Datei enthält keinen lesbaren Text.")]
    NoReadableText,
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// Result type of the EPUB parser.
pub type Result<T> = std::result::Result<T, EpubError>;

/// Returns true when the upload should be treated as an EPUB.
///
/// The extension is the quick signal; ZIP magic plus the EPUB mimetype is the
/// fallback for files whose name was lost.
pub fn is_epub(filename: Option<&str>, bytes: &[u8]) -> bool {
    if filename.is_some_and(|name| name.to_ascii_lowercase().ends_with(".epub")) {
        return true;
    }
    if !bytes.starts_with(b"PK\x03\x04") {
        return false;
    }
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return false;
    };
    let Ok(mut entry) = archive.by_name("mimetype") else {
        return false;
    };
    if entry.size() > 1024 {
        return false;
    }
    let mut mimetype = String::new();
    entry
        .by_ref()
        .take(1024)
        .read_to_string(&mut mimetype)
        .is_ok()
        && mimetype.trim() == "application/epub+zip"
}

/// Parses an EPUB from memory.
pub fn parse_epub(bytes: &[u8], lang: Lang) -> Result<EpubBook> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    if archive.len() > MAX_ENTRIES {
        return Err(EpubError::TooManyEntries);
    }

    let names = archive
        .file_names()
        .map(|name| (html::normalize_path(name), name.to_string()))
        .collect::<HashMap<_, _>>();

    let container = html::read_entry(&mut archive, &names, "META-INF/container.xml")?
        .ok_or(EpubError::MissingContainer)?;
    let container = html::decode_text(&container);
    let container = Document::parse(&container).map_err(EpubError::InvalidContainerXml)?;
    let opf_path = container
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "rootfile")
        .and_then(|node| node.attribute("full-path"))
        .map(html::normalize_path)
        .filter(|path| !path.is_empty())
        .ok_or(EpubError::MissingPackagePath)?;

    let opf =
        html::read_entry(&mut archive, &names, &opf_path)?.ok_or(EpubError::MissingPackage)?;
    let opf = html::decode_text(&opf);
    let package = package::parse_package(&opf, &opf_path)?;
    let opf_dir = html::parent_path(&opf_path);
    package::ensure_not_encrypted(&mut archive, &names, &package, &opf_dir)?;

    let toc = toc::read_toc(&mut archive, &names, &package, &opf_dir)?;
    let toc_by_path = toc::toc_titles_by_path(&toc);

    let nav_path = package
        .manifest
        .values()
        .find(|item| {
            item.properties
                .split_whitespace()
                .any(|value| value == "nav")
        })
        .map(|item| item.path.clone());

    let mut docs = Vec::new();
    let mut total_text_bytes = 0u64;
    for idref in &package.spine {
        let Some(item) = package.manifest.get(idref) else {
            continue;
        };
        if !html::is_content_document(&item.media_type) {
            continue;
        }
        if nav_path.as_deref() == Some(item.path.as_str()) {
            continue;
        }
        let Some(bytes) = html::read_entry(&mut archive, &names, &item.path)? else {
            continue;
        };
        total_text_bytes += bytes.len() as u64;
        if total_text_bytes > MAX_TOTAL_TEXT_BYTES {
            return Err(EpubError::TextTooLarge);
        }
        let html = html::decode_text(&bytes);
        let doc_dir = html::parent_path(&item.path);
        let blocks = {
            let mut loader = |path: &str| -> Option<String> {
                let css_bytes = html::read_entry(&mut archive, &names, path).ok().flatten()?;
                if css_bytes.len() > 512 * 1024 {
                    return None;
                }
                Some(html::decode_text(&css_bytes))
            };
            html::extract_blocks(&html, &doc_dir, &mut loader)
        };
        if blocks.is_empty() {
            continue;
        }
        docs.push(toc::DocumentDraft {
            blocks,
            toc_title: toc_by_path.get(&item.path).cloned(),
        });
    }

    let heading_fallback = toc_by_path.is_empty() || (docs.len() == 1 && toc_by_path.len() <= 1);
    let chapters = if heading_fallback {
        toc::chapters_from_headings(docs, lang)
    } else {
        toc::chapters_from_toc(docs, lang)
    };

    let chapters = chapters
        .into_iter()
        .filter_map(|(title, mut blocks)| {
            let title = html::clean_title(&title);
            if blocks.first().is_some_and(|block| {
                toc::is_heading_tag(&block.tag) && toc::same_title(&block.text, &title)
            }) {
                blocks.remove(0);
            }
            let mut builder = StyledBuilder::new();
            for block in &blocks {
                builder.add_styled_paragraph(block.kind, &block.text, &block.runs);
            }
            let styled = builder.build();
            let words = word_tokens(&styled.text).len();
            (words > 0).then_some(EpubChapter {
                title,
                formats: styled.to_payload(),
                content: styled.text,
            })
        })
        .collect::<Vec<_>>();

    if chapters.is_empty() {
        return Err(EpubError::NoReadableText);
    }

    Ok(EpubBook {
        title: package.title,
        chapters,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn build_epub(
        title: &str,
        docs: &[(&str, &str)],
        toc: &[(&str, &str)],
        use_nav: bool,
    ) -> Vec<u8> {
        build_epub_with_extra(title, docs, toc, use_nav, &[])
    }

    fn build_epub_with_extra(
        title: &str,
        docs: &[(&str, &str)],
        toc: &[(&str, &str)],
        use_nav: bool,
        extra: &[(&str, &str)],
    ) -> Vec<u8> {
        let mut files: Vec<(String, String)> = Vec::new();
        files.push(("mimetype".into(), "application/epub+zip".into()));
        files.push((
            "META-INF/container.xml".into(),
            r#"<?xml version="1.0"?>
            <container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
              <rootfiles>
                <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
              </rootfiles>
            </container>"#
                .into(),
        ));

        let mut manifest = String::new();
        let mut spine = String::new();
        for (index, (path, _)) in docs.iter().enumerate() {
            manifest.push_str(&format!(
                r#"<item id="doc{index}" href="{path}" media-type="application/xhtml+xml"/>"#
            ));
            spine.push_str(&format!(r#"<itemref idref="doc{index}"/>"#));
        }

        if use_nav {
            manifest.push_str(
                r#"<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#,
            );
            let mut links = String::new();
            for (label, path) in toc {
                links.push_str(&format!(r#"<li><a href="{path}">{label}</a></li>"#));
            }
            files.push((
                "OEBPS/nav.xhtml".into(),
                format!(
                    r#"<?xml version="1.0" encoding="utf-8"?>
                    <html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
                      <body><nav epub:type="toc"><ol>{links}</ol></nav></body>
                    </html>"#
                ),
            ));
            spine.push_str(r#"<itemref idref="nav"/>"#);
        } else if !toc.is_empty() {
            manifest.push_str(
                r#"<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>"#,
            );
            let mut nav_points = String::new();
            for (index, (label, path)) in toc.iter().enumerate() {
                nav_points.push_str(&format!(
                    r#"<navPoint id="n{index}" playOrder="{order}">
                         <navLabel><text>{label}</text></navLabel>
                         <content src="{path}"/>
                       </navPoint>"#,
                    order = index + 1
                ));
            }
            files.push((
                "OEBPS/toc.ncx".into(),
                format!(
                    r#"<?xml version="1.0" encoding="utf-8"?>
                    <ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
                      <navMap>{nav_points}</navMap>
                    </ncx>"#
                ),
            ));
        }

        let toc_attr = if !use_nav && !toc.is_empty() {
            r#" toc="ncx""#
        } else {
            ""
        };
        files.push((
            "OEBPS/content.opf".into(),
            format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
                <package xmlns="http://www.idpf.org/2007/opf" version="2.0">
                  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
                    <dc:title>{title}</dc:title>
                  </metadata>
                  <manifest>{manifest}</manifest>
                  <spine{toc_attr}>{spine}</spine>
                </package>"#
            ),
        ));

        for (path, html) in docs {
            files.push((format!("OEBPS/{path}"), (*html).to_string()));
        }
        for (name, content) in extra {
            files.push(((*name).to_string(), (*content).to_string()));
        }

        let cursor = Cursor::new(Vec::new());
        let mut writer = zip::ZipWriter::new(cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, content) in files {
            writer.start_file(name, options).unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn doc(body: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
            <html xmlns="http://www.w3.org/1999/xhtml"><body>{body}</body></html>"#
        )
    }

    #[test]
    fn reads_ncx_titles_and_chapter_content() {
        let bytes = build_epub(
            "Mein Buch",
            &[
                ("one.xhtml", &doc("<h1>Eins</h1><p>Der erste Satz.</p>")),
                ("two.xhtml", &doc("<h1>Zwei</h1><p>Der zweite Satz.</p>")),
            ],
            &[("Eins", "one.xhtml"), ("Zwei", "two.xhtml")],
            false,
        );
        let book = parse_epub(&bytes, Lang::De).unwrap();
        assert_eq!(book.title.as_deref(), Some("Mein Buch"));
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title, "Eins");
        assert!(book.chapters[0].content.starts_with("Der erste Satz."));
        assert!(book.chapters[0].content.contains("Der erste Satz."));
        assert_eq!(book.chapters[1].title, "Zwei");
        assert!(book.chapters[1].content.contains("Der zweite Satz."));
    }

    #[test]
    fn a_title_page_with_only_the_chapter_heading_is_dropped() {
        let bytes = build_epub(
            "Buch",
            &[
                ("title.xhtml", &doc("<h1>Titel</h1>")),
                ("one.xhtml", &doc("<h1>Eins</h1><p>Der Text.</p>")),
            ],
            &[("Titel", "title.xhtml"), ("Eins", "one.xhtml")],
            false,
        );
        let book = parse_epub(&bytes, Lang::De).unwrap();
        assert_eq!(book.chapters.len(), 1);
        assert_eq!(book.chapters[0].title, "Eins");
    }

    #[test]
    fn weaves_unlisted_spine_documents_into_the_current_chapter() {
        let bytes = build_epub(
            "Buch",
            &[
                ("one.xhtml", &doc("<h1>Eins</h1><p>Anfang.</p>")),
                ("middle.xhtml", &doc("<p>Mittendrin.</p>")),
                ("two.xhtml", &doc("<h1>Zwei</h1><p>Ende.</p>")),
            ],
            &[("Eins", "one.xhtml"), ("Zwei", "two.xhtml")],
            false,
        );
        let book = parse_epub(&bytes, Lang::De).unwrap();
        assert_eq!(book.chapters.len(), 2);
        assert!(book.chapters[0].content.contains("Mittendrin."));
        assert_eq!(book.chapters[1].title, "Zwei");
    }

    #[test]
    fn front_matter_before_the_first_toc_target_is_kept() {
        let bytes = build_epub(
            "Buch",
            &[
                ("front.xhtml", &doc("<p>Widmung.</p>")),
                ("one.xhtml", &doc("<h1>Eins</h1><p>Anfang.</p>")),
            ],
            &[("Eins", "one.xhtml")],
            false,
        );
        let book = parse_epub(&bytes, Lang::De).unwrap();
        assert_eq!(book.chapters[0].title, "Vorspann");
        assert!(book.chapters[0].content.contains("Widmung."));
        assert_eq!(book.chapters[1].title, "Eins");
    }

    #[test]
    fn single_document_books_are_split_at_top_level_headings() {
        let body = format!(
            "<h1>Alpha</h1><p>{}</p><h1>Beta</h1><p>{}</p>",
            "Ein Satz mit genug Wörtern, damit der Abschnitt nicht als winzig gilt. ".repeat(4),
            "Noch ein Satz mit genug Wörtern für den zweiten Abschnitt. ".repeat(4)
        );
        let bytes = build_epub("Buch", &[("book.xhtml", &doc(&body))], &[], false);
        let book = parse_epub(&bytes, Lang::De).unwrap();
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title, "Alpha");
        assert_eq!(book.chapters[1].title, "Beta");
    }

    #[test]
    fn nav_document_is_not_imported_as_a_chapter() {
        let bytes = build_epub(
            "Buch",
            &[("one.xhtml", &doc("<h1>Eins</h1><p>Text.</p>"))],
            &[("Eins", "one.xhtml")],
            true,
        );
        let book = parse_epub(&bytes, Lang::De).unwrap();
        assert_eq!(book.chapters.len(), 1);
        assert!(!book.chapters[0].content.contains("Eins</a>"));
    }

    #[test]
    fn scripts_styles_and_images_are_ignored() {
        let bytes = build_epub(
            "Buch",
            &[(
                "one.xhtml",
                &doc("<h1>Eins</h1><script>alert('x')</script><style>.x{}</style><p>Nur dieser Text.</p><img src=\"x.png\" alt=\"Bild\"/>"),
            )],
            &[],
            false,
        );
        let book = parse_epub(&bytes, Lang::De).unwrap();
        let content = &book.chapters[0].content;
        assert!(content.contains("Nur dieser Text."));
        assert!(!content.contains("alert"));
        assert!(!content.contains(".x"));
        assert!(!content.contains("Bild"));
    }

    #[test]
    fn image_only_books_are_rejected() {
        let bytes = build_epub(
            "Buch",
            &[("one.xhtml", &doc("<img src=\"cover.png\" alt=\"Cover\"/>"))],
            &[],
            false,
        );
        let error = parse_epub(&bytes, Lang::De).unwrap_err().to_string();
        assert!(error.contains("lesbaren Text"));
    }

    #[test]
    fn semantic_formatting_from_tags_and_css_is_kept() {
        use crate::text::{BlockKind, StyledText, FMT_BOLD, FMT_ITALIC, FMT_UNDERLINE};

        let doc = r#"<?xml version="1.0" encoding="utf-8"?>
        <html xmlns="http://www.w3.org/1999/xhtml"><head><link rel="stylesheet" href="style.css"/></head>
        <body><h1>Eins</h1><p>Ein <strong>fetter</strong> <em>kursiver</em> <span class="it">auch kursiv</span> <span style="text-decoration: underline">unterstrichen</span> Text.</p><blockquote><p>Zitat.</p></blockquote><hr/></body></html>"#;
        let bytes = build_epub_with_extra(
            "Buch",
            &[("one.xhtml", doc)],
            &[],
            false,
            &[("OEBPS/style.css", ".it { font-style: italic; }")],
        );
        let book = parse_epub(&bytes, Lang::De).unwrap();
        let chapter = &book.chapters[0];
        let styled = StyledText::from_payload(
            chapter.content.clone(),
            chapter.formats.as_deref().expect("formatting kept"),
        );
        let at = |needle: &str| {
            let start = styled.text.find(needle).expect(needle);
            start..start + needle.len()
        };
        assert_eq!(styled.flags_at(at("fetter")), FMT_BOLD);
        assert_eq!(styled.flags_at(at("kursiver")), FMT_ITALIC);
        assert_eq!(styled.flags_at(at("auch kursiv")), FMT_ITALIC);
        assert_eq!(styled.flags_at(at("unterstrichen")), FMT_UNDERLINE);
        assert_eq!(styled.kind_for_paragraph(1), BlockKind::Blockquote);
        assert_eq!(styled.kind_for_paragraph(2), BlockKind::SceneBreak);
        assert!(!styled.text.contains("<strong>"), "raw markup must not leak");
    }

    #[test]
    fn encrypted_content_is_rejected() {
        let bytes = build_epub_with_extra(
            "Buch",
            &[("one.xhtml", &doc("<p>Text.</p>"))],
            &[],
            false,
            &[(
                "META-INF/encryption.xml",
                r#"<?xml version="1.0"?>
                <encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                  <EncryptedData>
                    <CipherData><CipherReference URI="OEBPS/one.xhtml"/></CipherData>
                  </EncryptedData>
                </encryption>"#,
            )],
        );
        let error = parse_epub(&bytes, Lang::De).unwrap_err().to_string();
        assert!(error.contains("verschlüsselt"));
    }

    #[test]
    fn font_only_encryption_does_not_block_text() {
        let bytes = build_epub_with_extra(
            "Buch",
            &[("one.xhtml", &doc("<p>Text.</p>"))],
            &[],
            false,
            &[(
                "META-INF/encryption.xml",
                r#"<?xml version="1.0"?>
                <encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                  <EncryptedData>
                    <CipherData><CipherReference URI="OEBPS/font.otf"/></CipherData>
                  </EncryptedData>
                </encryption>"#,
            )],
        );
        let book = parse_epub(&bytes, Lang::De).unwrap();
        assert_eq!(book.chapters.len(), 1);
    }

    #[test]
    fn detects_epub_by_extension_or_mimetype() {
        let bytes = build_epub("Buch", &[("one.xhtml", &doc("<p>Text.</p>"))], &[], false);
        assert!(is_epub(Some("Buch.epub"), &bytes));
        assert!(is_epub(Some("Buch.bin"), &bytes));
        assert!(!is_epub(Some("Buch.txt"), b"plain text"));
    }
}
