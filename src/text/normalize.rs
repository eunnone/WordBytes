//! Unicode normalization for text and comparison keys.

use unicode_normalization::UnicodeNormalization;

/// Returns the text in Unicode NFC.
pub fn normalize_text(s: &str) -> String {
    s.nfc().collect()
}

/// Returns the comparison key: NFC, then Unicode lowercase.
pub fn normalize_key(s: &str) -> String {
    normalize_text(s).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nfc_normalizes_decomposed_umlauts() {
        let decomposed = "Ha\u{0308}user"; // a + combining diaeresis
        assert_eq!(normalize_text(decomposed), "Häuser");
        assert_eq!(normalize_key(decomposed), "häuser");
        assert_eq!(normalize_key("HÄUSER"), "häuser");
    }

    #[test]
    fn sharp_s_lowercases_but_does_not_merge_with_ss() {
        assert_eq!(normalize_key("STRAẞE"), "straße");
        assert_ne!(normalize_key("STRASSE"), normalize_key("Straße"));
    }
}
