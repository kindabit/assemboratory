//! DOM-independent render tree.
//!
//! `pulldown-cmark` events are mapped to this tree first. Unit tests compare
//! trees produced by incremental prefixes with a one-shot render, and the DOM
//! layer only has to know how to mount [`RenderNode`] values.

use std::collections::HashMap;

use pulldown_cmark::{Alignment, Event, Tag, TagEnd};

use crate::markdown::{
    cjk::{self, InlinePiece},
    highlight, sanitize,
    segment::{Block, BlockKind, code_fence_closed},
};

#[cfg(any(test, not(target_arch = "wasm32")))]
use crate::markdown::segment::BlockSig;

#[derive(Clone, Debug, PartialEq)]
pub enum RenderNode {
    Element {
        tag: &'static str,
        attrs: Vec<(&'static str, String)>,
        children: Vec<RenderNode>,
    },
    Text(String),
    /// Trusted HTML produced by syntect / KaTeX / mermaid.
    #[allow(dead_code)]
    RawHtml(String),
    Math {
        tex: String,
        display: bool,
    },
    Diagram {
        source: String,
        key: u64,
    },
    CodeBlock {
        lang: String,
        code: String,
        closed: bool,
        highlighted: Option<String>,
        key: u64,
    },
}

impl RenderNode {
    pub fn element(tag: &'static str, children: Vec<RenderNode>) -> Self {
        Self::Element {
            tag,
            attrs: Vec::new(),
            children,
        }
    }

    pub fn element_with(
        tag: &'static str,
        attrs: Vec<(&'static str, String)>,
        children: Vec<RenderNode>,
    ) -> Self {
        Self::Element {
            tag,
            attrs,
            children,
        }
    }

    pub fn plain_text(&self) -> String {
        match self {
            Self::Element { children, .. } => children.iter().map(Self::plain_text).collect(),
            Self::Text(text) => text.clone(),
            Self::RawHtml(_) | Self::Math { .. } | Self::Diagram { .. } => String::new(),
            Self::CodeBlock { code, .. } => code.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RenderOptions {
    pub highlight: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self { highlight: true }
    }
}

#[cfg(any(test, not(target_arch = "wasm32")))]
#[derive(Clone, Debug, PartialEq)]
pub struct RenderedBlock {
    pub kind: BlockKind,
    pub open: bool,
    pub key: u64,
    pub sig: BlockSig,
    pub nodes: Vec<RenderNode>,
}

#[cfg(any(test, not(target_arch = "wasm32")))]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderedDocument {
    pub blocks: Vec<RenderedBlock>,
}

#[cfg(any(test, not(target_arch = "wasm32")))]
impl RenderedDocument {
    pub fn plain_text(&self) -> String {
        self.blocks
            .iter()
            .flat_map(|block| block.nodes.iter())
            .map(RenderNode::plain_text)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub struct RenderContext {
    footnote_numbers: HashMap<String, usize>,
    footnote_ref_counts: HashMap<String, usize>,
}

impl RenderContext {
    pub fn new(blocks: &[Block<'_>]) -> Self {
        let mut numbers = HashMap::new();
        let mut next = 1usize;
        for block in blocks {
            for (event, _) in &block.events {
                if let Event::FootnoteReference(label) = event
                    && !numbers.contains_key(label.as_ref())
                {
                    numbers.insert(label.to_string(), next);
                    next += 1;
                }
            }
        }
        for block in blocks {
            for (event, _) in &block.events {
                if let Event::Start(Tag::FootnoteDefinition(label)) = event
                    && !numbers.contains_key(label.as_ref())
                {
                    numbers.insert(label.to_string(), next);
                    next += 1;
                }
            }
        }
        Self {
            footnote_numbers: numbers,
            footnote_ref_counts: HashMap::new(),
        }
    }

    /// The global label -> number mapping. Incremental rendering must rebuild
    /// all footnote blocks when this changes, because block-local events do
    /// not contain their final number.
    pub fn numbers(&self) -> &HashMap<String, usize> {
        &self.footnote_numbers
    }

    fn footnote_number(&self, label: &str) -> usize {
        self.footnote_numbers.get(label).copied().unwrap_or(1)
    }

    fn footnote_ref_id(&mut self, label: &str) -> (usize, bool) {
        let number = self.footnote_number(label);
        let count = self
            .footnote_ref_counts
            .entry(label.to_owned())
            .or_insert(0);
        *count += 1;
        (number, *count == 1)
    }

    /// Seeds the reference counter from blocks that are already mounted and
    /// will not be rebuilt this frame.
    #[allow(dead_code)]
    pub fn seed_footnote_refs(&mut self, blocks: &[Block<'_>]) {
        for block in blocks {
            for (event, _) in &block.events {
                if let Event::FootnoteReference(label) = event {
                    *self
                        .footnote_ref_counts
                        .entry(label.to_string())
                        .or_insert(0) += 1;
                }
            }
        }
    }
}

#[allow(dead_code)]
#[cfg(any(test, not(target_arch = "wasm32")))]
pub fn build_document(blocks: &[Block<'_>], options: &RenderOptions) -> RenderedDocument {
    let mut context = RenderContext::new(blocks);
    let mut rendered = Vec::with_capacity(blocks.len());
    for block in blocks {
        rendered.push(RenderedBlock {
            kind: block.kind,
            open: block.open,
            key: block.sig.key(),
            sig: block.sig,
            nodes: build_block(block, &mut context, options),
        });
    }
    RenderedDocument { blocks: rendered }
}

pub fn build_block(
    block: &Block<'_>,
    context: &mut RenderContext,
    options: &RenderOptions,
) -> Vec<RenderNode> {
    if block.kind == BlockKind::Code {
        return vec![build_code_block(block, options)];
    }
    if block.kind == BlockKind::Rule {
        return vec![RenderNode::element("hr", Vec::new())];
    }

    let mut builder = Builder::new(context, block.source, block.open, options);
    for (event, range) in &block.events {
        builder.event(event, range);
    }
    builder.finish(block)
}

fn build_code_block(block: &Block<'_>, options: &RenderOptions) -> RenderNode {
    let mut lang = String::new();
    let mut code = String::new();
    for (event, _) in &block.events {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                if let pulldown_cmark::CodeBlockKind::Fenced(info) = kind {
                    lang = sanitize::safe_language(info).unwrap_or_default();
                }
            }
            Event::Text(text) => code.push_str(text),
            _ => {}
        }
    }
    let is_fenced = block.events.first().is_some_and(|(event, _)| {
        matches!(
            event,
            Event::Start(Tag::CodeBlock(pulldown_cmark::CodeBlockKind::Fenced(_)))
        )
    });
    let closed = !block.open;
    if is_fenced && lang == "mermaid" && (block.fence_closed || !block.open) {
        return RenderNode::Diagram {
            source: code,
            key: block.sig.key(),
        };
    }
    let highlighted = if options.highlight && closed && !lang.is_empty() {
        highlight::highlight(&lang, &code)
    } else {
        None
    };
    RenderNode::CodeBlock {
        lang,
        code,
        closed,
        highlighted,
        key: block.sig.key(),
    }
}

enum Frame {
    Element {
        tag: &'static str,
        attrs: Vec<(&'static str, String)>,
        children: Vec<RenderNode>,
    },
    Image {
        dest: String,
        title: String,
        children: Vec<RenderNode>,
        incomplete: bool,
    },
}

impl Frame {
    fn children_mut(&mut self) -> &mut Vec<RenderNode> {
        match self {
            Self::Element { children, .. } => children,
            Self::Image { children, .. } => children,
        }
    }

    fn into_node(self) -> RenderNode {
        match self {
            Self::Element {
                tag,
                attrs,
                children,
            } => RenderNode::Element {
                tag,
                attrs,
                children,
            },
            Self::Image {
                dest,
                title,
                children,
                incomplete,
            } => {
                let alt = children
                    .iter()
                    .map(RenderNode::plain_text)
                    .collect::<String>();
                if incomplete {
                    return RenderNode::element_with(
                        "span",
                        vec![
                            ("class", "image-placeholder".to_owned()),
                            ("title", "图片正在生成…".to_owned()),
                        ],
                        vec![RenderNode::Text(alt)],
                    );
                }
                match sanitize::safe_image_url(&dest) {
                    Some(src) => {
                        let mut attrs = vec![
                            ("src", src),
                            ("alt", alt),
                            ("loading", "lazy".to_owned()),
                            ("referrerpolicy", "no-referrer".to_owned()),
                        ];
                        if !title.is_empty() {
                            attrs.push(("title", title));
                        }
                        RenderNode::element_with("img", attrs, Vec::new())
                    }
                    None => RenderNode::element_with(
                        "span",
                        vec![
                            ("class", "image-placeholder".to_owned()),
                            ("title", "图片地址不安全".to_owned()),
                        ],
                        vec![RenderNode::Text(alt)],
                    ),
                }
            }
        }
    }
}

struct CodeState {
    lang: String,
    code: String,
    key: u64,
    closed: bool,
}

struct Builder<'a> {
    context: &'a mut RenderContext,
    source: &'a str,
    block_open: bool,
    options: &'a RenderOptions,
    root: Vec<RenderNode>,
    stack: Vec<Frame>,
    code: Option<CodeState>,
    table: Option<TableState>,
    pending_text: String,
    footnotes: Vec<usize>,
    link_depth: usize,
    image_depth: usize,
}

#[derive(Default)]
struct TableState {
    alignments: Vec<Alignment>,
    in_head: bool,
    cell: usize,
}

impl<'a> Builder<'a> {
    fn new(
        context: &'a mut RenderContext,
        source: &'a str,
        block_open: bool,
        options: &'a RenderOptions,
    ) -> Self {
        Self {
            context,
            source,
            block_open,
            options,
            root: Vec::new(),
            stack: Vec::new(),
            code: None,
            table: None,
            pending_text: String::new(),
            footnotes: Vec::new(),
            link_depth: 0,
            image_depth: 0,
        }
    }

    fn finish(mut self, block: &Block<'_>) -> Vec<RenderNode> {
        self.flush_text();
        // A well-formed event stream leaves exactly one root node for the
        // block kinds we render. Defensive unwinding keeps malformed input
        // visible instead of dropping it.
        while let Some(frame) = self.stack.pop() {
            self.append(frame.into_node());
        }
        if self.root.is_empty() {
            self.root.push(RenderNode::element(
                "div",
                vec![RenderNode::Text(block.kind.as_str().to_owned())],
            ));
        }
        self.root
    }

    fn append(&mut self, node: RenderNode) {
        if let Some(frame) = self.stack.last_mut() {
            frame.children_mut().push(node);
        } else {
            self.root.push(node);
        }
    }

    fn push(&mut self, frame: Frame) {
        self.stack.push(frame);
    }

    fn push_element(&mut self, tag: &'static str, attrs: Vec<(&'static str, String)>) {
        self.push(Frame::Element {
            tag,
            attrs,
            children: Vec::new(),
        });
    }

    fn pop(&mut self) -> Option<RenderNode> {
        self.stack.pop().map(Frame::into_node)
    }

    fn pop_into_parent(&mut self) {
        if let Some(node) = self.pop() {
            self.append(node);
        }
    }

    fn event(&mut self, event: &Event<'_>, range: &std::ops::Range<usize>) {
        if let Some(state) = &mut self.code {
            match event {
                Event::Text(text) => state.code.push_str(text),
                Event::End(TagEnd::CodeBlock) => {
                    let CodeState {
                        lang,
                        code,
                        key,
                        closed,
                    } = self.code.take().unwrap_or_else(|| CodeState {
                        lang: String::new(),
                        code: String::new(),
                        key: 0,
                        closed: true,
                    });
                    let node = if lang == "mermaid" && closed {
                        RenderNode::Diagram { source: code, key }
                    } else {
                        let highlighted = if self.options.highlight && closed && !lang.is_empty() {
                            highlight::highlight(&lang, &code)
                        } else {
                            None
                        };
                        RenderNode::CodeBlock {
                            lang,
                            code,
                            closed,
                            highlighted,
                            key,
                        }
                    };
                    self.append(node);
                }
                _ => {}
            }
            return;
        }

        match event {
            Event::Text(text) => {
                self.pending_text.push_str(text);
                return;
            }
            Event::SoftBreak => {
                self.pending_text.push('\n');
                return;
            }
            _ => self.flush_text(),
        }

        match event {
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.end(*tag),
            Event::Code(code) => self.append(RenderNode::element(
                "code",
                vec![RenderNode::Text(code.to_string())],
            )),
            Event::InlineMath(math) => self.append(RenderNode::Math {
                tex: math.to_string(),
                display: false,
            }),
            Event::DisplayMath(math) => self.append(RenderNode::Math {
                tex: math.to_string(),
                display: true,
            }),
            Event::Html(html) | Event::InlineHtml(html) => {
                self.append(RenderNode::Text(html.to_string()));
            }
            Event::FootnoteReference(label) => {
                let (number, first) = self.context.footnote_ref_id(label);
                let mut attrs = vec![("class", "footnote-ref".to_owned())];
                if first {
                    attrs.push(("id", format!("fnref-{number}")));
                }
                self.append(RenderNode::element_with(
                    "sup",
                    attrs,
                    vec![RenderNode::element_with(
                        "a",
                        vec![("href", format!("#fn-{number}"))],
                        vec![RenderNode::Text(number.to_string())],
                    )],
                ));
            }
            Event::HardBreak => self.append(RenderNode::element("br", Vec::new())),
            Event::Rule => self.append(RenderNode::element("hr", Vec::new())),
            Event::TaskListMarker(done) => {
                let mut attrs = vec![
                    ("type", "checkbox".to_owned()),
                    ("disabled", "disabled".to_owned()),
                    ("class", "task-checkbox".to_owned()),
                ];
                if *done {
                    attrs.push(("checked", "checked".to_owned()));
                }
                self.append(RenderNode::element_with("input", attrs, Vec::new()));
            }
            Event::Text(_) | Event::SoftBreak => {}
        }
    }

    fn inline_text(&mut self, text: &str) {
        let allow_links = self.link_depth == 0 && self.image_depth == 0;
        for piece in cjk::enrich_with_links(text, allow_links) {
            self.append(piece_to_node(piece));
        }
    }

    fn flush_text(&mut self) {
        if self.pending_text.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.pending_text);
        self.inline_text(&text);
    }

    fn start(&mut self, tag: &Tag<'_>, range: &std::ops::Range<usize>) {
        match tag {
            Tag::Paragraph => self.push_element("p", Vec::new()),
            Tag::Heading { level, .. } => {
                let tag = match level {
                    pulldown_cmark::HeadingLevel::H1 => "h1",
                    pulldown_cmark::HeadingLevel::H2 => "h2",
                    pulldown_cmark::HeadingLevel::H3 => "h3",
                    pulldown_cmark::HeadingLevel::H4 => "h4",
                    pulldown_cmark::HeadingLevel::H5 => "h5",
                    pulldown_cmark::HeadingLevel::H6 => "h6",
                };
                self.push_element(tag, Vec::new());
            }
            Tag::BlockQuote(kind) => {
                if let Some(kind) = kind {
                    let (class, title) = alert_info(*kind);
                    self.push_element(
                        "blockquote",
                        vec![("class", format!("markdown-alert {class}"))],
                    );
                    self.append(RenderNode::element_with(
                        "p",
                        vec![("class", "markdown-alert-title".to_owned())],
                        vec![RenderNode::Text(title.to_owned())],
                    ));
                } else {
                    self.push_element("blockquote", Vec::new());
                }
            }
            Tag::CodeBlock(kind) => {
                let lang = match kind {
                    pulldown_cmark::CodeBlockKind::Fenced(info) => {
                        sanitize::safe_language(info).unwrap_or_default()
                    }
                    pulldown_cmark::CodeBlockKind::Indented => String::new(),
                };
                let closed = match kind {
                    pulldown_cmark::CodeBlockKind::Fenced(_) => {
                        code_fence_closed(Some(tag), &self.source[range.clone()])
                            || !self.block_open
                    }
                    pulldown_cmark::CodeBlockKind::Indented => true,
                };
                self.code = Some(CodeState {
                    lang,
                    code: String::new(),
                    key: nested_code_key(range.start),
                    closed,
                });
            }
            Tag::HtmlBlock => {
                self.push_element("div", vec![("class", "markdown-raw-html".to_owned())])
            }
            Tag::List(start) => match start {
                Some(start) => self.push_element("ol", vec![("start", start.to_string())]),
                None => self.push_element("ul", Vec::new()),
            },
            Tag::Item => self.push_element("li", Vec::new()),
            Tag::FootnoteDefinition(label) => {
                let number = self.context.footnote_number(label);
                self.footnotes.push(number);
                self.push_element("div", vec![("class", "footnote-def".to_owned())]);
                self.push_element("ol", vec![("class", "footnotes".to_owned())]);
                self.push_element(
                    "li",
                    vec![
                        ("id", format!("fn-{number}")),
                        ("class", "footnote-item".to_owned()),
                    ],
                );
            }
            Tag::Table(alignments) => {
                self.table = Some(TableState {
                    alignments: alignments.clone(),
                    ..TableState::default()
                });
                self.push_element("div", vec![("class", "table-wrap".to_owned())]);
                self.push_element("table", Vec::new());
            }
            Tag::TableHead => {
                if let Some(table) = &mut self.table {
                    table.in_head = true;
                    table.cell = 0;
                }
                self.push_element("thead", Vec::new());
                self.push_element("tr", Vec::new());
            }
            Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.cell = 0;
                }
                self.push_element("tr", Vec::new());
            }
            Tag::TableCell => {
                let (tag, alignment) = if let Some(table) = &mut self.table {
                    let tag = if table.in_head { "th" } else { "td" };
                    let alignment = table.alignments.get(table.cell).copied();
                    table.cell += 1;
                    (tag, alignment)
                } else {
                    ("td", None)
                };
                let mut attrs = Vec::new();
                if let Some(alignment) = alignment {
                    let value = match alignment {
                        Alignment::None => None,
                        Alignment::Left => Some("left"),
                        Alignment::Center => Some("center"),
                        Alignment::Right => Some("right"),
                    };
                    if let Some(value) = value {
                        attrs.push(("style", format!("text-align:{value}")));
                    }
                }
                self.push_element(tag, attrs);
            }
            Tag::Emphasis => self.push_element("em", Vec::new()),
            Tag::Strong => self.push_element("strong", Vec::new()),
            Tag::Strikethrough => self.push_element("del", Vec::new()),
            Tag::Link {
                dest_url, title, ..
            } => {
                self.link_depth += 1;
                if dest_url.as_ref() == sanitize::INCOMPLETE_LINK {
                    self.push_element("span", vec![("class", "incomplete-link".to_owned())]);
                } else if let Some(href) = sanitize::safe_link_url(dest_url) {
                    let mut attrs = vec![("href", href.clone())];
                    if is_http_url(&href) {
                        attrs.push(("target", "_blank".to_owned()));
                        attrs.push(("rel", "noopener noreferrer".to_owned()));
                    }
                    if !title.is_empty() {
                        attrs.push(("title", title.to_string()));
                    }
                    self.push_element("a", attrs);
                } else {
                    self.push_element("span", vec![("class", "unsafe-link".to_owned())]);
                }
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                self.image_depth += 1;
                let incomplete = dest_url.as_ref() == sanitize::INCOMPLETE_LINK
                    || dest_url.as_ref() == sanitize::INCOMPLETE_IMAGE;
                self.push(Frame::Image {
                    dest: dest_url.to_string(),
                    title: title.to_string(),
                    children: Vec::new(),
                    incomplete,
                });
            }
            Tag::DefinitionList => self.push_element("dl", Vec::new()),
            Tag::DefinitionListTitle => self.push_element("dt", Vec::new()),
            Tag::DefinitionListDefinition => self.push_element("dd", Vec::new()),
            Tag::Superscript => self.push_element("sup", Vec::new()),
            Tag::Subscript => self.push_element("sub", Vec::new()),
            Tag::MetadataBlock(_) => {
                self.push_element("div", vec![("class", "markdown-metadata".to_owned())]);
            }
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::FootnoteDefinition => {
                if let Some(number) = self.footnotes.pop() {
                    self.append(RenderNode::element_with(
                        "a",
                        vec![
                            ("href", format!("#fnref-{number}")),
                            ("class", "footnote-backref".to_owned()),
                            ("title", "返回正文".to_owned()),
                        ],
                        vec![RenderNode::Text("↩".to_owned())],
                    ));
                }
                self.pop_into_parent();
                self.pop_into_parent();
                self.pop_into_parent();
            }
            TagEnd::Table => {
                self.table = None;
                self.pop_into_parent();
                self.pop_into_parent();
            }
            TagEnd::TableHead => {
                if let Some(table) = &mut self.table {
                    table.in_head = false;
                }
                self.pop_into_parent();
                self.pop_into_parent();
            }
            TagEnd::Link => {
                self.link_depth = self.link_depth.saturating_sub(1);
                self.pop_into_parent();
            }
            TagEnd::Image => {
                self.image_depth = self.image_depth.saturating_sub(1);
                self.pop_into_parent();
            }
            _ => self.pop_into_parent(),
        }
    }
}

fn is_http_url(href: &str) -> bool {
    let lower = href.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Nested code blocks use their opening source offset as a stable identity
/// while the tail grows. The high bit keeps this namespace distinct from the
/// top-level block-signature keys used by `build_code_block`.
fn nested_code_key(offset: usize) -> u64 {
    0x8000_0000_0000_0000 | offset as u64
}

fn alert_info(kind: pulldown_cmark::BlockQuoteKind) -> (&'static str, &'static str) {
    match kind {
        pulldown_cmark::BlockQuoteKind::Note => ("markdown-alert-note", "注意"),
        pulldown_cmark::BlockQuoteKind::Tip => ("markdown-alert-tip", "提示"),
        pulldown_cmark::BlockQuoteKind::Important => ("markdown-alert-important", "重要"),
        pulldown_cmark::BlockQuoteKind::Warning => ("markdown-alert-warning", "警告"),
        pulldown_cmark::BlockQuoteKind::Caution => ("markdown-alert-caution", "小心"),
    }
}

fn piece_to_node(piece: InlinePiece) -> RenderNode {
    match piece {
        InlinePiece::Text(text) => RenderNode::Text(text),
        InlinePiece::Emphasis(children) => {
            RenderNode::element("em", children.into_iter().map(piece_to_node).collect())
        }
        InlinePiece::Strong(children) => {
            RenderNode::element("strong", children.into_iter().map(piece_to_node).collect())
        }
        InlinePiece::Strikethrough(children) => {
            RenderNode::element("del", children.into_iter().map(piece_to_node).collect())
        }
        InlinePiece::Link { url, label } => {
            let children = label.into_iter().map(piece_to_node).collect::<Vec<_>>();
            match sanitize::safe_link_url(&url) {
                Some(href) => {
                    let mut attrs = vec![("href", href.clone())];
                    if is_http_url(&href) {
                        attrs.push(("target", "_blank".to_owned()));
                        attrs.push(("rel", "noopener noreferrer".to_owned()));
                    }
                    RenderNode::element_with("a", attrs, children)
                }
                None => RenderNode::element("span", children),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::segment;

    fn render(source: &str, final_: bool) -> RenderedDocument {
        let blocks = segment::parse(source, final_);
        build_document(&blocks, &RenderOptions { highlight: false })
    }

    #[test]
    fn renders_basic_blocks() {
        let document = render("# Title\n\nA **bold** and `code`.\n\n- one\n- two\n", true);
        assert_eq!(document.blocks.len(), 3);
        assert_eq!(document.blocks[1].nodes[0].plain_text(), "A bold and code.");
        assert!(matches!(
            document.blocks[1].nodes[0],
            RenderNode::Element { tag: "p", .. }
        ));
    }

    #[test]
    fn footnotes_are_numbered_by_reference_order() {
        let document = render("b[^b] a[^a]\n\n[^a]: A\n\n[^b]: B\n", true);
        let text = document.plain_text();
        assert!(text.contains('1'));
        let all = format!("{:?}", document);
        assert!(all.contains("fn-2"));
        assert!(all.contains("fn-1"));
    }

    #[test]
    fn footnote_definitions_have_backlinks() {
        let document = render("note[^1]\n\n[^1]: body\n", true);
        let debug = format!("{:?}", document);
        assert!(debug.contains("fnref-1"));
        assert!(debug.contains("footnote-backref"));
        assert!(debug.contains('↩'));
    }

    #[test]
    fn table_head_contains_a_row() {
        let document = render("| a | b |\n|---|---|\n| 1 | 2 |\n", true);
        let debug = format!("{:?}", document);
        assert!(debug.contains("tag: \"thead\""));
        assert!(debug.contains("tag: \"tr\""));
        assert!(debug.contains("tag: \"th\""));
    }

    #[test]
    fn raw_html_is_text_not_an_element() {
        let document = render("<script>alert(1)</script>\n", true);
        let all = document.plain_text();
        assert!(all.contains("<script>"));
    }

    #[test]
    fn unsafe_links_become_spans() {
        let document = render("[x](javascript:alert(1))\n", true);
        let debug = format!("{:?}", document);
        assert!(!debug.contains("\"href\""));
        assert!(debug.contains("unsafe-link"));
    }

    #[test]
    fn mermaid_is_only_a_diagram_when_the_fence_closed() {
        let open = render("```mermaid\ngraph TD; A-->B\n", false);
        assert!(matches!(
            open.blocks[0].nodes[0],
            RenderNode::CodeBlock { .. }
        ));
        let closed = render("```mermaid\ngraph TD; A-->B\n```\n", false);
        assert!(matches!(
            closed.blocks[0].nodes[0],
            RenderNode::Diagram { .. }
        ));
        let finished = render("```mermaid\ngraph TD; A-->B\n", true);
        assert!(matches!(
            finished.blocks[0].nodes[0],
            RenderNode::Diagram { .. }
        ));
    }

    fn has_nested_anchor(node: &RenderNode) -> bool {
        match node {
            RenderNode::Element {
                tag: "a", children, ..
            } => children.iter().any(|child| {
                matches!(child, RenderNode::Element { tag: "a", .. }) || has_nested_anchor(child)
            }),
            RenderNode::Element { children, .. } => children.iter().any(has_nested_anchor),
            _ => false,
        }
    }

    #[test]
    fn autolinks_and_url_labels_do_not_nest_anchors() {
        for source in [
            "<https://example.com>",
            "[https://example.com](https://other.example)",
            "[**https://example.com**](https://other.example)",
        ] {
            let document = render(source, true);
            for block in &document.blocks {
                for node in &block.nodes {
                    assert!(!has_nested_anchor(node), "nested anchor for {source:?}");
                }
            }
        }
    }

    #[test]
    fn triple_cjk_emphasis_renders_nested_elements() {
        let document = render("***注意：***中文", true);
        let debug = format!("{:?}", document);
        assert!(debug.contains("tag: \"strong\""));
        assert!(debug.contains("tag: \"em\""));
        assert!(!document.plain_text().contains("***"));
    }

    fn find_code(node: &RenderNode) -> Option<&RenderNode> {
        match node {
            RenderNode::Element { children, .. } => children.iter().find_map(find_code),
            RenderNode::CodeBlock { .. } => Some(node),
            _ => None,
        }
    }

    fn find_diagram(node: &RenderNode) -> Option<&RenderNode> {
        match node {
            RenderNode::Element { children, .. } => children.iter().find_map(find_diagram),
            RenderNode::Diagram { .. } => Some(node),
            _ => None,
        }
    }

    #[test]
    fn nested_code_blocks_honor_fence_state_and_highlight() {
        let source = "> ```rust\n> fn main() {}\n> ```\n";
        let blocks = segment::parse(source, false);
        let document = build_document(&blocks, &RenderOptions { highlight: true });
        let code = document.blocks[0]
            .nodes
            .iter()
            .find_map(find_code)
            .expect("nested code block");
        assert!(matches!(
            code,
            RenderNode::CodeBlock {
                closed: true,
                highlighted: Some(_),
                ..
            }
        ));

        let open = "> ```rust\n> fn main";
        let blocks = segment::parse(open, false);
        let document = build_document(&blocks, &RenderOptions { highlight: true });
        let code = document.blocks[0]
            .nodes
            .iter()
            .find_map(find_code)
            .expect("open nested code block");
        assert!(matches!(
            code,
            RenderNode::CodeBlock {
                closed: false,
                highlighted: None,
                ..
            }
        ));

        let mermaid = "- ```mermaid\n  graph TD; A-->B\n  ```\n";
        let blocks = segment::parse(mermaid, false);
        let document = build_document(&blocks, &RenderOptions { highlight: true });
        assert!(
            document.blocks[0]
                .nodes
                .iter()
                .find_map(find_diagram)
                .is_some(),
            "nested mermaid fence should become a Diagram"
        );
    }

    #[test]
    fn nested_code_keys_are_stable_while_the_tail_grows() {
        let first = "> ```rust\n> fn main";
        let second = "> ```rust\n> fn main() {}";
        let key_of = |source: &str| {
            let blocks = segment::parse(source, false);
            let document = build_document(&blocks, &RenderOptions { highlight: false });
            match document.blocks[0]
                .nodes
                .iter()
                .find_map(find_code)
                .expect("nested code")
            {
                RenderNode::CodeBlock { key, .. } => *key,
                _ => unreachable!(),
            }
        };
        assert_eq!(key_of(first), key_of(second));
    }
}
