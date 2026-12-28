//! External sentence translation links (Google Translate, German → English).

/// Builds the Google Translate URL for a German sentence. Returns an empty
/// string when there is no sentence to translate.
pub fn sentence_translate_url(sentence: &str) -> String {
    let sentence = sentence.trim();
    if sentence.is_empty() {
        return String::new();
    }
    format!(
        "https://translate.google.com/?sl=de&tl=en&text={}&op=translate",
        urlencoding::encode(sentence)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_german_sentences_for_google_translate() {
        let url = sentence_translate_url("Hallo Welt!");
        assert_eq!(
            url,
            "https://translate.google.com/?sl=de&tl=en&text=Hallo%20Welt%21&op=translate"
        );
        let umlauts = sentence_translate_url("  Die Häuser sind schön?  ");
        assert_eq!(
            umlauts,
            "https://translate.google.com/?sl=de&tl=en&text=Die%20H%C3%A4user%20sind%20sch%C3%B6n%3F&op=translate"
        );
        let symbols = sentence_translate_url("A & B = C #1");
        assert_eq!(
            symbols,
            "https://translate.google.com/?sl=de&tl=en&text=A%20%26%20B%20%3D%20C%20%231&op=translate"
        );
    }

    #[test]
    fn empty_sentence_has_no_url() {
        assert_eq!(sentence_translate_url(""), "");
        assert_eq!(sentence_translate_url("   "), "");
    }
}
