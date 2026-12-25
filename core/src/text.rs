use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Removes the differences people ignore when they compare text: case and accents.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.nfkd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect()
}

/// Key that sorts text the way people expect: case and accents are ignored, and leading
/// punctuation such as the quote in `"Heroes"` is skipped.
pub fn sort_key(text: &str) -> String {
    let key = fold(text);
    let trimmed = key.trim_start_matches(|c: char| !c.is_alphanumeric());
    if trimmed.is_empty() { key } else { trimmed.trim_end().to_owned() }
}

/// Turns what the user typed into an FTS5 query where every word is a prefix match.
/// Returns `None` when there is nothing to search for.
pub fn fts_query(input: &str) -> Option<String> {
    let words: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric() && !is_combining_mark(c))
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_key_ignores_case_accents_and_leading_punctuation() {
        assert_eq!(sort_key("Émilie"), "emilie");
        assert_eq!(sort_key("\"Heroes\""), "heroes\"");
        assert_eq!(sort_key("???"), "???");
    }

    #[test]
    fn fts_query_cannot_be_injected() {
        assert_eq!(fts_query("ac/dc NOT\""), Some("\"ac\"* \"dc\"* \"NOT\"*".into()));
        assert_eq!(fts_query(" \"* "), None);
    }
}
