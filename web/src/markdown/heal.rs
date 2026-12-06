//! Streaming Markdown healing.
//!
//! The simple handlers (links, inline code, KaTeX, setext headings, single
//! tildes and comparison operators) come from the `remend` crate, a Rust port
//! of vercel/streamdown's `remend`. Emphasis needs stricter handling than the
//! current Rust port provides, so this module contains a port of the upstream
//! emphasis delimiter matcher and healing gates.
//!
//! Sources:
//! - vercel/streamdown `packages/remend/src/{scan,emphasis-delimiters,emphasis-handlers}.ts`
//!   (Apache-2.0, commit in temp/markdown-rendering/README.md)
//! - raphlinus/pulldown-cmark `src/cjk.rs` (MIT, CJK-friendly flanking)

use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
};

use remend::{LinkMode, RemendOptions};

use crate::markdown::sanitize;

const MAX_OPEN_RUNS: usize = 4;
const MAX_DELIMITER_RUN: usize = 16;
const MAX_HEAL_WORK: usize = 250_000;

/// Whether the text currently ends inside an open code span or fence.
pub fn has_open_code(text: &str) -> bool {
    let scan = Scan::new(text);
    scan.open_fence.is_some() || scan.open_span.is_some()
}

/// Heals the last inline block of a streamed Markdown block.
///
/// `final_` disables healing: at the end of a message every unclosed marker is
/// a literal character and must render exactly as authored.
pub fn heal(text: &str, final_: bool) -> String {
    if final_ || text.is_empty() {
        return text.to_owned();
    }
    if has_placeholder(text) {
        // Placeholders only occur in already-healed output. Healing them again
        // can wrap them in another placeholder or add a second math closer, so
        // they are a fixed point of this function.
        return text.to_owned();
    }
    let open_code = has_open_code(text);
    // Most text reaches a fixed point in one pass. Code spans and `$$` math
    // interact badly inside remend, so verify those cases by iterating until
    // the output stops changing.
    if !open_code && !text.contains("$$") {
        return heal_once(text, false);
    }
    let mut current = text.to_owned();
    let mut current_open_code = open_code;
    for _ in 0..4 {
        if has_placeholder(&current) {
            return current;
        }
        let next = heal_once(&current, current_open_code);
        if next == current {
            return current;
        }
        current = next;
        current_open_code = has_open_code(&current);
    }
    // Do not return a half-stable value: re-running heal on the original input
    // follows this same branch and returns the original again.
    text.to_owned()
}

fn has_placeholder(text: &str) -> bool {
    text.contains(sanitize::INCOMPLETE_LINK) || text.contains(sanitize::INCOMPLETE_IMAGE)
}

fn heal_once(text: &str, open_code: bool) -> String {
    if has_placeholder(text) {
        return text.to_owned();
    }
    let options = RemendOptions {
        bold: false,
        bold_italic: false,
        italic: false,
        strikethrough: false,
        inline_katex: false,
        // Remend's non-code handlers do not consistently mask an open code
        // span. While code is open, only let the pipeline close it; the other
        // handlers resume on the next pass.
        comparison_operators: !open_code,
        html_tags: !open_code,
        setext_headings: !open_code,
        single_tilde: !open_code,
        katex: !open_code,
        images: true,
        links: true,
        link_mode: LinkMode::Protocol,
        ..RemendOptions::default()
    };
    let completed = if open_code {
        text.to_owned()
    } else {
        complete_incomplete_images(text)
    };
    let once = remend::remend_with_options(&completed, &options);
    heal_emphasis(&once)
}

/// The Rust `remend` port removes an incomplete image. We prefer to keep the
/// alt text and show a placeholder, so complete the trailing image markup
/// before handing the block to the renderer.
fn complete_incomplete_images(text: &str) -> String {
    if !text.contains("![") {
        return text.to_owned();
    }
    let scan = Scan::new(text);
    let from = find_inline_block_start(&scan);
    let bytes = text.as_bytes();
    let mut index = bytes.len();
    while index > from {
        index -= 1;
        if bytes[index] != b'!' || bytes.get(index + 1) != Some(&b'[') || is_escaped(text, index) {
            continue;
        }
        if !scan.is_prose_at(index) {
            continue;
        }
        if scan
            .open_span
            .as_ref()
            .is_some_and(|span| index >= span.start)
        {
            continue;
        }
        let alt_start = index + 2;
        let Some(alt_end_offset) = text[alt_start..].find(']') else {
            let mut output = text.to_owned();
            output.push_str("](");
            output.push_str(sanitize::INCOMPLETE_IMAGE);
            output.push(')');
            return output;
        };
        let alt_end = alt_start + alt_end_offset;
        let after = alt_end + 1;
        if bytes.get(after) == Some(&b'(') {
            if text[after + 1..].contains(')') {
                return text.to_owned();
            }
            return format!("{}({})", &text[..after], sanitize::INCOMPLETE_IMAGE);
        }
        return format!("{text}({})", sanitize::INCOMPLETE_IMAGE);
    }
    text.to_owned()
}

// ---------------------------------------------------------------------------
// Character classes and CJK-friendly flanking
// ---------------------------------------------------------------------------

fn is_cjk_character(character: char) -> bool {
    let cp = character as u32;
    if cp < 0x1100 {
        return false;
    }
    matches!(
        cp,
        0x1100..=0x11ff
            | 0x20a9
            | 0x2329..=0x232a
            | 0x2630..=0x2637
            | 0x268a..=0x268f
            | 0x2e80..=0x2e99
            | 0x2e9b..=0x2ef3
            | 0x2f00..=0x2fd5
            | 0x2ff0..=0x303e
            | 0x3041..=0x3096
            | 0x3099..=0x30ff
            | 0x3105..=0x312f
            | 0x3131..=0x318e
            | 0x3190..=0x31e5
            | 0x31ef..=0x321e
            | 0x3220..=0x3247
            | 0x3250..=0xa48c
            | 0xa490..=0xa4c6
            | 0xa960..=0xa97c
            | 0xac00..=0xd7a3
            | 0xd7b0..=0xd7c6
            | 0xd7cb..=0xd7fb
            | 0xf900..=0xfaff
            | 0xfe10..=0xfe19
            | 0xfe30..=0xfe52
            | 0xfe54..=0xfe66
            | 0xfe68..=0xfe6b
            | 0xff01..=0xffbe
            | 0xffc2..=0xffc7
            | 0xffca..=0xffcf
            | 0xffd2..=0xffd7
            | 0xffda..=0xffdc
            | 0xffe0..=0xffe6
            | 0xffe8..=0xffee
            | 0x16fe0..=0x16fe4
            | 0x16ff0..=0x16ff6
            | 0x17000..=0x18cd5
            | 0x18cff..=0x18d1e
            | 0x18d80..=0x18df2
            | 0x1aff0..=0x1aff3
            | 0x1aff5..=0x1affb
            | 0x1affd..=0x1affe
            | 0x1b000..=0x1b122
            | 0x1b132
            | 0x1b150..=0x1b152
            | 0x1b155
            | 0x1b164..=0x1b167
            | 0x1b170..=0x1b2fb
            | 0x1d300..=0x1d356
            | 0x1d360..=0x1d376
            | 0x1f200
            | 0x1f202
            | 0x1f210..=0x1f219
            | 0x1f21b..=0x1f22e
            | 0x1f230..=0x1f231
            | 0x1f237
            | 0x1f23b
            | 0x1f240..=0x1f248
            | 0x1f260..=0x1f265
            | 0x20000..=0x3fffd
    )
}

/// Approximates Unicode punctuation/symbol categories without pulling in a
/// Unicode tables crate. The important cases are ASCII, CJK punctuation,
/// fullwidth forms and common quotation marks/dashes.
fn is_punctuation(character: char) -> bool {
    if character.is_ascii_punctuation() {
        return true;
    }
    let cp = character as u32;
    matches!(
        cp,
        0x00a1..=0x00bf
            | 0x00d7
            | 0x00f7
            | 0x2010..=0x2027
            | 0x2030..=0x205e
            | 0x2190..=0x2bff
            | 0x2e00..=0x2e7f
            | 0x3000..=0x303f
            | 0xfe10..=0xfe19
            | 0xfe30..=0xfe6b
            | 0xff01..=0xff20
            | 0xff3b..=0xff40
            | 0xff5b..=0xff65
            | 0x1f000..=0x1faff
    )
}

fn is_whitespace_or_edge(character: Option<char>) -> bool {
    character.is_none_or(char::is_whitespace)
}

fn char_before(text: &str, index: usize) -> Option<char> {
    text.get(..index)?.chars().next_back()
}

fn char_at(text: &str, index: usize) -> Option<char> {
    text.get(index..)?.chars().next()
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

fn is_letter_or_digit(character: char) -> bool {
    character.is_ascii_alphanumeric()
}

// ---------------------------------------------------------------------------
// Region scan
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    Prose = 0,
    FenceMarker = 1,
    FenceInfo = 2,
    FenceBody = 3,
    CodeSpan = 4,
    CodeSpanOpen = 5,
}

#[derive(Clone, Debug)]
struct OpenFence {
    character: u8,
    length: usize,
    list_indent: usize,
    quote_depth: usize,
}

#[derive(Clone, Debug)]
struct OpenSpan {
    #[allow(dead_code)]
    run_length: usize,
    #[allow(dead_code)]
    start: usize,
}

#[derive(Clone)]
struct Scan {
    text: String,
    regions: Vec<u8>,
    open_fence: Option<OpenFence>,
    open_span: Option<OpenSpan>,
    math_mask: OnceCell<Vec<bool>>,
    link_url_mask: OnceCell<Vec<bool>>,
    html_tag_mask: OnceCell<Vec<bool>>,
    autolink_mask: OnceCell<Vec<bool>>,
}

impl Scan {
    fn new(text: &str) -> Self {
        let mut scan = Self {
            text: text.to_owned(),
            regions: vec![Region::Prose as u8; text.len()],
            open_fence: None,
            open_span: None,
            math_mask: OnceCell::new(),
            link_url_mask: OnceCell::new(),
            html_tag_mask: OnceCell::new(),
            autolink_mask: OnceCell::new(),
        };
        scan.open_fence = paint_fences(text, &mut scan.regions);
        scan.open_span = paint_spans(text, &mut scan.regions);
        scan
    }

    fn region(&self, index: usize) -> Region {
        match self
            .regions
            .get(index)
            .copied()
            .unwrap_or(Region::Prose as u8)
        {
            1 => Region::FenceMarker,
            2 => Region::FenceInfo,
            3 => Region::FenceBody,
            4 => Region::CodeSpan,
            5 => Region::CodeSpanOpen,
            _ => Region::Prose,
        }
    }

    fn is_fence_at(&self, index: usize) -> bool {
        if index >= self.regions.len() {
            return self.open_fence.is_some();
        }
        matches!(
            self.region(index),
            Region::FenceMarker | Region::FenceInfo | Region::FenceBody
        )
    }

    fn is_prose_at(&self, index: usize) -> bool {
        matches!(self.region(index), Region::Prose | Region::CodeSpanOpen)
            && !self.in_math_at(index)
            && !self.in_link_url_at(index)
            && !self.in_html_tag_at(index)
            && !self.in_autolink_at(index)
    }

    fn build_math_mask(&self) -> &[bool] {
        self.math_mask.get_or_init(|| {
            if !(self.text.contains('$') || self.text.contains("\\(") || self.text.contains("\\["))
            {
                return Vec::new();
            }
            let mut mask = vec![false; self.text.len()];
            #[derive(Clone, Copy, PartialEq)]
            enum MathContext {
                None,
                InlineDollar,
                BlockDollar,
                InlineLatex,
                BlockLatex,
            }
            let mut context = MathContext::None;
            let bytes = self.text.as_bytes();
            let mut index = 0;
            while index < bytes.len() {
                mask[index] = context != MathContext::None;
                if !matches!(self.region(index), Region::Prose | Region::CodeSpanOpen) {
                    index += 1;
                    continue;
                }
                let next = bytes.get(index + 1).copied();
                if bytes[index] == b'\\' {
                    match next {
                        Some(b'(') if context == MathContext::None => {
                            context = MathContext::InlineLatex;
                            mask[index] = false;
                            if index + 1 < mask.len() {
                                mask[index + 1] = true;
                            }
                            index += 2;
                            continue;
                        }
                        Some(b')') if context == MathContext::InlineLatex => {
                            context = MathContext::None;
                            mask[index] = true;
                            if index + 1 < mask.len() {
                                mask[index + 1] = false;
                            }
                            index += 2;
                            continue;
                        }
                        Some(b'[') if context == MathContext::None => {
                            context = MathContext::BlockLatex;
                            mask[index] = false;
                            if index + 1 < mask.len() {
                                mask[index + 1] = true;
                            }
                            index += 2;
                            continue;
                        }
                        Some(b']') if context == MathContext::BlockLatex => {
                            context = MathContext::None;
                            mask[index] = true;
                            if index + 1 < mask.len() {
                                mask[index + 1] = false;
                            }
                            index += 2;
                            continue;
                        }
                        Some(b'$') => {
                            index += 2;
                            continue;
                        }
                        _ => {}
                    }
                }
                if bytes[index] == b'$'
                    && !matches!(context, MathContext::InlineLatex | MathContext::BlockLatex)
                {
                    let block = next == Some(b'$');
                    context = if block {
                        if context == MathContext::BlockDollar {
                            MathContext::None
                        } else {
                            MathContext::BlockDollar
                        }
                    } else if context == MathContext::BlockDollar {
                        MathContext::BlockDollar
                    } else if context == MathContext::InlineDollar {
                        MathContext::None
                    } else {
                        MathContext::InlineDollar
                    };
                    mask[index] = context != MathContext::None;
                    if block && index + 1 < mask.len() {
                        mask[index + 1] = context != MathContext::None;
                    }
                    index += if block { 2 } else { 1 };
                    continue;
                }
                index += 1;
            }
            mask
        })
    }

    fn in_math_at(&self, index: usize) -> bool {
        if index >= self.text.len() {
            return false;
        }
        self.build_math_mask().get(index).copied().unwrap_or(false)
    }

    fn build_link_url_mask(&self) -> &[bool] {
        self.link_url_mask.get_or_init(|| {
            if !self.text.contains("](") {
                return Vec::new();
            }
            let mut mask = vec![false; self.text.len()];
            let bytes = self.text.as_bytes();
            let mut line_start = 0;
            while line_start < bytes.len() {
                let line_end = self.text[line_start..]
                    .find('\n')
                    .map_or(bytes.len(), |offset| line_start + offset);
                let mut closer_follows = vec![false; line_end - line_start];
                let mut seen_closer = false;
                for index in (line_start..line_end).rev() {
                    if bytes[index] == b')' && self.regions[index] == Region::Prose as u8 {
                        seen_closer = true;
                    }
                    closer_follows[index - line_start] = seen_closer;
                }
                let mut in_url = false;
                for index in line_start..line_end {
                    if in_url && closer_follows[index - line_start] {
                        mask[index] = true;
                    }
                    if self.regions[index] != Region::Prose as u8 {
                        continue;
                    }
                    if bytes[index] == b')' {
                        in_url = false;
                    } else if bytes[index] == b'(' {
                        in_url = index > 0 && bytes[index - 1] == b']';
                    }
                }
                line_start = line_end + 1;
            }
            mask
        })
    }

    fn in_link_url_at(&self, index: usize) -> bool {
        self.build_link_url_mask()
            .get(index)
            .copied()
            .unwrap_or(false)
    }

    fn build_html_tag_mask(&self) -> &[bool] {
        self.html_tag_mask.get_or_init(|| {
            if !self.text.contains('<') {
                return Vec::new();
            }
            let mut mask = vec![false; self.text.len()];
            let mut in_tag = false;
            for (index, byte) in self.text.bytes().enumerate() {
                if byte == b'\n' {
                    in_tag = false;
                    continue;
                }
                mask[index] = in_tag;
                if self.regions[index] != Region::Prose as u8 {
                    continue;
                }
                if byte == b'>' {
                    in_tag = false;
                } else if byte == b'<' {
                    let next = self.text.as_bytes().get(index + 1).copied();
                    in_tag = next.is_some_and(|next| next.is_ascii_alphabetic() || next == b'/');
                }
            }
            mask
        })
    }

    fn in_html_tag_at(&self, index: usize) -> bool {
        self.build_html_tag_mask()
            .get(index)
            .copied()
            .unwrap_or(false)
    }

    fn build_autolink_mask(&self) -> &[bool] {
        self.autolink_mask.get_or_init(|| {
            let lower = self.text.to_ascii_lowercase();
            if !lower.contains("http://") && !lower.contains("https://") && !lower.contains("www.")
            {
                return Vec::new();
            }
            let mut mask = vec![false; self.text.len()];
            let mut search_from = 0;
            while let Some(relative) = lower[search_from..].find("http://") {
                let start = search_from + relative;
                search_from = start + 1;
                if self.autolink_context(start) {
                    mark_autolink(&mut mask, &lower, start, 7, true);
                }
            }
            search_from = 0;
            while let Some(relative) = lower[search_from..].find("https://") {
                let start = search_from + relative;
                search_from = start + 1;
                if self.autolink_context(start) {
                    mark_autolink(&mut mask, &lower, start, 8, true);
                }
            }
            search_from = 0;
            while let Some(relative) = lower[search_from..].find("www.") {
                let start = search_from + relative;
                search_from = start + 1;
                if self.autolink_context(start) {
                    mark_autolink(&mut mask, &lower, start, 4, false);
                }
            }
            mask
        })
    }

    fn autolink_context(&self, start: usize) -> bool {
        matches!(self.region(start), Region::Prose | Region::CodeSpanOpen)
            && !self.in_html_tag_at(start)
            && !self.in_link_url_at(start)
    }

    fn in_autolink_at(&self, index: usize) -> bool {
        self.build_autolink_mask()
            .get(index)
            .copied()
            .unwrap_or(false)
    }
}

fn mark_autolink(
    mask: &mut [bool],
    lower: &str,
    start: usize,
    prefix_length: usize,
    protocol: bool,
) {
    let bytes = lower.as_bytes();
    if protocol {
        if let Some(previous) = start.checked_sub(1).and_then(|index| bytes.get(index)) {
            if previous.is_ascii_alphabetic() {
                return;
            }
        }
    } else if start > 0 {
        let previous = bytes[start - 1];
        if !(previous.is_ascii_whitespace()
            || matches!(previous, b'(' | b'*' | b'_' | b'[' | b']' | b'~'))
        {
            return;
        }
    }
    let mut end = start + prefix_length;
    while end < bytes.len() {
        let byte = bytes[end];
        if byte.is_ascii_whitespace() || byte == b'<' {
            break;
        }
        if byte == b']'
            && bytes
                .get(end + 1)
                .is_some_and(|next| *next == b'(' || *next == b'[')
        {
            break;
        }
        // CJK punctuation ends a bare link.
        let character = lower[end..].chars().next().unwrap_or('\0');
        if matches!(
            character,
            '。' | '．'
                | '，'
                | '、'
                | '？'
                | '！'
                | '：'
                | '；'
                | '（'
                | '）'
                | '【'
                | '】'
                | '「'
                | '」'
                | '『'
                | '』'
                | '〈'
                | '〉'
                | '《'
                | '》'
        ) {
            break;
        }
        end += character.len_utf8();
    }
    if end > start {
        for value in &mut mask[start..end] {
            *value = true;
        }
    }
}

fn skip_list_marker(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut index = start;
    if matches!(bytes.get(index), Some(b'-' | b'*' | b'+')) {
        index += 1;
    } else {
        while index < bytes.len() && bytes[index].is_ascii_digit() && index - start < 9 {
            index += 1;
        }
        if index == start || !matches!(bytes.get(index), Some(b'.' | b')')) {
            return None;
        }
        index += 1;
    }
    (bytes.get(index) == Some(&b' ')).then_some(index + 1)
}

#[derive(Clone, Copy)]
struct ContainerPrefix {
    content_start: usize,
    list_indent: usize,
    quote_depth: usize,
}

fn skip_container_prefix(text: &str, line_start: usize, line_end: usize) -> ContainerPrefix {
    let bytes = text.as_bytes();
    let mut quote_depth = 0;
    let mut after_quotes = line_start;
    let mut starts_item = false;
    let mut index = line_start;
    loop {
        while index < line_end && bytes.get(index) == Some(&b' ') {
            index += 1;
        }
        if bytes.get(index) == Some(&b'>') {
            quote_depth += 1;
            index += if bytes.get(index + 1) == Some(&b' ') {
                2
            } else {
                1
            };
            after_quotes = index;
            starts_item = false;
            continue;
        }
        let after_marker = if index < line_end {
            skip_list_marker(text, index)
        } else {
            None
        };
        let Some(after_marker) = after_marker else {
            return ContainerPrefix {
                content_start: index,
                list_indent: if starts_item {
                    index.saturating_sub(after_quotes)
                } else {
                    0
                },
                quote_depth,
            };
        };
        index = after_marker;
        starts_item = true;
    }
}

fn skip_quote_markers(
    text: &str,
    line_start: usize,
    line_end: usize,
    depth: usize,
) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut index = line_start;
    for _ in 0..depth {
        while index < line_end && bytes.get(index) == Some(&b' ') {
            index += 1;
        }
        if bytes.get(index) != Some(&b'>') {
            return None;
        }
        index += 1;
        if bytes.get(index) == Some(&b' ') {
            index += 1;
        }
    }
    Some(index)
}

fn paint_fences(text: &str, regions: &mut [u8]) -> Option<OpenFence> {
    let bytes = text.as_bytes();
    let mut open_fence: Option<OpenFence> = None;
    let mut line_start = 0;
    while line_start < bytes.len() {
        let line_end = text[line_start..]
            .find('\n')
            .map_or(bytes.len(), |offset| line_start + offset);
        let content_start = open_fence
            .as_ref()
            .and_then(|fence| {
                let after_quotes =
                    skip_quote_markers(text, line_start, line_end, fence.quote_depth)?;
                if fence.list_indent == 0 {
                    return Some(after_quotes);
                }
                let mut index = after_quotes;
                while index < line_end && bytes.get(index) == Some(&b' ') {
                    index += 1;
                }
                let blank = index == line_end
                    || (bytes.get(index) == Some(&b'\r') && index + 1 == line_end);
                (blank || index - after_quotes >= fence.list_indent).then_some(after_quotes)
            })
            .unwrap_or(usize::MAX);
        if open_fence.is_some() && content_start == usize::MAX {
            open_fence = None;
        }
        if let Some(fence) = &open_fence {
            if is_fence_closer(text, content_start, line_end, fence) {
                for region in &mut regions[line_start..line_end] {
                    *region = Region::FenceMarker as u8;
                }
                open_fence = None;
            } else {
                let end = (line_end + 1).min(bytes.len());
                for region in &mut regions[line_start..end] {
                    *region = Region::FenceBody as u8;
                }
            }
        } else if let Some(fence) = open_fence_at(text, regions, line_start, line_end) {
            open_fence = Some(fence);
        }
        line_start = line_end + 1;
    }
    open_fence
}

fn open_fence_at(
    text: &str,
    regions: &mut [u8],
    line_start: usize,
    line_end: usize,
) -> Option<OpenFence> {
    let bytes = text.as_bytes();
    let content_end = if line_end > line_start && bytes.get(line_end - 1) == Some(&b'\r') {
        line_end - 1
    } else {
        line_end
    };
    let prefix = skip_container_prefix(text, line_start, content_end);
    let content = &text[prefix.content_start..content_end];
    let first = content.as_bytes().first().copied()?;
    if !matches!(first, b'`' | b'~') {
        return None;
    }
    let run_length = content.bytes().take_while(|byte| *byte == first).count();
    if run_length < 3 {
        return None;
    }
    let character = first;
    if character == b'`' && content[run_length..].contains('`') {
        return None;
    }
    let marker_start = prefix.content_start;
    let marker_end = marker_start + run_length;
    for region in &mut regions[marker_start..marker_end] {
        *region = Region::FenceMarker as u8;
    }
    let info_end = (line_end + 1).min(regions.len());
    for region in &mut regions[marker_end..info_end] {
        *region = Region::FenceInfo as u8;
    }
    Some(OpenFence {
        character,
        length: run_length,
        list_indent: prefix.list_indent,
        quote_depth: prefix.quote_depth,
    })
}

fn is_fence_closer(text: &str, content_start: usize, line_end: usize, fence: &OpenFence) -> bool {
    let bytes = text.as_bytes();
    let mut index = content_start;
    while index < line_end && bytes.get(index) == Some(&b' ') {
        index += 1;
    }
    let mut run_length = 0;
    while index < line_end && bytes.get(index) == Some(&fence.character) {
        index += 1;
        run_length += 1;
    }
    if run_length < fence.length {
        return false;
    }
    while index < line_end {
        if !matches!(bytes.get(index), Some(b' ' | b'\t' | b'\r')) {
            return false;
        }
        index += 1;
    }
    true
}

fn measure_backtick_run(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut end = start + 1;
    while end < bytes.len() && bytes[end] == b'`' {
        end += 1;
    }
    end
}

fn is_paragraph_break_at(text: &str, newline: usize) -> bool {
    let bytes = text.as_bytes();
    let mut index = newline + 1;
    while index < bytes.len() && matches!(bytes[index], b' ' | b'\t' | b'\r') {
        index += 1;
    }
    index < bytes.len() && bytes[index] == b'\n'
}

fn paint_spans(text: &str, regions: &mut [u8]) -> Option<OpenSpan> {
    let bytes = text.as_bytes();
    let mut span_start: Option<usize> = None;
    let mut span_run_length = 0;
    let mut index = 0;
    while index < bytes.len() {
        let Some(start) = span_start else {
            // Find the next prose backtick that is not escaped.
            let mut next = index;
            loop {
                let Some(offset) = text[next..].find('`') else {
                    return None;
                };
                next += offset;
                if regions[next] == Region::Prose as u8 && !is_escaped(text, next) {
                    break;
                }
                next += 1;
            }
            let opener_end = measure_backtick_run(text, next);
            span_start = Some(next);
            span_run_length = opener_end - next;
            index = opener_end;
            continue;
        };
        if regions[index] != Region::Prose as u8 {
            for region in &mut regions[start..index] {
                if *region == Region::Prose as u8 {
                    *region = Region::CodeSpanOpen as u8;
                }
            }
            span_start = None;
            index += 1;
            continue;
        }
        if bytes[index] == b'\n' && is_paragraph_break_at(text, index) {
            span_start = None;
            index += 1;
            continue;
        }
        if bytes[index] != b'`' {
            index += 1;
            continue;
        }
        let run_end = measure_backtick_run(text, index);
        if run_end - index == span_run_length {
            for region in &mut regions[start..run_end] {
                *region = Region::CodeSpan as u8;
            }
            span_start = None;
        }
        index = run_end;
    }
    span_start.map(|start| {
        for region in &mut regions[start..] {
            if *region == Region::Prose as u8 {
                *region = Region::CodeSpanOpen as u8;
            }
        }
        OpenSpan {
            start,
            run_length: span_run_length,
        }
    })
}

// ---------------------------------------------------------------------------
// Inline block start
// ---------------------------------------------------------------------------

fn is_thematic_break(line: &str) -> bool {
    let trimmed = line.trim();
    let mut marker = None;
    let mut count = 0;
    for character in trimmed.chars() {
        if character.is_whitespace() {
            continue;
        }
        if !matches!(character, '*' | '-' | '_') {
            return false;
        }
        if let Some(existing) = marker {
            if existing != character {
                return false;
            }
        } else {
            marker = Some(character);
        }
        count += 1;
    }
    count >= 3
}

fn is_setext_underline(content: &str) -> bool {
    let mut characters = content
        .chars()
        .filter(|character| !character.is_whitespace());
    let Some(first) = characters.next() else {
        return false;
    };
    matches!(first, '=' | '-') && characters.all(|character| character == first)
}

fn is_empty_list_item(content: &str) -> bool {
    let content = content.trim();
    if matches!(content, "*" | "+" | "-") {
        return true;
    }
    let mut chars = content.chars().peekable();
    let mut digits = 0;
    while chars.peek().is_some_and(char::is_ascii_digit) && digits < 9 {
        chars.next();
        digits += 1;
    }
    digits > 0
        && chars
            .next()
            .is_some_and(|character| matches!(character, '.' | ')'))
        && chars.next().is_none()
}

fn is_heading(content: &str) -> bool {
    let mut count = 0;
    for character in content.chars() {
        if character == '#' && count < 6 {
            count += 1;
        } else {
            break;
        }
    }
    count > 0
        && content
            .chars()
            .nth(count)
            .is_none_or(|character| matches!(character, ' ' | '\t'))
}

fn find_inline_block_start(scan: &Scan) -> usize {
    let text = &scan.text;
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut quote_depth = 0;
    let mut ends_block = false;
    let mut paragraph = false;
    let mut line_start = 0;
    while line_start <= bytes.len() {
        let line_end = text[line_start..]
            .find('\n')
            .map_or(bytes.len(), |offset| line_start + offset);
        let next = line_end + 1;
        let prefix = skip_container_prefix(text, line_start, line_end);
        let content = text[prefix.content_start..line_end].trim();
        if line_end == bytes.len() && content.is_empty() {
            break;
        }
        let contained = prefix.list_indent > 0 || prefix.quote_depth > 0;
        let starts_empty_item = is_empty_list_item(content)
            && (!paragraph
                || (contained && prefix.quote_depth == 0 && prefix.content_start == line_start));
        if content.is_empty()
            || scan.is_fence_at(prefix.content_start)
            || is_thematic_break(text[line_start..line_end].trim())
            || is_thematic_break(content)
            || (is_setext_underline(content) && !ends_block)
            || (line_end < bytes.len() && starts_empty_item)
        {
            start = next;
            ends_block = false;
            paragraph = false;
        } else if ends_block
            || prefix.list_indent > 0
            || prefix.quote_depth > quote_depth
            || is_heading(content)
            || content.starts_with('|')
        {
            start = prefix.content_start;
            ends_block = is_heading(content) || content.starts_with('|');
            paragraph = if ends_block { false } else { contained };
        } else if !paragraph {
            paragraph = contained;
        }
        quote_depth = prefix.quote_depth;
        if line_end == bytes.len() {
            break;
        }
        line_start = next;
    }
    start.min(bytes.len())
}

// ---------------------------------------------------------------------------
// Delimiter runs
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct DelimiterRun {
    marker: char,
    index: usize,
    length: usize,
    count: usize,
    can_open: bool,
    can_close: bool,
    prev_char: Option<char>,
    next_char: Option<char>,
    scope: isize,
    pairs_opened: usize,
    pairs_closed: usize,
    closes_partially: bool,
}

fn apply_flanking(run: &mut DelimiterRun, cjk_friendly: bool) {
    let prev = run.prev_char;
    let next = run.next_char;
    let beside_marker = |character: Option<char>| {
        run.marker != '~' && character.is_some_and(|value| matches!(value, '*' | '_' | '~'))
    };
    let left_flanking = beside_marker(next)
        || !(is_whitespace_or_edge(next)
            || (next.is_some_and(is_punctuation)
                && !is_whitespace_or_edge(prev)
                && !prev.is_some_and(is_punctuation)));
    let right_flanking = beside_marker(prev)
        || !(is_whitespace_or_edge(prev)
            || (prev.is_some_and(is_punctuation)
                && !is_whitespace_or_edge(next)
                && !next.is_some_and(is_punctuation)));

    if cjk_friendly && matches!(run.marker, '*' | '_') {
        let (open, close) = cjk_flanking(run.marker, prev, next);
        if run.marker == '_' {
            // Deliberate extension for `中文_斜体_中文`: underscores between
            // two CJK letters pair like asterisks do in the CJK-friendly spec.
            let intraword_cjk =
                prev.is_some_and(is_cjk_character) && next.is_some_and(is_cjk_character);
            run.can_open = open || intraword_cjk;
            run.can_close = close || intraword_cjk;
        } else {
            run.can_open = open;
            run.can_close = close;
        }
        if run.marker == '~' && run.length > 2 {
            run.can_open = false;
            run.can_close = false;
        }
        return;
    }

    if run.marker == '_' {
        run.can_close = right_flanking && (!left_flanking || next.is_some_and(is_punctuation));
        run.can_open = left_flanking && (!right_flanking || prev.is_some_and(is_punctuation));
        return;
    }
    let inert = run.marker == '~' && run.length > 2;
    run.can_close = right_flanking && !inert;
    run.can_open = left_flanking && !inert;
}

fn cjk_flanking(marker: char, prev: Option<char>, next: Option<char>) -> (bool, bool) {
    let prev_char = prev.unwrap_or(' ');
    let next_char = next.unwrap_or(' ');
    let before_punctuation = prev.is_some_and(is_punctuation);
    let before_space_or_punctuation =
        prev.is_none_or(|character| character.is_whitespace()) || before_punctuation;
    let after_punctuation = next.is_some_and(is_punctuation);
    let after_space_or_punctuation =
        next.is_none_or(|character| character.is_whitespace()) || after_punctuation;

    if marker == '_' {
        let open = next.is_some_and(|character| !character.is_whitespace())
            && (!after_punctuation
                || before_space_or_punctuation
                || next.is_some_and(|c| matches!(c, '*' | '_')));
        let close = prev.is_some_and(|character| !character.is_whitespace())
            && (!before_punctuation
                || after_space_or_punctuation
                || prev.is_some_and(|c| matches!(c, '*' | '_')));
        return (
            open && (before_space_or_punctuation || !close),
            close && (after_space_or_punctuation || !open),
        );
    }

    let before_cjk = prev.is_some_and(is_cjk_character);
    let after_cjk = next.is_some_and(is_cjk_character);
    let open = next.is_some_and(|character| !character.is_whitespace())
        && (!after_punctuation
            || before_space_or_punctuation
            || before_cjk
            || after_cjk
            || next.is_some_and(|c| matches!(c, '*' | '_')));
    let close = prev.is_some_and(|character| !character.is_whitespace())
        && (!before_punctuation
            || after_space_or_punctuation
            || before_cjk
            || after_cjk
            || prev.is_some_and(|c| matches!(c, '*' | '_')));
    let _ = (prev_char, next_char);
    (open, close)
}

fn find_link_labels(scan: &Scan, from: usize) -> Vec<(usize, usize)> {
    let text = &scan.text;
    let bytes = text.as_bytes();
    let mut labels = Vec::new();
    let mut openers = Vec::new();
    let mut inactive_through = usize::MAX;
    let mut index = from;
    while index < bytes.len() {
        let byte = bytes[index];
        if !matches!(byte, b'[' | b']') || is_escaped(text, index) || !scan.is_prose_at(index) {
            index += 1;
            continue;
        }
        if byte == b'[' {
            openers.push(index);
            index += 1;
            continue;
        }
        if let Some(opener) = openers.pop() {
            if opener < inactive_through
                && bytes.get(index + 1) == Some(&b'(')
                && scan.in_link_url_at(index + 2)
            {
                labels.push((opener, index));
                if opener == 0
                    || bytes.get(opener - 1) != Some(&b'!')
                    || is_escaped(text, opener - 1)
                {
                    inactive_through = opener;
                }
            }
        }
        index += 1;
    }
    labels.sort_by(|left, right| left.0.cmp(&right.0).then(right.1.cmp(&left.1)));
    labels
}

fn scope_at(labels: &[(usize, usize)], index: usize) -> isize {
    let mut scope = -1;
    for (start, end) in labels {
        if *start < index && index < *end {
            scope = *start as isize;
        }
    }
    scope
}

fn collect_runs(scan: &Scan, from: usize, cjk_friendly: bool) -> Vec<DelimiterRun> {
    let text = &scan.text;
    let bytes = text.as_bytes();
    let labels = find_link_labels(scan, from);
    let mut runs = Vec::new();
    let mut index = from;
    while index < bytes.len() {
        let marker = bytes[index] as char;
        if !matches!(marker, '*' | '_' | '~') || !scan.is_prose_at(index) {
            index += 1;
            continue;
        }
        let mut end = index + 1;
        while end < bytes.len() && bytes[end] as char == marker && scan.is_prose_at(end) {
            end += 1;
        }
        let escaped = is_escaped(text, index);
        let start = if escaped { index + 1 } else { index };
        if end > start {
            let mut run = DelimiterRun {
                marker,
                index: start,
                length: end - start,
                count: end - start,
                can_open: false,
                can_close: false,
                prev_char: if escaped {
                    Some(marker)
                } else {
                    char_before(text, index)
                },
                next_char: char_at(text, end),
                scope: scope_at(&labels, start),
                pairs_opened: 0,
                pairs_closed: 0,
                closes_partially: false,
            };
            apply_flanking(&mut run, cjk_friendly);
            runs.push(run);
        }
        index = end;
    }
    runs
}

#[derive(Clone, Debug)]
struct DelimiterPair {
    opener: usize,
    closer: usize,
    used: usize,
}

#[derive(Clone, Debug)]
struct DelimiterMatch {
    pairs: Vec<DelimiterPair>,
    open: Vec<usize>,
    literal: usize,
}

fn violates_rule_of_three(opener: &DelimiterRun, closer: &DelimiterRun) -> bool {
    (closer.can_open || opener.can_close)
        && (opener.count + closer.count) % 3 == 0
        && !(opener.count % 3 == 0 && closer.count % 3 == 0)
}

fn can_match(opener: &DelimiterRun, closer: &DelimiterRun) -> bool {
    if opener.marker != closer.marker {
        return false;
    }
    if closer.marker == '~' {
        return opener.count == closer.count;
    }
    !violates_rule_of_three(opener, closer)
}

fn match_runs(runs: &mut [DelimiterRun]) -> DelimiterMatch {
    let mut stack: Vec<usize> = Vec::new();
    let mut pairs = Vec::new();
    for index in 0..runs.len() {
        if runs[index].can_close {
            while runs[index].count > 0 {
                let mut found = None;
                let mut stack_index = stack.len();
                while stack_index > 0 {
                    stack_index -= 1;
                    let opener_index = stack[stack_index];
                    if can_match(&runs[opener_index], &runs[index]) {
                        found = Some((stack_index, opener_index));
                        break;
                    }
                }
                let Some((stack_index, opener_index)) = found else {
                    break;
                };
                let used = if runs[index].marker == '~' {
                    runs[index].count
                } else if runs[opener_index].count >= 2 && runs[index].count >= 2 {
                    2
                } else {
                    1
                };
                runs[opener_index].count -= used;
                runs[index].count -= used;
                runs[opener_index].pairs_opened += 1;
                runs[index].pairs_closed += 1;
                runs[index].closes_partially = runs[opener_index].count > 0;
                pairs.push(DelimiterPair {
                    opener: opener_index,
                    closer: index,
                    used,
                });
                if runs[opener_index].count > 0 {
                    stack.truncate(stack_index + 1);
                } else {
                    stack.truncate(stack_index);
                }
            }
        }
        if runs[index].can_open && runs[index].count > 0 {
            stack.push(index);
        }
    }
    DelimiterMatch {
        pairs,
        open: stack,
        literal: runs.iter().map(|run| run.count).sum(),
    }
}

// ---------------------------------------------------------------------------
// Emphasis healing
// ---------------------------------------------------------------------------

fn find_insertion_point(text: &str) -> usize {
    let mut end = text.len();
    while end > 0
        && text[..end]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace)
    {
        end -= text[..end].chars().next_back().unwrap_or(' ').len_utf8();
    }
    if end > 0 {
        let previous = text[..end].chars().next_back().unwrap_or(' ');
        if previous == '\\' && !is_escaped(text, end - 1) {
            return end - 1;
        }
    }
    end
}

fn insert_closers(text: &str, at: usize, closers: &str) -> String {
    if closers.is_empty() {
        return text.to_owned();
    }
    let mut output = String::with_capacity(text.len() + closers.len());
    output.push_str(&text[..at]);
    output.push_str(closers);
    output.push_str(&text[at..]);
    output
}

struct GateContext {
    last_content: Option<usize>,
    previous_run: HashMap<usize, (char, usize, usize)>,
    /// closer run index -> opener run index
    first_closed_by: HashMap<usize, usize>,
}

fn prepare_gates(
    text: &str,
    insert_at: usize,
    runs: &[DelimiterRun],
    pairs: &[DelimiterPair],
) -> GateContext {
    let bytes = text.as_bytes();
    let mut last_content = None;
    let mut index = insert_at;
    while index > 0 {
        index -= 1;
        let byte = bytes[index];
        if byte.is_ascii_whitespace() || matches!(byte, b'*' | b'_' | b'~') {
            continue;
        }
        last_content = Some(index);
        break;
    }
    let mut previous_run = HashMap::new();
    for window in runs.windows(2) {
        previous_run.insert(
            window[1].index,
            (
                window[0].marker,
                window[0].index,
                window[0].index + window[0].length,
            ),
        );
    }
    let mut first_closed_by = HashMap::new();
    for pair in pairs {
        first_closed_by
            .entry(runs[pair.closer].index)
            .or_insert(runs[pair.opener].index);
    }
    GateContext {
        last_content,
        previous_run,
        first_closed_by,
    }
}

fn opens_cold_in_word(text: &str, run: &DelimiterRun, gates: &GateContext) -> bool {
    if run.marker != '*' {
        return false;
    }
    let previous = char_before(text, run.index);
    let next = char_at(text, run.index + run.length);
    if !previous.is_some_and(is_letter_or_digit)
        || !next.is_some_and(|character| character.is_alphanumeric())
    {
        return false;
    }
    let Some((previous_marker, previous_index, previous_end)) =
        gates.previous_run.get(&run.index).copied()
    else {
        return true;
    };
    if previous_marker != '*'
        || !text[previous_end..run.index]
            .chars()
            .all(is_letter_or_digit)
    {
        return true;
    }
    match gates.first_closed_by.get(&previous_index).copied() {
        Some(opener_index) => char_before(text, opener_index).is_some_and(is_letter_or_digit),
        None => false,
    }
}

fn opens_before_closing_punctuation(text: &str, run: &DelimiterRun) -> bool {
    char_before(text, run.index).is_none_or(char::is_whitespace)
        && char_at(text, run.index + run.length)
            .is_some_and(|character| matches!(character, ',' | ';'))
}

fn follows_escaped_marker(text: &str, run: &DelimiterRun) -> bool {
    run.index > 0
        && text.as_bytes()[run.index - 1] == run.marker as u8
        && is_escaped(text, run.index - 1)
}

fn line_ended(text: &str, run: &DelimiterRun) -> bool {
    let Some(offset) = text[run.index + run.length..].find('\n') else {
        return false;
    };
    text[run.index + run.length + offset + 1..]
        .chars()
        .any(|character| !character.is_whitespace())
}

fn is_gated(text: &str, run: &DelimiterRun, gates: &GateContext) -> bool {
    run.index + run.length > gates.last_content.unwrap_or(0)
        || (run.marker == '~' && run.count == 1)
        || (run.marker == '_' && run.length >= 4)
        || opens_cold_in_word(text, run, gates)
        || opens_before_closing_punctuation(text, run)
        || follows_escaped_marker(text, run)
}

fn without_duplicates(runs: &[DelimiterRun]) -> Option<Vec<usize>> {
    let mut groups: HashMap<(char, usize), Vec<usize>> = HashMap::new();
    for (index, run) in runs.iter().enumerate() {
        groups
            .entry((run.marker, run.count))
            .or_default()
            .push(index);
    }
    if groups.len() > 1 && groups.len() < runs.len() {
        return None;
    }
    let mut healable = Vec::new();
    for ((marker, count), group) in groups {
        if group.len() > 1 && (count == 1 || marker == '~') {
            return None;
        }
        if group.len() % 2 == 1 {
            if let Some(last) = group.iter().max_by_key(|index| runs[**index].index) {
                healable.push(*last);
            }
        }
    }
    healable.sort_by_key(|index| std::cmp::Reverse(runs[*index].index));
    Some(healable)
}

fn leaves_line_bare(text: &str, insert_at: usize) -> bool {
    let line_start = text[..insert_at].rfind('\n').map_or(0, |index| index + 1);
    let prefix = skip_container_prefix(text, line_start, insert_at);
    !text[prefix.content_start..insert_at]
        .chars()
        .any(|character| !character.is_whitespace() && !matches!(character, '*' | '_' | '~'))
}

fn close_candidate_score(
    text: &str,
    insert_at: usize,
    before_runs: &[DelimiterRun],
    before_literal: usize,
    targets: &[usize],
    closers: &str,
) -> Option<usize> {
    if leaves_line_bare(text, insert_at) {
        return None;
    }
    let healed = insert_closers(text, insert_at, closers);
    let scan = Scan::new(&healed);
    let from = find_inline_block_start(&scan);
    let mut runs = collect_runs(&scan, from, true);
    let result = match_runs(&mut runs);
    if result.literal > before_literal.saturating_sub(closers.len()) {
        return None;
    }
    let target_set: HashSet<usize> = targets.iter().copied().collect();
    for target in targets {
        let Some(before) = before_runs.get(*target) else {
            return None;
        };
        let Some(run) = runs.get(*target) else {
            return None;
        };
        if run.index != before.index || run.count != 0 {
            return None;
        }
    }
    let before_counts: HashMap<usize, usize> = before_runs
        .iter()
        .map(|run| (run.index, run.count))
        .collect();
    for (position, run) in runs.iter().enumerate() {
        if target_set.contains(&position) || run.index + run.length > insert_at {
            continue;
        }
        if before_counts.get(&run.index).copied().unwrap_or(run.count) != run.count {
            return None;
        }
    }
    // Closing a pair directly inside the same kind of emphasis is almost
    // always a misread of literal markers.
    for pair in &result.pairs {
        let opener = &runs[pair.opener];
        let closer = &runs[pair.closer];
        if closer.index + closer.length <= insert_at {
            continue;
        }
        let kind = if opener.marker == '~' {
            '~'
        } else {
            opener.marker
        };
        for other in &result.pairs {
            if std::ptr::eq(other, pair) {
                continue;
            }
            let other_opener = &runs[other.opener];
            let other_closer = &runs[other.closer];
            if other_opener.index <= opener.index
                && other_closer.index >= closer.index
                && other_opener.marker == kind
                && other.used == pair.used
            {
                return None;
            }
        }
    }
    Some(result.literal)
}

fn heal_emphasis(text: &str) -> String {
    if !text
        .chars()
        .any(|character| matches!(character, '*' | '_' | '~'))
    {
        return text.to_owned();
    }
    let insert_at = find_insertion_point(text);
    let scan = Scan::new(text);
    let from = find_inline_block_start(&scan);
    let mut runs = collect_runs(&scan, from, true);
    let result = match_runs(&mut runs);
    let open: Vec<usize> = result
        .open
        .iter()
        .copied()
        .filter(|index| runs[*index].scope == -1)
        .collect();
    if open.is_empty() {
        return text.to_owned();
    }
    let gates = prepare_gates(text, insert_at, &runs, &result.pairs);
    let projected_indices: Vec<usize> = open
        .iter()
        .copied()
        .filter(|index| {
            let run = &runs[*index];
            run.length <= MAX_DELIMITER_RUN
                && !is_gated(text, run, &gates)
                && !line_ended(text, run)
        })
        .collect();
    if projected_indices.is_empty() || projected_indices.len() > MAX_OPEN_RUNS {
        return text.to_owned();
    }
    let projected: Vec<DelimiterRun> = projected_indices
        .iter()
        .map(|index| runs[*index].clone())
        .collect();
    let Some(kept_positions) = without_duplicates(&projected) else {
        return text.to_owned();
    };
    let healable: Vec<usize> = kept_positions
        .into_iter()
        .map(|position| projected_indices[position])
        .collect();
    if healable.is_empty() {
        return text.to_owned();
    }

    let mut best: Option<(usize, String)> = None;
    let subsets = subsets(&healable);
    let mut work = 0usize;
    for subset in subsets {
        if subset.is_empty() {
            continue;
        }
        let mut base = String::new();
        for index in &subset {
            let run = &runs[*index];
            base.push_str(&run.marker.to_string().repeat(run.count));
        }
        let mut variants = vec![base.clone()];
        let first_marker = runs[subset[0]].marker;
        let uniform = subset
            .iter()
            .all(|index| runs[*index].marker == first_marker);
        if uniform {
            for extra in 1..=2 {
                variants.push(first_marker.to_string().repeat(base.len() + extra));
            }
        } else {
            for extra in 1..=2 {
                let mut variant = base.clone();
                variant.push_str(&first_marker.to_string().repeat(extra));
                variants.push(variant);
            }
        }
        for closers in variants {
            work += runs.len() + 1;
            if work > MAX_HEAL_WORK {
                return text.to_owned();
            }
            if let Some(score) =
                close_candidate_score(text, insert_at, &runs, result.literal, &subset, &closers)
            {
                let replace = best
                    .as_ref()
                    .is_none_or(|(best_score, _)| score < *best_score);
                if replace {
                    best = Some((score, closers));
                }
            }
        }
    }
    match best {
        Some((_, closers)) => insert_closers(text, insert_at, &closers),
        None => text.to_owned(),
    }
}

fn subsets(indices: &[usize]) -> Vec<Vec<usize>> {
    let mut all = vec![Vec::new()];
    for index in indices {
        let mut next = Vec::with_capacity(all.len() * 2);
        for subset in &all {
            let mut with = subset.clone();
            with.push(*index);
            next.push(with);
        }
        all.extend(next);
    }
    all.sort_by_key(|subset| std::cmp::Reverse(subset.len()));
    all
}

// ---------------------------------------------------------------------------
// CJK / text-event emphasis analysis
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct EmphasisSpan {
    /// Byte offset just after the opening markers (content starts here).
    pub open_at: usize,
    /// Byte offset where the closing markers begin (content ends here).
    pub close_at: usize,
    pub depth: usize,
    pub kind: EmphasisKind,
    /// Number of delimiter bytes to remove at each end.
    pub markers: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmphasisKind {
    Emphasis,
    Strong,
    Strikethrough,
}

/// Finds emphasis pairs in a `pulldown-cmark` text event that the strict
/// CommonMark flanking rules left as literal text (the CJK cases) and returns
/// marker-free span boundaries.
pub fn cjk_emphasis_spans(text: &str) -> Vec<EmphasisSpan> {
    if !text.chars().any(is_cjk_character)
        || !text
            .chars()
            .any(|character| matches!(character, '*' | '_' | '~'))
    {
        return Vec::new();
    }
    let scan = Scan::new(text);
    let mut runs = collect_runs(&scan, 0, true);
    let result = match_runs(&mut runs);
    if result.pairs.is_empty() {
        return Vec::new();
    }
    let mut spans = Vec::new();
    for pair in &result.pairs {
        let opener = &runs[pair.opener];
        let closer = &runs[pair.closer];
        let kind = match (opener.marker, pair.used) {
            ('~', 2) => EmphasisKind::Strikethrough,
            ('~', _) => continue,
            (_, 1) => EmphasisKind::Emphasis,
            (_, 2) => EmphasisKind::Strong,
            _ => continue,
        };
        spans.push(EmphasisSpan {
            open_at: opener.index + opener.length,
            close_at: closer.index,
            depth: 0,
            kind,
            markers: pair.used,
        });
    }
    if spans.is_empty() {
        return Vec::new();
    }
    spans.sort_by(|left, right| {
        left.open_at
            .cmp(&right.open_at)
            .then(right.close_at.cmp(&left.close_at))
    });
    let mut stack: Vec<usize> = Vec::new();
    let mut valid = Vec::with_capacity(spans.len());
    for span in spans {
        while stack.last().is_some_and(|end| *end <= span.open_at) {
            stack.pop();
        }
        if stack.last().is_some_and(|end| *end < span.close_at) {
            // Crossing pair: leave its markers literal.
            continue;
        }
        let depth = stack.len();
        stack.push(span.close_at);
        valid.push(EmphasisSpan { depth, ..span });
    }
    // Verify that shared delimiter runs do not consume markers twice.
    let mut opened = vec![0usize; runs.len()];
    let mut closed = vec![0usize; runs.len()];
    for span in &valid {
        if let Some(index) = runs
            .iter()
            .position(|run| run.index + run.length == span.open_at)
        {
            opened[index] += span.markers;
        }
        if let Some(index) = runs.iter().position(|run| run.index == span.close_at) {
            closed[index] += span.markers;
        }
    }
    for (index, run) in runs.iter().enumerate() {
        if opened[index] + closed[index] > run.length {
            return Vec::new();
        }
    }
    valid
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healed(text: &str) -> String {
        heal(text, false)
    }

    #[test]
    fn closes_bold_italic_and_strikethrough() {
        assert_eq!(healed("**bold"), "**bold**");
        assert_eq!(healed("*italic"), "*italic*");
        assert_eq!(healed("~~strike"), "~~strike~~");
        assert_eq!(healed("***both"), "***both***");
    }

    #[test]
    fn closes_cjk_emphasis() {
        assert_eq!(healed("**注意："), "**注意：**");
        assert_eq!(healed("**粗体。"), "**粗体。**");
        assert_eq!(healed("中文_斜体"), "中文_斜体_");
    }

    #[test]
    fn does_not_close_intraword_symbols() {
        assert_eq!(healed("hello*world"), "hello*world");
        assert_eq!(healed("2**3"), "2**3");
        assert_eq!(healed("a**b"), "a**b");
        assert_eq!(healed("M*A*S*H"), "M*A*S*H");
        assert_eq!(healed("snake_case"), "snake_case");
    }

    #[test]
    fn closes_outer_emphasis_around_closed_inner_emphasis() {
        assert_eq!(healed("**a *b* c"), "**a *b* c**");
        assert_eq!(healed("**a *b"), "**a *b***");
    }

    #[test]
    fn closes_inline_code_and_leaves_fences_alone() {
        assert_eq!(healed("`code"), "`code`");
        assert_eq!(healed("```rust\nfn main"), "```rust\nfn main");
        assert_eq!(healed("`a *b"), "`a *b`");
    }

    #[test]
    fn does_not_heal_inside_urls_or_math() {
        assert_eq!(healed("http://a.com/*x"), "http://a.com/*x");
        assert_eq!(healed("$x * y$ *z"), "$x * y$ *z*");
    }

    #[test]
    fn heals_links_images_and_math() {
        assert_eq!(
            healed("[text](https://exa"),
            "[text](streamdown:incomplete-link)"
        );
        assert_eq!(
            healed("![alt](https://exa"),
            "![alt](streamdown:incomplete-image)"
        );
        assert_eq!(healed("$$x^2"), "$$x^2$$");
    }

    #[test]
    fn escapes_single_tildes_and_comparison_operators() {
        assert_eq!(healed("20~25"), "20\\~25");
        assert_eq!(healed("- > 25"), "- \\> 25");
    }

    #[test]
    fn final_output_is_unchanged() {
        assert_eq!(heal("**bold", true), "**bold");
        assert_eq!(heal("```\ncode", true), "```\ncode");
    }

    #[test]
    fn healing_is_idempotent() {
        for input in [
            "**bold",
            "*italic",
            "~~strike",
            "中文_斜体",
            "**not closed *inner*",
            "`code",
            "[text](https://exa",
            "![alt](https://exa",
            "$$x^2",
            "a `b",
            "$$**https://exa|`",
            "[1. [",
            "注意：中文)1. [1. [",
            "注意：中文)1. [1. [^1]`",
        ] {
            let once = healed(input);
            assert_eq!(healed(&once), once, "not idempotent for {input:?}");
        }
    }

    #[test]
    fn healing_is_idempotent_for_every_prefix_of_mixed_markdown() {
        for document in [
            "**bold *italic `code` [link](https://example.com) ![img](https://example.com/a.png)\n",
            "> quote\n\n```rust\nfn main() {}\n```\n",
            "1. item\n2. item\n\n| a | b |\n|---|---|\n| 1 | 2 |\n",
            "中文**注意：**中文 ~~删除~~ $x$ $$y$$\n",
            "setext\n---\n\n<h1>raw</h1>\n\n20~25 and - > 25\n",
        ] {
            for (index, _) in document.char_indices() {
                let prefix = &document[..index];
                let once = healed(prefix);
                assert_eq!(healed(&once), once, "not idempotent for {prefix:?}");
            }
        }
    }

    fn next_random(seed: &mut u64) -> usize {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (*seed >> 33) as usize
    }

    #[test]
    fn healing_is_idempotent_for_random_token_streams() {
        const TOKENS: &[&str] = &[
            "a",
            "word",
            " ",
            "\n",
            "\n\n",
            "*",
            "**",
            "***",
            "_",
            "~~",
            "`",
            "``",
            "```",
            "[",
            "]",
            "(",
            ")",
            "!",
            "https://exa",
            "$",
            "$$",
            "- ",
            "1. ",
            "> ",
            "|",
            "---",
            "中文",
            "注意：",
            ":rocket:",
            "<b>",
            "</b>",
            "\\",
            "| a | b |\n|---|---|\n",
            "[^1]",
            "[^1]: note\n",
        ];
        let mut seed = 0x5eed_1234_9abc_def0;
        for _case in 0..24 {
            let mut document = String::new();
            let tokens = 1 + next_random(&mut seed) % 24;
            for _ in 0..tokens {
                document.push_str(TOKENS[next_random(&mut seed) % TOKENS.len()]);
            }
            let once = healed(&document);
            assert_eq!(
                healed(&once),
                once,
                "not idempotent for random document {document:?}"
            );
        }
    }

    #[test]
    fn cjk_emphasis_spans_are_found() {
        let spans = cjk_emphasis_spans("**注意：**中文");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].open_at, 2);
        assert_eq!(spans[0].close_at, 2 + "注意：".len());
        assert_eq!(spans[0].kind, EmphasisKind::Strong);

        let spans = cjk_emphasis_spans("中文_斜体_中文");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].kind, EmphasisKind::Emphasis);
    }

    #[test]
    fn cjk_spans_do_not_touch_code_or_math() {
        assert!(cjk_emphasis_spans("`**注意：**`").is_empty());
        assert!(cjk_emphasis_spans("$x * y$").is_empty());
    }
}
