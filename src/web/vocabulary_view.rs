//! URL and link view-model for the Vocabulary list page.

use crate::models::TermSort;

/// All filter/sort/pagination links of one Vocabulary list response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct VocabularyLinks {
    pub(crate) word_sort_url: String,
    pub(crate) pos_sort_url: String,
    pub(crate) meaning_sort_url: String,
    pub(crate) status_sort_url: String,
    pub(crate) frequency_sort_url: String,
    pub(crate) export_url: String,
    pub(crate) all_url: String,
    pub(crate) base_url: String,
    pub(crate) form_url: String,
    pub(crate) prev_url: String,
    pub(crate) next_url: String,
}

/// Inputs needed to build every Vocabulary link for one request.
pub(crate) struct VocabularyLinkInput<'a> {
    pub(crate) q: &'a str,
    pub(crate) status_value: &'a str,
    pub(crate) pos_value: &'a str,
    pub(crate) sort_value: &'a str,
    pub(crate) dir_value: &'a str,
    pub(crate) kind_value: &'a str,
    pub(crate) base_value: &'a str,
    pub(crate) per_page_value: &'a str,
    pub(crate) page: i64,
    pub(crate) sort: TermSort,
    pub(crate) descending: bool,
}

impl VocabularyLinks {
    pub(crate) fn build(input: &VocabularyLinkInput<'_>) -> Self {
        let q = input.q;
        let status = input.status_value;
        let pos = input.pos_value;
        let sort = input.sort_value;
        let dir = input.dir_value;
        let kind = input.kind_value;
        let base = input.base_value;
        let per_page = input.per_page_value;
        let sort_link = |column: TermSort, key: &str| {
            filter_url(
                "/vocabulary",
                q,
                status,
                pos,
                key,
                next_dir(input.sort, input.descending, column),
                kind,
                base,
                per_page,
            )
        };
        Self {
            word_sort_url: sort_link(TermSort::Alphabetical, "alphabetical"),
            pos_sort_url: sort_link(TermSort::PartOfSpeech, "pos"),
            meaning_sort_url: sort_link(TermSort::Meaning, "meaning"),
            status_sort_url: sort_link(TermSort::Status, "status"),
            frequency_sort_url: sort_link(TermSort::Frequency, "frequency"),
            export_url: filter_url("/export.csv", q, status, pos, sort, dir, kind, base, ""),
            all_url: filter_url("/vocabulary", q, status, pos, sort, dir, "all", "", per_page),
            base_url: filter_url("/vocabulary", q, status, pos, sort, dir, "base", "", per_page),
            form_url: filter_url("/vocabulary", q, status, pos, sort, dir, "form", "", per_page),
            prev_url: page_url(
                input.page.saturating_sub(1).max(1),
                q,
                status,
                pos,
                sort,
                dir,
                kind,
                base,
                per_page,
            ),
            next_url: page_url(
                input.page.saturating_add(1),
                q,
                status,
                pos,
                sort,
                dir,
                kind,
                base,
                per_page,
            ),
        }
    }
}

/// Direction a column header should link to: clicking the active column
/// toggles it, clicking another starts from its natural direction.
pub(crate) fn next_dir(current: TermSort, descending: bool, column: TermSort) -> &'static str {
    if current == column {
        if descending {
            "asc"
        } else {
            "desc"
        }
    } else if matches!(column, TermSort::RecentlyUpdated) {
        "desc"
    } else {
        "asc"
    }
}

pub(crate) fn sort_key(sort: TermSort) -> &'static str {
    match sort {
        TermSort::Alphabetical => "alphabetical",
        TermSort::PartOfSpeech => "pos",
        TermSort::Meaning => "meaning",
        TermSort::Status => "status",
        TermSort::Frequency => "frequency",
        TermSort::RecentlyUpdated => "recent",
    }
}

#[allow(clippy::too_many_arguments)]
fn page_url(
    page: i64,
    q: &str,
    status: &str,
    pos: &str,
    sort: &str,
    dir: &str,
    kind: &str,
    base: &str,
    per_page: &str,
) -> String {
    filter_url("/vocabulary", q, status, pos, sort, dir, kind, base, per_page)
        + &format!("&page={page}")
}

#[allow(clippy::too_many_arguments)]
fn filter_url(
    path: &str,
    q: &str,
    status: &str,
    pos: &str,
    sort: &str,
    dir: &str,
    kind: &str,
    base: &str,
    per_page: &str,
) -> String {
    let mut url = format!(
        "{path}?q={}&status={}&sort={}&dir={}&kind={}",
        urlencoding::encode(q),
        urlencoding::encode(status),
        urlencoding::encode(sort),
        urlencoding::encode(dir),
        urlencoding::encode(kind)
    );
    if !pos.trim().is_empty() {
        url.push_str(&format!("&pos={}", urlencoding::encode(pos)));
    }
    if !base.trim().is_empty() {
        url.push_str(&format!("&base={}", urlencoding::encode(base)));
    }
    if !per_page.trim().is_empty() && per_page != "100" {
        url.push_str(&format!("&per_page={}", urlencoding::encode(per_page)));
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_cover_sort_direction_and_pagination() {
        let links = VocabularyLinks::build(&VocabularyLinkInput {
            q: "haus",
            status_value: "unknown",
            pos_value: "",
            sort_value: "alphabetical",
            dir_value: "asc",
            kind_value: "base",
            base_value: "",
            per_page_value: "100",
            page: 2,
            sort: TermSort::Alphabetical,
            descending: false,
        });
        assert!(links.word_sort_url.contains("sort=alphabetical&dir=desc"));
        assert!(links.status_sort_url.contains("sort=status&dir=asc"));
        assert!(links.prev_url.ends_with("&page=1"));
        assert!(links.next_url.ends_with("&page=3"));
        assert!(links.all_url.contains("kind=all"));
        assert!(links.export_url.starts_with("/export.csv?"));
    }
}
