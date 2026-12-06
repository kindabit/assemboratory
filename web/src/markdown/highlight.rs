//! Syntax highlighting for closed fenced code blocks.
//!
//! Highlighting is synchronous and only happens when a fence is closed (or the
//! message is finished). The generated HTML is trusted: syntect escapes all
//! code text.

use std::{cell::RefCell, collections::HashMap};

use syntect::{
    highlighting::{Theme, ThemeSet},
    html::highlighted_html_for_string,
    parsing::SyntaxSet,
};

const CACHE_LIMIT: usize = 32;
const MAX_HIGHLIGHT_BYTES: usize = 4 * 1024;

thread_local! {
    static HIGHLIGHTER: RefCell<Highlighter> = RefCell::new(Highlighter::new());
}

struct Highlighter {
    syntaxes: SyntaxSet,
    theme: Theme,
    cache: HashMap<u64, Option<String>>,
}

impl Highlighter {
    fn new() -> Self {
        let syntaxes = SyntaxSet::load_defaults_newlines();
        let themes = ThemeSet::load_defaults();
        let theme = themes
            .themes
            .get("InspiredGitHub")
            .or_else(|| themes.themes.get("base16-ocean.light"))
            .or_else(|| themes.themes.values().next())
            .cloned()
            .unwrap_or_default();
        Self {
            syntaxes,
            theme,
            cache: HashMap::new(),
        }
    }

    fn highlight(&mut self, language: &str, code: &str) -> Option<String> {
        let key = cache_key(language, code);
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }
        let result = self.highlight_uncached(language, code);
        if self.cache.len() >= CACHE_LIMIT {
            self.cache.clear();
        }
        self.cache.insert(key, result.clone());
        result
    }

    fn highlight_uncached(&self, language: &str, code: &str) -> Option<String> {
        let syntax = self
            .syntaxes
            .find_syntax_by_token(language)
            .or_else(|| self.syntaxes.find_syntax_by_extension(language))?;
        if syntax.name == "Plain Text" {
            return None;
        }
        let html = highlighted_html_for_string(code, &self.syntaxes, syntax, &self.theme).ok()?;
        let start = html.find('>').map_or(0, |index| index + 1);
        let end = html.rfind("</pre>").unwrap_or(html.len());
        (start < end).then(|| html[start..end].to_owned())
    }
}

fn cache_key(language: &str, code: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in language.bytes().chain([0]).chain(code.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Returns highlighted inner HTML (without the outer `<pre>`), or `None` when
/// the language is unknown or highlighting fails.
pub fn highlight(language: &str, code: &str) -> Option<String> {
    if code.len() > MAX_HIGHLIGHT_BYTES {
        // Highlighting a large block synchronously would block the frame for
        // hundreds of milliseconds. Plain text is preferable to a frozen UI.
        return None;
    }
    HIGHLIGHTER.with(|highlighter| highlighter.borrow_mut().highlight(language, code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_rust_and_escapes_html() {
        let html = highlight("rust", "fn main() { println!(\"<x>\"); }").expect("rust syntax");
        assert!(html.contains("span"));
        assert!(!html.contains("<x>"));
        assert!(!html.contains("<pre"));
    }

    #[test]
    fn unknown_language_falls_back_to_plain_text() {
        assert!(highlight("not-a-language", "hello").is_none());
    }

    #[test]
    fn very_large_blocks_skip_highlighting() {
        let code = "x".repeat(MAX_HIGHLIGHT_BYTES + 1);
        assert!(highlight("rust", &code).is_none());
    }
}
