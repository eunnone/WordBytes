//! Minimal CSS subset for EPUB references: only the declarations that map to
//! semantic inline formatting (`font-style`, `font-weight`, `text-decoration`,
//! `vertical-align`, `font-variant`, monospace `font-family`, `display:none`)
//! are interpreted. Selectors supported: tag, `.class`, `#id` and compounds
//! thereof, comma lists; combinators and pseudo-classes are approximated by
//! matching the last compound. The cascade is approximated by specificity
//! (id > class > tag), then document order; inline `style` always wins.

use crate::text::{FMT_BOLD, FMT_CODE, FMT_ITALIC, FMT_SMALLCAPS, FMT_STRIKE, FMT_SUB, FMT_SUPER, FMT_UNDERLINE};

#[derive(Debug, Clone)]
pub(crate) struct CssRule {
    tag: Option<String>,
    classes: Vec<String>,
    id: Option<String>,
    specificity: u32,
    order: usize,
    decls: Vec<(String, String)>,
}

/// Parses stylesheet texts (in document order) into flat rules.
pub(crate) fn parse_stylesheets(texts: &[String]) -> Vec<CssRule> {
    let mut rules = Vec::new();
    let mut order = 0usize;
    for text in texts {
        let cleaned = strip_comments(text);
        let bytes = cleaned.as_bytes();
        let mut pos = 0usize;
        while pos < bytes.len() {
            let Some(open) = find_byte(bytes, pos, b'{') else {
                break;
            };
            let selector_text = cleaned[pos..open].trim().to_string();
            // Find the matching close, tolerating one level of nesting;
            // at-rules (@media, @font-face, …) are skipped wholesale.
            let (body_end, next_pos) = match_block(bytes, open);
            let body = &cleaned[open + 1..body_end];
            if !selector_text.starts_with('@') && !selector_text.is_empty() {
                let decls = parse_decls(body);
                if !decls.is_empty() {
                    for selector in selector_text.split(',') {
                        if let Some(rule) = parse_selector(selector.trim(), decls.clone(), order) {
                            rules.push(rule);
                            order += 1;
                        }
                    }
                }
            }
            pos = next_pos;
        }
    }
    rules
}

fn find_byte(bytes: &[u8], from: usize, needle: u8) -> Option<usize> {
    bytes.iter().skip(from).position(|b| *b == needle).map(|i| i + from)
}

/// Returns `(index of matching '}', index after it)` for the block opening
/// at `open`, or end-of-input when unbalanced.
fn match_block(bytes: &[u8], open: usize) -> (usize, usize) {
    let mut depth = 0usize;
    let mut index = open;
    while index < bytes.len() {
        match bytes[index] {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return (index, index + 1);
                }
            }
            _ => {}
        }
        index += 1;
    }
    (bytes.len(), bytes.len())
}

fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn parse_decls(body: &str) -> Vec<(String, String)> {
    body.split(';')
        .filter_map(|part| {
            let (prop, value) = part.split_once(':')?;
            let value = value.trim().to_ascii_lowercase();
            let value = value.strip_suffix("!important").unwrap_or(&value).trim().to_string();
            Some((prop.trim().to_ascii_lowercase(), value))
        })
        .collect()
}

fn parse_selector(selector: &str, decls: Vec<(String, String)>, order: usize) -> Option<CssRule> {
    if selector.contains('[') {
        return None;
    }
    // Approximate combinators and pseudo-classes: match the last compound
    // with pseudo selectors cut off.
    let compound = selector
        .rsplit(|c: char| c.is_whitespace() || matches!(c, '>' | '+' | '~'))
        .next()?
        .trim();
    let compound = compound.split(':').next()?;
    if compound.is_empty() {
        return None;
    }
    let bytes = compound.as_bytes();
    let mut index = 0usize;
    let mut tag: Option<String> = None;
    let mut classes = Vec::new();
    let mut id: Option<String> = None;
    // Optional leading tag name or '*'.
    if bytes.get(index) == Some(&b'*') {
        index += 1;
    } else if bytes.get(index).is_some_and(|b| b.is_ascii_alphabetic()) {
        let start = index;
        while index < bytes.len() && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'-' || bytes[index] == b'_') {
            index += 1;
        }
        tag = Some(compound[start..index].to_ascii_lowercase());
    }
    while index < bytes.len() {
        let marker = bytes[index];
        if marker != b'.' && marker != b'#' {
            return None;
        }
        index += 1;
        let start = index;
        while index < bytes.len() && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'-' || bytes[index] == b'_') {
            index += 1;
        }
        if start == index {
            return None;
        }
        if marker == b'.' {
            classes.push(compound[start..index].to_string());
        } else {
            id = Some(compound[start..index].to_string());
        }
    }
    if tag.is_none() && classes.is_empty() && id.is_none() {
        return None;
    }
    let specificity = id.is_some() as u32 * 100
        + classes.len() as u32 * 10
        + u32::from(tag.is_some());
    Some(CssRule {
        tag,
        classes,
        id,
        specificity,
        order,
        decls,
    })
}

/// Applies matching rules and the inline `style` to `inherited` flags.
/// Returns `None` when the element is `display: none` (content hidden).
pub(crate) fn element_flags(
    rules: &[CssRule],
    tag: &str,
    classes: &[String],
    id: Option<&str>,
    inline_style: Option<&str>,
    inherited: u8,
) -> Option<u8> {
    let mut matching: Vec<&CssRule> = rules
        .iter()
        .filter(|rule| {
            rule.tag.as_deref().is_none_or(|t| t == tag)
                && rule.classes.iter().all(|c| classes.contains(c))
                && rule.id.as_deref().is_none_or(|i| Some(i) == id)
        })
        .collect();
    matching.sort_by_key(|rule| (rule.specificity, rule.order));
    let mut flags = inherited;
    for rule in matching {
        for (prop, value) in &rule.decls {
            flags = apply_decl(flags, prop, value)?;
        }
    }
    if let Some(style) = inline_style {
        for (prop, value) in parse_decls(style) {
            flags = apply_decl(flags, &prop, &value)?;
        }
    }
    Some(flags)
}

fn apply_decl(flags: u8, prop: &str, value: &str) -> Option<u8> {
    let mut flags = flags;
    match prop {
        "display" => {
            if value == "none" {
                return None;
            }
        }
        "font-style" => {
            if value.contains("italic") || value.contains("oblique") {
                flags |= FMT_ITALIC;
            } else if value == "normal" {
                flags &= !FMT_ITALIC;
            }
        }
        "font-weight" => {
            if value == "bold" || value == "bolder" {
                flags |= FMT_BOLD;
            } else if value == "normal" || value == "lighter" {
                flags &= !FMT_BOLD;
            } else if let Ok(weight) = value.parse::<u32>() {
                if weight >= 600 {
                    flags |= FMT_BOLD;
                } else if weight <= 500 {
                    flags &= !FMT_BOLD;
                }
            }
        }
        "text-decoration" | "text-decoration-line" => {
            if value == "none" {
                flags &= !(FMT_UNDERLINE | FMT_STRIKE);
            } else {
                if value.contains("underline") {
                    flags |= FMT_UNDERLINE;
                } else {
                    flags &= !FMT_UNDERLINE;
                }
                if value.contains("line-through") {
                    flags |= FMT_STRIKE;
                } else {
                    flags &= !FMT_STRIKE;
                }
            }
        }
        "vertical-align" => {
            if value == "super" {
                flags = (flags | FMT_SUPER) & !FMT_SUB;
            } else if value == "sub" {
                flags = (flags | FMT_SUB) & !FMT_SUPER;
            } else if value == "baseline" {
                flags &= !(FMT_SUPER | FMT_SUB);
            }
        }
        "font-variant" | "font-variant-caps" => {
            if value.contains("small-caps") {
                flags |= FMT_SMALLCAPS;
            } else if value == "normal" {
                flags &= !FMT_SMALLCAPS;
            }
        }
        "font-family" => {
            if value.contains("monospace")
                || value.contains("courier")
                || value.contains("consolas")
                || value.contains("menlo")
            {
                flags |= FMT_CODE;
            }
        }
        _ => {}
    }
    Some(flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::FMT_BOLD;

    #[test]
    fn class_and_inline_styles_become_flags() {
        let rules = parse_stylesheets(&[
            ".it { font-style: italic; } p.b { font-weight: bold; } #x { text-decoration: underline; }".to_string(),
        ]);
        let classes = vec!["it".to_string()];
        assert_eq!(
            element_flags(&rules, "span", &classes, None, None, 0),
            Some(FMT_ITALIC)
        );
        assert_eq!(
            element_flags(&rules, "p", &["b".to_string()], None, None, 0),
            Some(FMT_BOLD)
        );
        assert_eq!(
            element_flags(&rules, "span", &[], Some("x"), Some("vertical-align: super"), 0),
            Some(FMT_UNDERLINE | FMT_SUPER)
        );
        // Inline normal weight clears an inherited bold.
        assert_eq!(
            element_flags(&rules, "span", &[], None, Some("font-weight: normal"), FMT_BOLD),
            Some(0)
        );
        assert_eq!(
            element_flags(&rules, "span", &[], None, Some("display: none"), 0),
            None
        );
    }

    #[test]
    fn specificity_and_at_rules() {
        let rules = parse_stylesheets(&[
            "span { font-style: italic; } .x { font-style: normal; } @media print { .x { font-weight: bold; } }".to_string(),
        ]);
        // Class (10) beats tag (1); the @media block is skipped entirely.
        assert_eq!(
            element_flags(&rules, "span", &["x".to_string()], None, None, 0),
            Some(0)
        );
    }
}
