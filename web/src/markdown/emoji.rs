//! Emoji shortcode replacement (`:rocket:` → 🚀).
//!
//! Only called for `pulldown-cmark` `Text` events, so fenced code blocks,
//! inline code and raw HTML are never touched.

/// Replaces GitHub-style `:name:` shortcodes with their emoji.
///
/// A candidate is only considered when the text between the colons consists of
/// `[A-Za-z0-9_+-]`, which keeps timestamps such as `12:30:45` unchanged.
pub fn replace_shortcodes(text: &str) -> String {
    if !text.contains(':') {
        return text.to_owned();
    }
    let mut output = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b':' {
            let next = text[index..]
                .chars()
                .next()
                .map(|character| character.len_utf8())
                .unwrap_or(1);
            output.push_str(&text[index..index + next]);
            index += next;
            continue;
        }
        // Find the next colon and validate the shortcode body.
        let mut end = index + 1;
        let mut valid = false;
        while end < bytes.len() {
            let byte = bytes[end];
            if byte == b':' {
                valid = end > index + 1;
                break;
            }
            if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'+' | b'-') {
                end += 1;
                continue;
            }
            break;
        }
        if !valid {
            output.push(':');
            index += 1;
            continue;
        }
        let name = &text[index + 1..end];
        match emojis::get_by_shortcode(name) {
            Some(emoji) => {
                output.push_str(emoji.as_str());
                index = end + 1;
            }
            None => {
                output.push(':');
                index += 1;
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_known_shortcodes() {
        assert_eq!(replace_shortcodes(":rocket:"), "🚀");
        assert_eq!(replace_shortcodes("hello :smile: world"), "hello 😄 world");
    }

    #[test]
    fn leaves_timestamps_and_unknown_names_alone() {
        assert_eq!(replace_shortcodes("12:30:45"), "12:30:45");
        assert_eq!(
            replace_shortcodes(":not_a_real_emoji:"),
            ":not_a_real_emoji:"
        );
        assert_eq!(replace_shortcodes("http://a:b"), "http://a:b");
    }

    #[test]
    fn does_not_need_a_closing_colon_to_copy_text() {
        assert_eq!(replace_shortcodes(":smi"), ":smi");
    }
}
