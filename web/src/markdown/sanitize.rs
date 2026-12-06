//! URL, attribute and class allow-lists.
//!
//! This module is pure: it has no DOM dependency and is fully unit-tested on
//! the host.

/// Placeholder URL used by `remend` for a link whose destination has not been
/// streamed yet. Such a link is rendered as plain text.
pub const INCOMPLETE_LINK: &str = "streamdown:incomplete-link";

/// Placeholder destination for an image whose alt text or URL is still
/// streaming.
pub const INCOMPLETE_IMAGE: &str = "streamdown:incomplete-image";

/// Whether a URL is safe to put in `href`.
pub fn safe_link_url(raw: &str) -> Option<String> {
    let url = raw.trim();
    if url.is_empty() {
        return None;
    }
    // Browsers ignore leading ASCII control characters in URLs; strip them
    // before looking at the scheme so `java\nscript:` cannot slip through.
    let cleaned: String = url
        .chars()
        .skip_while(|character| character.is_ascii_control() || character.is_whitespace())
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    if cleaned.eq_ignore_ascii_case(INCOMPLETE_LINK) {
        return None;
    }
    let probe: String = cleaned
        .chars()
        .filter(|character| !character.is_ascii_control() && !character.is_whitespace())
        .collect();
    let lower = probe.to_ascii_lowercase();
    if lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("file:")
        || lower.starts_with("data:")
    {
        return None;
    }
    if has_scheme(&probe) {
        let scheme = probe
            .split_once(':')
            .map(|(scheme, _)| scheme.to_ascii_lowercase())
            .unwrap_or_default();
        return matches!(scheme.as_str(), "http" | "https" | "mailto" | "tel").then_some(cleaned);
    }
    Some(cleaned)
}

/// Whether a URL is safe to put in `src` for an image.
pub fn safe_image_url(raw: &str) -> Option<String> {
    let url = raw.trim();
    if url.is_empty() || url == INCOMPLETE_LINK || url == INCOMPLETE_IMAGE {
        return None;
    }
    let lower = url.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("data:") {
        let mime = rest.split([';', ',']).next().unwrap_or_default();
        return matches!(
            mime,
            "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif"
        )
        .then(|| url.to_owned());
    }
    safe_link_url(url)
}

fn has_scheme(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once(':') else {
        return false;
    };
    if scheme.starts_with('/') || scheme.contains(['/', '?', '#']) {
        return false;
    }
    let mut chars = scheme.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && chars.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
}

/// A language name used for a code-block class and label.
pub fn safe_language(raw: &str) -> Option<String> {
    let language = raw.split_whitespace().next()?.trim();
    if language.is_empty() || language.len() > 32 {
        return None;
    }
    language
        .chars()
        .all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '+' | '#' | '.' | '-')
        })
        .then(|| language.to_ascii_lowercase())
}

/// Sanitizes an SVG string produced by mermaid before it is injected with
/// `innerHTML`. Mermaid already runs in strict security mode; this is the
/// second line of defence.
///
/// Removes scripts and other active containers, `on*` handlers, external
/// `href`/`src` references and external CSS `url()` / `@import` rules. Internal
/// fragment references (`#id`) and `data:image/*` sources stay.
pub fn sanitize_svg(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(index) = rest.find('<') {
        out.push_str(&rest[..index]);
        rest = &rest[index..];
        if rest.starts_with("<!--") {
            if let Some(end) = rest.find("-->") {
                rest = &rest[end + 3..];
            } else {
                break;
            }
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            if let Some(end) = rest.find("]]>") {
                // CDATA may contain markup-like text; drop it rather than
                // reinterpreting it as HTML.
                rest = &rest[end + 3..];
            } else {
                break;
            }
            continue;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            if let Some(end) = rest.find('>') {
                rest = &rest[end + 1..];
            } else {
                break;
            }
            continue;
        }
        let Some(tag_end) = find_tag_end(rest) else {
            break;
        };
        let tag = &rest[..=tag_end];
        if tag.trim_start().starts_with("</") {
            if let Some(name) = tag_name(tag) {
                out.push_str(&format!("</{name}>"));
            }
            rest = &rest[tag_end + 1..];
            continue;
        }
        if let Some(name) = tag_name(tag) {
            let lower = name.to_ascii_lowercase();
            if lower == "style" {
                let Some(close_offset) = find_ascii_case_insensitive(rest, "</style>") else {
                    // An unterminated style block is dropped.
                    break;
                };
                let content = &rest[tag.len()..close_offset];
                if !style_content_is_safe(content) {
                    rest = &rest[close_offset + "</style>".len()..];
                    continue;
                }
            } else if is_active_container(&lower) {
                if lower == "script" || lower == "iframe" || lower == "object" || lower == "embed" {
                    let closing = format!("</{lower}>");
                    if let Some(offset) = find_ascii_case_insensitive(rest, &closing) {
                        rest = &rest[offset + closing.len()..];
                    } else {
                        rest = &rest[tag_end + 1..];
                    }
                } else {
                    rest = &rest[tag_end + 1..];
                }
                continue;
            } else if is_removed_animation(&lower) {
                rest = &rest[tag_end + 1..];
                continue;
            }
            out.push_str(&sanitize_tag(tag));
        } else {
            out.push_str(tag);
        }
        rest = &rest[tag_end + 1..];
    }
    out.push_str(rest);
    out
}

fn find_tag_end(tag: &str) -> Option<usize> {
    let bytes = tag.as_bytes();
    let mut quote: Option<u8> = None;
    for (index, byte) in bytes.iter().enumerate().skip(1) {
        match (quote, *byte) {
            (Some(open), close) if close == open => quote = None,
            (None, b @ (b'"' | b'\'')) => quote = Some(b),
            (None, b'>') => return Some(index),
            _ => {}
        }
    }
    None
}

fn tag_name(tag: &str) -> Option<&str> {
    let tag = tag.strip_prefix('<')?;
    let tag = tag.strip_prefix('/').unwrap_or(tag);
    let end =
        tag.find(|character: char| character.is_whitespace() || matches!(character, '/' | '>'))?;
    (end > 0).then_some(&tag[..end])
}

fn is_active_container(name: &str) -> bool {
    matches!(
        name,
        "script" | "iframe" | "object" | "embed" | "link" | "meta" | "base"
    )
}

fn is_removed_animation(name: &str) -> bool {
    matches!(
        name,
        "animate" | "set" | "animatemotion" | "animatetransform" | "discard"
    )
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let haystack = haystack.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
}

fn style_content_is_safe(content: &str) -> bool {
    let lower = decode_css_escapes(content).to_ascii_lowercase();
    !lower.contains("@import")
        && !lower.contains("http://")
        && !lower.contains("https://")
        && !lower.contains("//")
        && !has_external_url(&lower)
}

/// Decodes the CSS escape forms that can hide `url(` / a scheme from the
/// substring checks above. The decoded text is only used for validation; the
/// original CSS is preserved in the output.
fn decode_css_escapes(content: &str) -> String {
    let mut output = String::with_capacity(content.len());
    let mut chars = content.char_indices().peekable();
    while let Some((_, character)) = chars.next() {
        if character != '\\' {
            output.push(character);
            continue;
        }
        let Some((_, next)) = chars.next() else {
            output.push('\\');
            break;
        };
        if next == '\n' || next == '\r' {
            if next == '\r'
                && let Some((_, '\n')) = chars.peek().copied()
            {
                chars.next();
            }
            continue;
        }
        if next.is_ascii_hexdigit() {
            let mut value = next.to_digit(16).unwrap_or(0);
            let mut digits = 1;
            while digits < 6 {
                let Some((_, candidate)) = chars.peek().copied() else {
                    break;
                };
                let Some(digit) = candidate.to_digit(16) else {
                    break;
                };
                chars.next();
                value = value * 16 + digit;
                digits += 1;
            }
            if let Some((_, whitespace)) = chars.peek().copied()
                && whitespace.is_ascii_whitespace()
            {
                chars.next();
            }
            if let Some(decoded) = char::from_u32(value) {
                output.push(decoded);
            }
        } else {
            output.push(next);
        }
    }
    output
}

fn has_external_url(lower: &str) -> bool {
    let mut search = lower;
    while let Some(index) = search.find("url(") {
        let after = search[index + 4..].trim_start();
        if !after.starts_with('#') {
            return true;
        }
        search = &after[1..];
    }
    false
}

fn sanitize_tag(tag: &str) -> String {
    let Some(name) = tag_name(tag) else {
        return String::new();
    };
    let closing = tag.trim_start().starts_with("</");
    if closing {
        return format!("</{name}>");
    }
    let self_closing = tag.trim_end().ends_with("/>");
    let bytes = tag.as_bytes();
    let mut index = 1 + name.len();
    let mut out = String::with_capacity(tag.len());
    out.push('<');
    out.push_str(name);
    while index < bytes.len() {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] == b'>' || bytes[index] == b'/' {
            break;
        }
        let name_start = index;
        while index < bytes.len()
            && !bytes[index].is_ascii_whitespace()
            && !matches!(bytes[index], b'=' | b'>' | b'/')
        {
            index += 1;
        }
        let attribute = &tag[name_start..index];
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let mut value: Option<&str> = None;
        if index < bytes.len() && bytes[index] == b'=' {
            index += 1;
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            if index < bytes.len() && matches!(bytes[index], b'"' | b'\'') {
                let quote = bytes[index];
                index += 1;
                let value_start = index;
                while index < bytes.len() && bytes[index] != quote {
                    index += 1;
                }
                value = Some(&tag[value_start..index]);
                if index < bytes.len() {
                    index += 1;
                }
            } else {
                let value_start = index;
                while index < bytes.len()
                    && !bytes[index].is_ascii_whitespace()
                    && !matches!(bytes[index], b'>' | b'/')
                {
                    index += 1;
                }
                value = Some(&tag[value_start..index]);
            }
        }
        if attribute_is_dangerous(attribute, value) {
            continue;
        }
        out.push(' ');
        out.push_str(attribute);
        if let Some(value) = value {
            out.push_str("=\"");
            out.push_str(
                &value
                    .replace('&', "&amp;")
                    .replace('"', "&quot;")
                    .replace('<', "&lt;"),
            );
            out.push('"');
        }
    }
    out.push_str(if self_closing { "/>" } else { ">" });
    out
}

fn attribute_is_dangerous(name: &str, value: Option<&str>) -> bool {
    let name = name.to_ascii_lowercase();
    let value = value.unwrap_or_default().trim();
    if name.starts_with("on") || name == "srcdoc" {
        return true;
    }
    if matches!(name.as_str(), "href" | "xlink:href" | "src") {
        let lower = value.to_ascii_lowercase();
        if lower.starts_with('#') {
            return false;
        }
        if lower.starts_with("data:") {
            return !is_safe_data_image(value);
        }
        return true;
    }
    if name == "style" || value.contains('\\') {
        has_external_url(&decode_css_escapes(value).to_ascii_lowercase())
    } else {
        has_external_url(&value.to_ascii_lowercase())
    }
}

fn is_safe_data_image(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("data:") else {
        return false;
    };
    let mime = rest.split([';', ',']).next().unwrap_or_default();
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif"
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_executable_schemes() {
        assert!(safe_link_url("javascript:alert(1)").is_none());
        assert!(safe_link_url(" \n javascript:alert(1)").is_none());
        assert!(safe_link_url("java\nscript:alert(1)").is_none());
        assert!(safe_link_url("java script:alert(1)").is_none());
        assert!(safe_link_url("data:text/html,x").is_none());
        assert!(safe_link_url("vbscript:x").is_none());
        assert!(safe_link_url("file:///etc/passwd").is_none());
    }

    #[test]
    fn allows_expected_link_schemes_and_relative_urls() {
        assert_eq!(
            safe_link_url("https://example.com/a?b=1#c").as_deref(),
            Some("https://example.com/a?b=1#c")
        );
        assert_eq!(
            safe_link_url("mailto:a@b.c").as_deref(),
            Some("mailto:a@b.c")
        );
        assert_eq!(safe_link_url("#footnote").as_deref(), Some("#footnote"));
        assert_eq!(safe_link_url("/api/a").as_deref(), Some("/api/a"));
        assert_eq!(safe_link_url("../a.md").as_deref(), Some("../a.md"));
    }

    #[test]
    fn image_data_urls_are_limited_to_images() {
        assert!(safe_image_url("data:image/png;base64,AAAA").is_some());
        assert!(safe_image_url("data:text/html,<script>").is_none());
        assert!(safe_image_url("javascript:alert(1)").is_none());
    }

    #[test]
    fn language_names_are_restricted() {
        assert_eq!(safe_language("Rust").as_deref(), Some("rust"));
        assert_eq!(safe_language("c++").as_deref(), Some("c++"));
        assert!(safe_language("a b").is_some_and(|value| value == "a"));
        assert!(safe_language("x\"><script>").is_none());
    }

    #[test]
    fn svg_sanitizer_removes_scripts_handlers_and_foreign_urls() {
        let svg = r#"<svg onload="x"><script>alert(1)</script><a href="javascript:x"><rect style="fill:url(https://x)" /></a></svg>"#;
        let clean = sanitize_svg(svg);
        assert!(!clean.contains("script"));
        assert!(!clean.contains("onload"));
        assert!(!clean.contains("javascript:"));
        assert!(!clean.contains("https://x"));
    }

    #[test]
    fn svg_sanitizer_keeps_safe_style_and_shape_attributes() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><style>.node{fill:#abc}</style><rect x="1" y="2" width="3" height="4" rx="1"/><text x="2">hi</text><use xlink:href="#node"/></svg>"##;
        let clean = sanitize_svg(svg);
        assert!(clean.contains("<style>.node{fill:#abc}</style>"));
        assert!(clean.contains(r#"<rect x="1" y="2" width="3" height="4" rx="1"/>"#));
        assert!(clean.contains("<text x=\"2\">hi</text>"));
        assert!(clean.contains("xlink:href=\"#node\""));
        assert!(clean.contains("viewBox=\"0 0 10 10\""));
    }

    #[test]
    fn svg_sanitizer_drops_external_styles() {
        let svg = r#"<svg><style>@import url(https://evil/x.css);</style><g/></svg>"#;
        let clean = sanitize_svg(svg);
        assert!(!clean.contains("evil"));
        assert!(clean.contains("<g/>"));
    }

    #[test]
    fn svg_sanitizer_rejects_executable_data_images() {
        let svg = r#"<svg><image href="data:image/svg+xml;base64,AAAA"/><image href="data:image/png;base64,AAAA"/></svg>"#;
        let clean = sanitize_svg(svg);
        assert!(!clean.contains("data:image/svg+xml"));
        assert!(clean.contains("data:image/png"));
    }

    #[test]
    fn svg_sanitizer_decodes_css_escapes_before_url_checks() {
        let svg = r#"<svg><style>.node{fill:u\72l(\68 ttps\3a\2f\2f evil.example\2f x)}</style><g/></svg>"#;
        let clean = sanitize_svg(svg);
        assert!(!clean.contains("evil.example"));
        assert!(!clean.contains("<style>"));
    }

    #[test]
    fn svg_sanitizer_decodes_css_escapes_in_style_attributes() {
        let svg = r#"<svg><rect style="fill:u\72l(\68 ttps\3a\2f\2f evil.example\2f x)"/></svg>"#;
        let clean = sanitize_svg(svg);
        assert!(!clean.contains("evil.example"));
    }

    #[test]
    fn svg_sanitizer_rejects_escaped_imports_and_foreign_nested_active_content() {
        let svg = r#"<svg><style>@im\70ort url(https://evil.example/x.css);</style><foreignObject><iframe src="javascript:x"></iframe><script>alert(1)</script><rect onload="x" style="fill:url(#safe)"/></foreignObject><use xlink:href="javascript:x"/></svg>"#;
        let clean = sanitize_svg(svg);
        assert!(!clean.contains("evil.example"));
        assert!(!clean.contains("<iframe"));
        assert!(!clean.contains("<script"));
        assert!(!clean.contains("onload"));
        assert!(!clean.contains("javascript:"));
        assert!(clean.contains("fill:url(#safe)"));
    }
}
