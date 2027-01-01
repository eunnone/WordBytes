//! EPUB package document: container.xml and the OPF manifest/spine.

use std::collections::{HashMap, HashSet};
use std::io::Read;

use super::Result;
use roxmltree::Document;

use super::html::{self, clean_title, is_content_document};

#[derive(Debug, Clone)]
pub(crate) struct ManifestItem {
    pub(crate) path: String,
    pub(crate) media_type: String,
    pub(crate) properties: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Package {
    pub(crate) title: Option<String>,
    pub(crate) manifest: HashMap<String, ManifestItem>,
    pub(crate) spine: Vec<String>,
    pub(crate) ncx_id: Option<String>,
}

pub(crate) fn parse_package(xml: &str, opf_path: &str) -> Result<Package> {
    let document = Document::parse(xml).map_err(super::EpubError::InvalidPackageXml)?;
    let opf_dir = html::parent_path(opf_path);

    let title = document
        .descendants()
        .find(|node| {
            node.is_element()
                && node.tag_name().name() == "title"
                && node
                    .parent()
                    .is_some_and(|parent| parent.tag_name().name() == "metadata")
        })
        .and_then(|node| node.text())
        .map(clean_title)
        .filter(|title| !title.is_empty());

    let mut manifest = HashMap::new();
    for item in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "item")
    {
        let Some(id) = item.attribute("id") else {
            continue;
        };
        let Some(href) = item.attribute("href") else {
            continue;
        };
        let path = html::resolve_href(&opf_dir, href);
        manifest.insert(
            id.to_string(),
            ManifestItem {
                path,
                media_type: item.attribute("media-type").unwrap_or("").to_string(),
                properties: item.attribute("properties").unwrap_or("").to_string(),
            },
        );
    }

    let mut spine = Vec::new();
    let mut ncx_id = None;
    if let Some(node) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "spine")
    {
        ncx_id = node.attribute("toc").map(str::to_string);
        for itemref in node
            .children()
            .filter(|child| child.is_element() && child.tag_name().name() == "itemref")
        {
            if itemref.attribute("linear") == Some("no") {
                continue;
            }
            if let Some(idref) = itemref.attribute("idref") {
                spine.push(idref.to_string());
            }
        }
    }

    Ok(Package {
        title,
        manifest,
        spine,
        ncx_id,
    })
}

pub(crate) fn ensure_not_encrypted<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    names: &HashMap<String, String>,
    package: &Package,
    opf_dir: &str,
) -> Result<()> {
    let Some(bytes) = html::read_entry(archive, names, "META-INF/encryption.xml")? else {
        return Ok(());
    };
    let xml = html::decode_text(&bytes);
    let Ok(document) = Document::parse(&xml) else {
        return Ok(());
    };
    let content_paths = package
        .manifest
        .values()
        .filter(|item| is_content_document(&item.media_type))
        .map(|item| item.path.clone())
        .collect::<HashSet<_>>();
    for node in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "CipherReference")
    {
        let Some(uri) = node.attribute("URI") else {
            continue;
        };
        let root_path = html::resolve_href("", uri);
        let opf_path = html::resolve_href(opf_dir, uri);
        if content_paths.contains(&root_path) || content_paths.contains(&opf_path) {
            return Err(super::EpubError::Encrypted);
        }
    }
    Ok(())
}
