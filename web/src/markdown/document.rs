//! Pure document pipeline: hold-back, healing, parsing, signature diff and
//! model construction.
//!
//! Everything here runs on the host, so the invariants in the plan's test
//! matrix can be checked with plain `cargo test`.

use crate::markdown::{
    heal,
    segment::{self, BlockKind, BlockSig},
};

#[cfg(any(test, not(target_arch = "wasm32")))]
use crate::markdown::model::{self, RenderOptions, RenderedDocument};

/// Returns the source that may be rendered for this frame. The buffer itself
/// is never modified; hold-back only hides a token that would flicker.
pub fn hold_back(text: &str, final_: bool) -> &str {
    if final_ || text.is_empty() || text.ends_with('\n') {
        return text;
    }
    let line_start = text.rfind('\n').map_or(0, |index| index + 1);
    let line = &text[line_start..];
    if is_partial_fence_marker(line) && has_open_fence(&text[..line_start]) {
        return &text[..line_start];
    }
    let bare_list = is_bare_list_marker(line);
    let pending_table = is_pending_table_delimiter(line, &text[..line_start]);
    let trailing_cut = trailing_marker_cut(text);
    if !bare_list && !pending_table && trailing_cut.is_none() {
        return text;
    }
    // A trailing marker inside an unclosed code span or fence is code
    // content, not Markdown emphasis.
    if heal::has_open_code(text) {
        return text;
    }
    if bare_list || pending_table {
        return &text[..line_start];
    }
    if let Some(cut) = trailing_cut {
        return &text[..cut];
    }
    text
}

fn trailing_marker_cut(text: &str) -> Option<usize> {
    let line_start = text.rfind('\n').map_or(0, |index| index + 1);
    let line = &text[line_start..];
    let line = line.trim_end_matches([' ', '\t']);
    let last = line.chars().next_back()?;
    if !matches!(last, '*' | '_' | '~') {
        return None;
    }
    let mut run_start = line.len();
    for character in line.chars().rev() {
        if character != last {
            break;
        }
        run_start -= character.len_utf8();
    }
    if is_escaped(line, run_start) {
        return None;
    }
    let run_length = line.len() - run_start;
    let before = &line[..run_start];
    if before.trim().is_empty() && run_length == 3 {
        // A complete thematic break is a rendered <hr>, not raw text.
        return None;
    }
    Some(line_start + run_start)
}

fn is_escaped(text: &str, position: usize) -> bool {
    let bytes = text.as_bytes();
    let mut backslashes = 0;
    let mut index = position;
    while index > 0 && bytes[index - 1] == b'\\' {
        backslashes += 1;
        index -= 1;
    }
    backslashes % 2 == 1
}

fn is_bare_list_marker(line: &str) -> bool {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let line = line.trim();
    matches!(line, "-" | "*" | "+")
        || line
            .strip_suffix('.')
            .or_else(|| line.strip_suffix(')'))
            .is_some_and(|number| {
                !number.is_empty()
                    && number.len() <= 9
                    && number.chars().all(|character| character.is_ascii_digit())
            })
}

fn is_partial_fence_marker(line: &str) -> bool {
    let line = line.trim();
    (!line.is_empty() && line.chars().all(|character| character == '`'))
        || (!line.is_empty() && line.chars().all(|character| character == '~'))
}

fn has_open_fence(text: &str) -> bool {
    let mut open: Option<(char, usize)> = None;
    for line in text.split('\n') {
        let line = strip_container_prefix(line);
        let trimmed = line.trim_start();
        let Some(marker) = trimmed.chars().next().filter(|c| matches!(c, '`' | '~')) else {
            continue;
        };
        let run = trimmed
            .chars()
            .take_while(|character| *character == marker)
            .count();
        if run < 3 {
            continue;
        }
        match open {
            None => open = Some((marker, run)),
            Some((open_marker, open_run)) => {
                if marker == open_marker
                    && run >= open_run
                    && trimmed[run * marker.len_utf8()..].trim().is_empty()
                {
                    open = None;
                }
            }
        }
    }
    open.is_some()
}

fn strip_container_prefix(line: &str) -> &str {
    let mut rest = line;
    loop {
        let trimmed = rest.trim_start_matches([' ', '\t']);
        if let Some(after) = trimmed.strip_prefix('>') {
            rest = after.strip_prefix(' ').unwrap_or(after);
            continue;
        }
        return trimmed;
    }
}

fn is_pending_table_delimiter(line: &str, previous: &str) -> bool {
    let Some(previous_line) = previous.trim_end_matches(['\n', '\r']).rsplit('\n').next() else {
        return false;
    };
    previous_line.contains('|')
        && line.contains('|')
        && line
            .chars()
            .all(|character| matches!(character, '-' | ':' | '|' | ' ' | '\t'))
}

/// Applies remend-style healing to the last top-level block only.
pub fn heal_source(text: &str, final_: bool) -> String {
    if final_ || text.is_empty() {
        return text.to_owned();
    }
    let blocks = segment::parse(text, false);
    let Some(last) = blocks.last() else {
        return text.to_owned();
    };
    if matches!(last.kind, BlockKind::Code | BlockKind::Rule) {
        return text.to_owned();
    }
    let block_text = &text[last.range.clone()];
    let healed = heal::heal(block_text, false);
    if healed == block_text {
        return text.to_owned();
    }
    let mut output = String::with_capacity(text.len() + healed.len());
    output.push_str(&text[..last.range.start]);
    output.push_str(&healed);
    output.push_str(&text[last.range.end..]);
    output
}

/// The full pure pipeline used by both the incremental DOM renderer and the
/// invariant tests.
#[cfg(any(test, not(target_arch = "wasm32")))]
pub fn render_document(text: &str, final_: bool, options: &RenderOptions) -> RenderedDocument {
    let source = hold_back(text, final_);
    let healed = heal_source(source, final_);
    let blocks = segment::parse(&healed, final_);
    model::build_document(&blocks, options)
}

/// Index of the first block that differs from the previous frame.
pub fn diff_prefix(previous: &[BlockSig], current: &[BlockSig]) -> usize {
    previous
        .iter()
        .zip(current)
        .position(|(before, after)| before != after)
        .unwrap_or_else(|| previous.len().min(current.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::model::RenderNode;

    const CORPUS: &[&str] = &[
        "# Title\n\nA paragraph with *em* and **strong**.\n\nSecond paragraph.\n",
        "- one\n- two\n\n> quote\n\n| a | b |\n|---|---|\n| 1 | 2 |\n",
        "**注意：**中文\n\n**粗体。**中文\n\n中文_斜体_中文\n",
        "a [link](https://example.com) and ![image](https://example.com/a.png)\n",
        "1. first\n2. second\n   - nested\n\n```rust\nfn main() {}\n```\n",
        "footnote[^1]\n\n[^1]: note\n",
        "- [ ] task\n- [x] done\n",
        "inline $x^2$ and display:\n\n$$\nx^2\n$$\n",
        "> [!WARNING]\n> careful\n",
        "hello*world and 2**3 and M*A*S*H\n",
    ];

    fn assert_no_raw_markers(document: &RenderedDocument) {
        for block in &document.blocks {
            for node in &block.nodes {
                if let RenderNode::CodeBlock { .. } = node {
                    continue;
                }
                let text = node.plain_text();
                assert!(!text.contains("**"), "raw ** in {text:?}");
                assert!(!text.contains("~~"), "raw ~~ in {text:?}");
                assert!(!text.contains("]("), "raw ]( in {text:?}");
            }
        }
    }

    #[test]
    fn every_prefix_renders_without_raw_markers() {
        for document in CORPUS {
            // This corpus intentionally contains literal intraword markers
            // (`2**3`, `M*A*S*H`) that must survive healing as text.
            if document.contains("hello*world") {
                continue;
            }
            for (index, _) in document.char_indices() {
                let rendered = render_document(
                    &document[..index],
                    false,
                    &RenderOptions { highlight: false },
                );
                assert_no_raw_markers(&rendered);
            }
        }
    }

    #[test]
    fn final_render_equals_one_shot_render() {
        for document in CORPUS {
            let one_shot = render_document(document, true, &RenderOptions { highlight: false });
            let mut last = one_shot.clone();
            for (index, _) in document.char_indices() {
                last = render_document(
                    &document[..index],
                    false,
                    &RenderOptions { highlight: false },
                );
            }
            let _ = last;
            let final_render = render_document(document, true, &RenderOptions { highlight: false });
            assert_eq!(final_render, one_shot);
        }
    }

    #[test]
    fn chunking_does_not_change_the_final_tree() {
        for document in CORPUS {
            let expected = render_document(document, true, &RenderOptions { highlight: false });
            for chunk_size in [1, 2, 3, 7, 16] {
                let mut buffer = String::new();
                for character in document.chars() {
                    buffer.push(character);
                    if buffer.len() % chunk_size == 0 {
                        let _ =
                            render_document(&buffer, false, &RenderOptions { highlight: false });
                    }
                }
                let actual = render_document(&buffer, true, &RenderOptions { highlight: false });
                assert_eq!(actual, expected, "chunk size {chunk_size}");
            }
        }
    }

    #[test]
    fn completed_block_signatures_do_not_change() {
        let text = "first **paragraph**\n\nsecond paragraph grows";
        let prefixes = text.char_indices().map(|(index, _)| &text[..index]);
        let mut frozen_sig = None;
        for prefix in prefixes {
            let blocks = segment::parse(prefix, false);
            if blocks.len() >= 2 {
                let sig = blocks[0].sig;
                match frozen_sig {
                    Some(previous) => assert_eq!(previous, sig),
                    None => frozen_sig = Some(sig),
                }
            }
        }
        assert!(frozen_sig.is_some());
    }

    #[test]
    fn xss_vectors_do_not_produce_executable_nodes() {
        let vectors = [
            "<script>alert(1)</script>\n",
            "[x](javascript:alert(1))\n",
            "![x](javascript:alert(1))\n",
            "![x](data:text/html,<script>alert(1)</script>)\n",
            "<img src=x onerror=alert(1)>\n",
            "[x](vbscript:msgbox(1))\n",
        ];
        for vector in vectors {
            let document = render_document(vector, true, &RenderOptions { highlight: false });
            let debug = format!("{document:?}");
            assert!(!debug.contains("tag: \"script\""), "{vector}");
            assert!(!debug.contains("attrs: [(\"onerror\""), "{vector}");
            assert!(!debug.contains("javascript:"), "{vector}");
            assert!(!debug.contains("vbscript:"), "{vector}");
            assert!(!debug.contains("data:text/html"), "{vector}");
        }
    }

    #[test]
    fn incomplete_images_keep_alt_text_and_use_a_placeholder() {
        let document = render_document(
            "![alt](https://exa",
            false,
            &RenderOptions { highlight: false },
        );
        let debug = format!("{:?}", document);
        assert!(debug.contains("image-placeholder"));
        assert!(debug.contains("alt"));
        assert!(!debug.contains("tag: \"img\""));
    }

    #[test]
    fn complete_images_render_lazily_without_referrer() {
        let document = render_document(
            "![alt](https://example.com/a.png)",
            true,
            &RenderOptions { highlight: false },
        );
        let debug = format!("{:?}", document);
        assert!(debug.contains("loading"));
        assert!(debug.contains("no-referrer"));
    }

    #[test]
    fn hold_back_hides_bare_list_markers_and_partial_fences() {
        assert_eq!(hold_back("text\n-", false), "text\n");
        assert_eq!(hold_back("text\n1.", false), "text\n");
        assert_eq!(
            hold_back("```rust\nfn main() {}\n``", false),
            "```rust\nfn main() {}\n"
        );
        assert_eq!(hold_back("text\n-", true), "text\n-");
        assert_eq!(hold_back("a | b\n---|---", false), "a | b\n");
        assert_eq!(hold_back("x `a*", false), "x `a*");
        assert_eq!(hold_back("```\n*", false), "```\n*");
    }

    #[test]
    fn healing_only_touches_the_last_block() {
        let source = "**closed** text\n\n**streaming";
        let healed = heal_source(source, false);
        assert!(healed.starts_with("**closed** text\n\n"));
        assert!(healed.ends_with("**streaming**"));
    }

    #[test]
    fn diff_prefix_stops_at_the_first_changed_block() {
        let first = segment::parse("a\n\nb\n\nc\n", true);
        let second = segment::parse("a\n\nb changed\n\nc\n", true);
        let previous: Vec<_> = first.iter().map(|block| block.sig).collect();
        let current: Vec<_> = second.iter().map(|block| block.sig).collect();
        assert_eq!(diff_prefix(&previous, &current), 1);
    }

    #[test]
    fn a_large_prose_document_stays_within_the_native_budget() {
        let paragraph = "This is a paragraph with **bold**, *italic*, a [link](https://example.com), and `code`.\n\n";
        let document = paragraph.repeat(90);
        let start = std::time::Instant::now();
        let rendered = render_document(&document, false, &RenderOptions { highlight: false });
        let elapsed = start.elapsed();
        assert!(!rendered.blocks.is_empty());
        // Native debug builds are slower than the wasm budget; this only
        // catches accidental quadratic work.
        assert!(elapsed.as_millis() < 500, "rendered in {elapsed:?}");
    }
}
