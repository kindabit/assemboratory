//! Turns Markdown source into top-level blocks with stable signatures.
//!
//! The incremental renderer parses the whole document every frame (the plan's
//! chosen strategy) and compares the signature of each top-level block with
//! the previous frame. A block whose signature did not change is not touched.

use std::ops::Range;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

pub type EventWithRange<'a> = (Event<'a>, Range<usize>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    Paragraph,
    Heading,
    Code,
    List,
    Quote,
    Table,
    Html,
    FootnoteDefinition,
    Rule,
    Other,
}

impl BlockKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Paragraph => "paragraph",
            Self::Heading => "heading",
            Self::Code => "code",
            Self::List => "list",
            Self::Quote => "quote",
            Self::Table => "table",
            Self::Html => "html",
            Self::FootnoteDefinition => "footnote-def",
            Self::Rule => "rule",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockSig {
    a: u64,
    b: u64,
    kind: BlockKind,
    open: bool,
}

impl BlockSig {
    /// Stable 64-bit key used by the DOM layer for code hot paths and pools.
    pub fn key(self) -> u64 {
        self.a
    }
}

#[derive(Debug)]
pub struct Block<'a> {
    /// Source range of the top-level block, after healing.
    #[allow(dead_code)]
    pub range: Range<usize>,
    /// Source text of the document this block was parsed from.
    pub source: &'a str,
    pub kind: BlockKind,
    pub events: Vec<EventWithRange<'a>>,
    /// True for a streaming tail that can still be extended.
    pub open: bool,
    /// Fenced code blocks: whether a closing fence is present.
    pub fence_closed: bool,
    pub sig: BlockSig,
}

pub fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_GFM
}

/// Returns the kind and source range of the last top-level block without
/// building block events or signatures. Used by the healing pass so it does not
/// need a full `parse` before the real parse.
pub fn last_block(source: &str) -> Option<(BlockKind, Range<usize>)> {
    let mut depth = 0usize;
    let mut current: Option<(BlockKind, usize)> = None;
    let mut last = None;
    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if depth == 0 {
                    current = Some((kind_of(&tag), range.start));
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some((kind, start)) = current.take()
                {
                    last = Some((kind, start..range.end));
                }
            }
            Event::Rule if depth == 0 => last = Some((BlockKind::Rule, range)),
            _ => {}
        }
    }
    last
}

pub fn parse<'a>(source: &'a str, final_: bool) -> Vec<Block<'a>> {
    let mut blocks: Vec<Block<'a>> = Vec::new();
    let mut depth = 0usize;
    let mut current: Option<(BlockKind, usize, Vec<EventWithRange<'a>>)> = None;

    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        match &event {
            Event::Start(tag) => {
                if depth == 0 {
                    current = Some((kind_of(tag), range.start, Vec::new()));
                }
                if let Some((_, _, events)) = &mut current {
                    events.push((event.clone(), range.clone()));
                }
                depth += 1;
            }
            Event::End(_) => {
                if let Some((_, _, events)) = &mut current {
                    events.push((event.clone(), range.clone()));
                }
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some((kind, start, events)) = current.take()
                {
                    let fence_closed = kind != BlockKind::Code
                        || code_fence_closed(tag_of_last_start(&events), &source[start..range.end]);
                    blocks.push(Block {
                        range: start..range.end,
                        source,
                        kind,
                        events,
                        open: false,
                        fence_closed,
                        sig: BlockSig {
                            a: 0,
                            b: 0,
                            kind,
                            open: false,
                        },
                    });
                }
            }
            Event::Rule if depth == 0 => blocks.push(Block {
                range: range.clone(),
                source,
                kind: BlockKind::Rule,
                events: vec![(event.clone(), range.clone())],
                open: false,
                fence_closed: true,
                sig: BlockSig {
                    a: 0,
                    b: 0,
                    kind: BlockKind::Rule,
                    open: false,
                },
            }),
            _ => {
                if let Some((_, _, events)) = &mut current {
                    events.push((event.clone(), range.clone()));
                } else if depth == 0 {
                    // Defensive: a parser event without a block wrapper (for
                    // example a stray HTML event) becomes its own block.
                    let kind = match event {
                        Event::Html(_) | Event::InlineHtml(_) => BlockKind::Html,
                        _ => BlockKind::Other,
                    };
                    blocks.push(Block {
                        range: range.clone(),
                        source,
                        kind,
                        events: vec![(event.clone(), range.clone())],
                        open: false,
                        fence_closed: true,
                        sig: BlockSig {
                            a: 0,
                            b: 0,
                            kind,
                            open: false,
                        },
                    });
                }
            }
        }
    }

    if let Some(last) = blocks.last_mut()
        && !final_
    {
        let can_grow = !matches!(last.kind, BlockKind::Rule)
            && !(last.kind == BlockKind::Code
                && last.events.first().is_some_and(|(event, _)| {
                    matches!(
                        event,
                        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_)))
                    )
                })
                && last.fence_closed);
        if can_grow {
            last.open = true;
        }
    }

    for block in &mut blocks {
        block.sig = signature(block);
    }
    blocks
}

fn kind_of(tag: &Tag<'_>) -> BlockKind {
    match tag {
        Tag::Paragraph => BlockKind::Paragraph,
        Tag::Heading { .. } => BlockKind::Heading,
        Tag::CodeBlock(_) => BlockKind::Code,
        Tag::List(_) => BlockKind::List,
        Tag::BlockQuote(_) => BlockKind::Quote,
        Tag::Table(_) => BlockKind::Table,
        Tag::HtmlBlock => BlockKind::Html,
        Tag::FootnoteDefinition(_) => BlockKind::FootnoteDefinition,
        _ => BlockKind::Other,
    }
}

fn tag_of_last_start<'a>(events: &'a [EventWithRange<'a>]) -> Option<&'a Tag<'a>> {
    events.iter().find_map(|(event, _)| match event {
        Event::Start(tag) => Some(tag),
        _ => None,
    })
}

pub(crate) fn code_fence_closed(tag: Option<&Tag<'_>>, source: &str) -> bool {
    let Some(Tag::CodeBlock(kind)) = tag else {
        return true;
    };
    match kind {
        CodeBlockKind::Indented => true,
        CodeBlockKind::Fenced(_) => {
            let mut lines = source.split_inclusive('\n');
            let Some(first_line) = lines.next() else {
                return false;
            };
            let content = strip_container_prefix(first_line.trim_end_matches(['\r', '\n']));
            let Some(marker) = content
                .chars()
                .find(|character| matches!(character, '`' | '~'))
            else {
                return false;
            };
            let marker_index = content.find(marker).unwrap_or(0);
            let run_length = content[marker_index..]
                .chars()
                .take_while(|character| *character == marker)
                .count();
            if run_length < 3 {
                return false;
            }
            for line in lines {
                let line = line.trim_end_matches(['\r', '\n']);
                let content = strip_container_prefix(line);
                let content = content.trim_start();
                let run = content
                    .chars()
                    .take_while(|character| *character == marker)
                    .count();
                if run >= run_length && content[run..].trim().is_empty() {
                    return true;
                }
            }
            false
        }
    }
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

// ---------------------------------------------------------------------------
// Signatures
// ---------------------------------------------------------------------------

struct SigHasher {
    a: u64,
    b: u64,
}

impl SigHasher {
    fn new() -> Self {
        Self {
            a: 0xcbf2_9ce4_8422_2325,
            b: 0x9e37_79b9_7f4a_7c15,
        }
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.a ^= u64::from(*byte);
            self.a = self.a.wrapping_mul(0x0000_0100_0000_01b3);
            self.b ^= u64::from(*byte).wrapping_add(0x9e37_79b9);
            self.b = self.b.rotate_left(5).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    fn usz(&mut self, value: usize) {
        self.write(&(value as u64).to_le_bytes());
    }

    fn byte(&mut self, value: u8) {
        self.write(&[value]);
    }
}

fn signature(block: &Block<'_>) -> BlockSig {
    let mut hasher = SigHasher::new();
    hasher.byte(block.kind as u8);
    hasher.byte(u8::from(block.open));
    hasher.usz(block.events.len());
    for (event, range) in &block.events {
        hasher.usz(range.start);
        hasher.usz(range.end);
        hash_event(&mut hasher, event);
    }
    BlockSig {
        a: hasher.a,
        b: hasher.b,
        kind: block.kind,
        open: block.open,
    }
}

fn hash_str(hasher: &mut SigHasher, value: &str) {
    hasher.usz(value.len());
    hasher.write(value.as_bytes());
}

fn hash_event(hasher: &mut SigHasher, event: &Event<'_>) {
    match event {
        Event::Start(tag) => {
            hasher.byte(1);
            hash_tag(hasher, tag);
        }
        Event::End(tag) => {
            hasher.byte(2);
            hash_tag_end(hasher, *tag);
        }
        Event::Text(text) => {
            hasher.byte(3);
            hash_str(hasher, text);
        }
        Event::Code(code) => {
            hasher.byte(4);
            hash_str(hasher, code);
        }
        Event::InlineMath(math) => {
            hasher.byte(5);
            hash_str(hasher, math);
        }
        Event::DisplayMath(math) => {
            hasher.byte(6);
            hash_str(hasher, math);
        }
        Event::Html(html) => {
            hasher.byte(7);
            hash_str(hasher, html);
        }
        Event::InlineHtml(html) => {
            hasher.byte(8);
            hash_str(hasher, html);
        }
        Event::FootnoteReference(label) => {
            hasher.byte(9);
            hash_str(hasher, label);
        }
        Event::SoftBreak => hasher.byte(10),
        Event::HardBreak => hasher.byte(11),
        Event::Rule => hasher.byte(12),
        Event::TaskListMarker(done) => {
            hasher.byte(13);
            hasher.byte(u8::from(*done));
        }
    }
}

fn hash_heading_level(hasher: &mut SigHasher, level: HeadingLevel) {
    hasher.byte(level as u8);
}

fn hash_alignment(hasher: &mut SigHasher, alignment: Alignment) {
    hasher.byte(match alignment {
        Alignment::None => 0,
        Alignment::Left => 1,
        Alignment::Center => 2,
        Alignment::Right => 3,
    });
}

fn hash_link_type(hasher: &mut SigHasher, link_type: pulldown_cmark::LinkType) {
    hasher.byte(match link_type {
        pulldown_cmark::LinkType::Inline => 0,
        pulldown_cmark::LinkType::Reference => 1,
        pulldown_cmark::LinkType::ReferenceUnknown => 2,
        pulldown_cmark::LinkType::Collapsed => 3,
        pulldown_cmark::LinkType::CollapsedUnknown => 4,
        pulldown_cmark::LinkType::Shortcut => 5,
        pulldown_cmark::LinkType::ShortcutUnknown => 6,
        pulldown_cmark::LinkType::Autolink => 7,
        pulldown_cmark::LinkType::Email => 8,
        pulldown_cmark::LinkType::WikiLink { has_pothole } => 9 + u8::from(has_pothole),
    });
}

fn hash_tag(hasher: &mut SigHasher, tag: &Tag<'_>) {
    match tag {
        Tag::Paragraph => hasher.byte(1),
        Tag::Heading {
            level,
            id,
            classes,
            attrs,
        } => {
            hasher.byte(2);
            hash_heading_level(hasher, *level);
            match id {
                Some(id) => {
                    hasher.byte(1);
                    hash_str(hasher, id);
                }
                None => hasher.byte(0),
            }
            hasher.usz(classes.len());
            for class in classes {
                hash_str(hasher, class);
            }
            hasher.usz(attrs.len());
            for (key, value) in attrs {
                hash_str(hasher, key);
                match value {
                    Some(value) => {
                        hasher.byte(1);
                        hash_str(hasher, value);
                    }
                    None => hasher.byte(0),
                }
            }
        }
        Tag::BlockQuote(kind) => {
            hasher.byte(3);
            hasher.byte(match kind {
                None => 0,
                Some(pulldown_cmark::BlockQuoteKind::Note) => 1,
                Some(pulldown_cmark::BlockQuoteKind::Tip) => 2,
                Some(pulldown_cmark::BlockQuoteKind::Important) => 3,
                Some(pulldown_cmark::BlockQuoteKind::Warning) => 4,
                Some(pulldown_cmark::BlockQuoteKind::Caution) => 5,
            });
        }
        Tag::CodeBlock(kind) => {
            hasher.byte(4);
            match kind {
                CodeBlockKind::Indented => hasher.byte(0),
                CodeBlockKind::Fenced(info) => {
                    hasher.byte(1);
                    hash_str(hasher, info);
                }
            }
        }
        Tag::HtmlBlock => hasher.byte(5),
        Tag::List(start) => {
            hasher.byte(6);
            match start {
                Some(start) => {
                    hasher.byte(1);
                    hasher.usz(*start as usize);
                }
                None => hasher.byte(0),
            }
        }
        Tag::Item => hasher.byte(7),
        Tag::FootnoteDefinition(label) => {
            hasher.byte(8);
            hash_str(hasher, label);
        }
        Tag::DefinitionList => hasher.byte(9),
        Tag::DefinitionListTitle => hasher.byte(10),
        Tag::DefinitionListDefinition => hasher.byte(11),
        Tag::Table(alignments) => {
            hasher.byte(12);
            hasher.usz(alignments.len());
            for alignment in alignments {
                hash_alignment(hasher, *alignment);
            }
        }
        Tag::TableHead => hasher.byte(13),
        Tag::TableRow => hasher.byte(14),
        Tag::TableCell => hasher.byte(15),
        Tag::Emphasis => hasher.byte(16),
        Tag::Strong => hasher.byte(17),
        Tag::Strikethrough => hasher.byte(18),
        Tag::Superscript => hasher.byte(19),
        Tag::Subscript => hasher.byte(20),
        Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        } => {
            hasher.byte(21);
            hash_link_type(hasher, *link_type);
            hash_str(hasher, dest_url);
            hash_str(hasher, title);
            hash_str(hasher, id);
        }
        Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        } => {
            hasher.byte(22);
            hash_link_type(hasher, *link_type);
            hash_str(hasher, dest_url);
            hash_str(hasher, title);
            hash_str(hasher, id);
        }
        Tag::MetadataBlock(kind) => {
            hasher.byte(23);
            hasher.byte(match kind {
                pulldown_cmark::MetadataBlockKind::YamlStyle => 0,
                pulldown_cmark::MetadataBlockKind::PlusesStyle => 1,
            });
        }
    }
}

fn hash_tag_end(hasher: &mut SigHasher, tag: TagEnd) {
    match tag {
        TagEnd::Paragraph => hasher.byte(1),
        TagEnd::Heading(level) => {
            hasher.byte(2);
            hash_heading_level(hasher, level);
        }
        TagEnd::BlockQuote(kind) => {
            hasher.byte(3);
            hasher.byte(match kind {
                None => 0,
                Some(pulldown_cmark::BlockQuoteKind::Note) => 1,
                Some(pulldown_cmark::BlockQuoteKind::Tip) => 2,
                Some(pulldown_cmark::BlockQuoteKind::Important) => 3,
                Some(pulldown_cmark::BlockQuoteKind::Warning) => 4,
                Some(pulldown_cmark::BlockQuoteKind::Caution) => 5,
            });
        }
        TagEnd::CodeBlock => hasher.byte(4),
        TagEnd::HtmlBlock => hasher.byte(5),
        TagEnd::List(ordered) => {
            hasher.byte(6);
            hasher.byte(u8::from(ordered));
        }
        TagEnd::Item => hasher.byte(7),
        TagEnd::FootnoteDefinition => hasher.byte(8),
        TagEnd::DefinitionList => hasher.byte(9),
        TagEnd::DefinitionListTitle => hasher.byte(10),
        TagEnd::DefinitionListDefinition => hasher.byte(11),
        TagEnd::Table => hasher.byte(12),
        TagEnd::TableHead => hasher.byte(13),
        TagEnd::TableRow => hasher.byte(14),
        TagEnd::TableCell => hasher.byte(15),
        TagEnd::Emphasis => hasher.byte(16),
        TagEnd::Strong => hasher.byte(17),
        TagEnd::Strikethrough => hasher.byte(18),
        TagEnd::Superscript => hasher.byte(19),
        TagEnd::Subscript => hasher.byte(20),
        TagEnd::Link => hasher.byte(21),
        TagEnd::Image => hasher.byte(22),
        TagEnd::MetadataBlock(kind) => {
            hasher.byte(23);
            hasher.byte(match kind {
                pulldown_cmark::MetadataBlockKind::YamlStyle => 0,
                pulldown_cmark::MetadataBlockKind::PlusesStyle => 1,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_top_level_blocks() {
        let source = "# Title\n\npara *em*\n\n- a\n- b\n\n```rust\nfn main() {}\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let blocks = parse(source, true);
        assert_eq!(
            blocks.iter().map(|block| block.kind).collect::<Vec<_>>(),
            vec![
                BlockKind::Heading,
                BlockKind::Paragraph,
                BlockKind::List,
                BlockKind::Code,
                BlockKind::Table
            ]
        );
        assert!(blocks.iter().all(|block| !block.open));
        assert!(blocks[3].fence_closed);
    }

    #[test]
    fn unclosed_fence_is_open_and_not_closed() {
        let blocks = parse("```rust\nfn main", false);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].kind, BlockKind::Code);
        assert!(blocks[0].open);
        assert!(!blocks[0].fence_closed);
    }

    #[test]
    fn signatures_are_stable_for_completed_blocks() {
        let first = parse("para one\n\npara two\n", false);
        let second = parse("para one\n\npara two grows\n", false);
        assert_eq!(first[0].sig, second[0].sig);
        assert_ne!(first[1].sig, second[1].sig);
    }

    #[test]
    fn open_flag_only_applies_to_the_tail() {
        let blocks = parse("one\n\ntwo", false);
        assert!(!blocks[0].open);
        assert!(blocks[1].open);
    }

    #[test]
    fn last_block_agrees_with_full_parse() {
        for source in [
            "one\n\ntwo\n",
            "- one\n- two",
            "> quote\n\n```rust\nfn main",
            "| a | b |\n|---|---|\n| 1 | 2 |",
            "***注意：***中文",
        ] {
            let blocks = parse(source, false);
            let last = blocks.last().map(|block| (block.kind, block.range.clone()));
            let scanned = last_block(source);
            assert_eq!(scanned, last, "last block mismatch for {source:?}");
        }
    }

    #[test]
    fn code_fence_closure_matrix() {
        for (source, expected) in [
            ("```rust\nfn main\n```\n", true),
            ("```rust\nfn main", false),
            ("~~~\ncode\n~~~\n", true),
            ("~~~~\ncode\n~~~\n", false),
            ("```\ncode\n````\n", true),
            ("    indented code\n", true),
        ] {
            let blocks = parse(source, false);
            let code = blocks
                .iter()
                .find(|block| block.kind == BlockKind::Code)
                .unwrap_or_else(|| panic!("no code block in {source:?}"));
            assert_eq!(code.fence_closed, expected, "fence state for {source:?}");
        }
    }
}
