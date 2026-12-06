//! DOM mounting and the incremental renderer.
//!
//! The renderer keeps the previous block signatures and only replaces the DOM
//! suffix that actually changed. An open fenced code block is updated with
//! `Text::append_data` so selection and scroll position survive.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::collections::HashMap;

use gloo_timers::future::TimeoutFuture;
use wasm_bindgen::{JsCast, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Document, Element, Node};

use crate::markdown::{
    diagram, document, icons, math,
    model::{self, RenderNode, RenderOptions},
    segment::{self, Block, BlockSig},
};

#[cfg(target_arch = "wasm32")]
use crate::markdown::segment::BlockKind;

#[derive(Clone, Debug)]
struct MountedCode {
    key: u64,
    text: web_sys::Text,
    lang: String,
    code: String,
    open: bool,
}

struct MountedNode {
    node: Node,
    code: Option<MountedCode>,
    children: Vec<MountedNode>,
    _listeners: Vec<Closure<dyn FnMut()>>,
    _key_listeners: Vec<Closure<dyn FnMut(web_sys::KeyboardEvent)>>,
}

struct MountedBlock {
    sig: BlockSig,
    nodes: Vec<MountedNode>,
    /// Render tree of a non-code top-level block, used by the paragraph/code
    /// append fast paths while the block streams.
    rendered: Option<Vec<RenderNode>>,
}

fn first_changed(previous: &[BlockSig], current: &[BlockSig], numbers_changed: bool) -> usize {
    if numbers_changed {
        // Footnote ids are global state, so every definition/reference block
        // may need to be rebuilt.
        0
    } else {
        document::diff_prefix(previous, current)
    }
}

/// Incremental Markdown renderer attached to a container element.
pub struct MarkdownRenderer {
    text: String,
    options: RenderOptions,
    container: Option<Element>,
    mounted: Vec<MountedBlock>,
    footnote_numbers: HashMap<String, usize>,
    finished: bool,
    #[cfg(not(target_arch = "wasm32"))]
    last: Option<crate::markdown::model::RenderedDocument>,
    #[cfg(not(target_arch = "wasm32"))]
    last_rebuilt_blocks: usize,
}

impl Default for MarkdownRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl MarkdownRenderer {
    pub fn new() -> Self {
        Self {
            text: String::new(),
            options: RenderOptions::default(),
            container: None,
            mounted: Vec::new(),
            footnote_numbers: HashMap::new(),
            finished: false,
            #[cfg(not(target_arch = "wasm32"))]
            last: None,
            #[cfg(not(target_arch = "wasm32"))]
            last_rebuilt_blocks: 0,
        }
    }

    #[allow(dead_code)]
    pub fn with_options(options: RenderOptions) -> Self {
        Self {
            options,
            ..Self::new()
        }
    }

    /// Attaches to a container. Calling this repeatedly with the same element
    /// is a no-op.
    pub fn attach(&mut self, container: Element) {
        if self
            .container
            .as_ref()
            .is_some_and(|existing| existing.is_same_node(Some(&container)))
        {
            return;
        }
        container.set_text_content(None);
        self.container = Some(container);
        self.mounted.clear();
        self.footnote_numbers.clear();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.last = None;
            self.last_rebuilt_blocks = 0;
        }
        self.sync(self.finished);
    }

    /// Clears the container and detaches from it.
    pub fn destroy(&mut self) {
        if let Some(container) = &self.container {
            container.set_text_content(None);
        }
        self.container = None;
        self.mounted.clear();
        self.footnote_numbers.clear();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.last = None;
            self.last_rebuilt_blocks = 0;
        }
    }

    /// Clears the buffered text, DOM and mounted blocks.
    pub fn reset(&mut self) {
        self.text.clear();
        self.mounted.clear();
        self.footnote_numbers.clear();
        self.finished = false;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.last = None;
            self.last_rebuilt_blocks = 0;
        }
        if let Some(container) = &self.container {
            container.set_text_content(None);
        }
    }

    pub fn push(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.finished = false;
        self.text.push_str(delta);
        self.sync(false);
    }

    pub fn finish(&mut self) {
        self.finished = true;
        self.sync(true);
        for block in &mut self.mounted {
            block.rendered = None;
        }
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    #[allow(dead_code)]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn last_document(&self) -> Option<&crate::markdown::model::RenderedDocument> {
        self.last.as_ref()
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[allow(dead_code)]
    pub fn last_rebuilt_blocks(&self) -> usize {
        self.last_rebuilt_blocks
    }

    #[allow(dead_code)]
    pub fn plain_text(&self) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.last
                .as_ref()
                .map(crate::markdown::model::RenderedDocument::plain_text)
                .unwrap_or_default()
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.container
                .as_ref()
                .and_then(|container| container.text_content())
                .unwrap_or_default()
        }
    }

    fn sync(&mut self, final_: bool) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let held = document::hold_back(&self.text, final_).to_owned();
            let source = document::heal_source_cow(&held, final_);
            let blocks = segment::parse(&source, final_);
            self.apply_host(&blocks);
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let Some(container) = self.container.clone() else {
                return;
            };
            let Some(document) = container
                .owner_document()
                .or_else(|| web_sys::window().and_then(|window| window.document()))
            else {
                return;
            };
            let held = document::hold_back(&self.text, final_).to_owned();
            let source = document::heal_source_cow(&held, final_);
            let blocks = segment::parse(&source, final_);
            self.apply_wasm(&blocks, &container, &document);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn apply_host(&mut self, blocks: &[Block<'_>]) {
        let mut context = model::RenderContext::new(blocks);
        let numbers_changed = *context.numbers() != self.footnote_numbers;
        let previous: Vec<BlockSig> = self
            .last
            .as_ref()
            .map(|document| document.blocks.iter().map(|block| block.sig).collect())
            .unwrap_or_default();
        let current: Vec<BlockSig> = blocks.iter().map(|block| block.sig).collect();
        let first = first_changed(&previous, &current, numbers_changed);
        if first == current.len()
            && self
                .last
                .as_ref()
                .is_some_and(|document| document.blocks.len() == current.len())
        {
            self.last_rebuilt_blocks = 0;
            self.footnote_numbers = context.numbers().clone();
            return;
        }
        self.last_rebuilt_blocks = blocks.len().saturating_sub(first);
        context.seed_footnote_refs(&blocks[..first.min(blocks.len())]);
        let last = self.last.get_or_insert_with(Default::default);
        last.blocks.truncate(first);
        for block in &blocks[first..] {
            last.blocks.push(model::RenderedBlock {
                kind: block.kind,
                open: block.open,
                key: block.sig.key(),
                sig: block.sig,
                nodes: model::build_block(block, &mut context, &self.options),
            });
        }
        self.footnote_numbers = context.numbers().clone();
    }

    #[cfg(target_arch = "wasm32")]
    fn apply_wasm(&mut self, blocks: &[Block<'_>], container: &Element, document: &Document) {
        let mut context = model::RenderContext::new(blocks);
        let numbers_changed = *context.numbers() != self.footnote_numbers;
        let previous: Vec<BlockSig> = self.mounted.iter().map(|block| block.sig).collect();
        let current: Vec<BlockSig> = blocks.iter().map(|block| block.sig).collect();
        let first = first_changed(&previous, &current, numbers_changed);
        if first == current.len() && self.mounted.len() == current.len() {
            self.footnote_numbers = context.numbers().clone();
            return;
        }
        context.seed_footnote_refs(&blocks[..first.min(blocks.len())]);
        self.footnote_numbers = context.numbers().clone();

        if first + 1 == blocks.len()
            && first + 1 == self.mounted.len()
            && let Some(previous) = self.mounted.get_mut(first)
        {
            let nodes = model::build_block(&blocks[first], &mut context, &self.options);
            if let [
                RenderNode::CodeBlock {
                    lang,
                    code,
                    closed: false,
                    ..
                },
            ] = nodes.as_slice()
                && let [mounted] = previous.nodes.as_mut_slice()
                && let Some(state) = &mut mounted.code
                && state.open
                && state.lang == *lang
                && code.starts_with(&state.code)
            {
                let more = &code[state.code.len()..];
                let _ = state.text.append_data(more);
                state.code = code.clone();
                previous.sig = blocks[first].sig;
                return;
            }
            if let Some((key, suffix)) = previous
                .rendered
                .as_deref()
                .and_then(|previous| code_append_suffix(previous, &nodes))
                && let Some(state) = find_code_state(&mut previous.nodes, key)
            {
                let _ = state.text.append_data(&suffix);
                state.code.push_str(&suffix);
                previous.sig = blocks[first].sig;
                previous.rendered = Some(nodes);
                return;
            }
            if let Some(suffix) = paragraph_append_suffix(previous.rendered.as_deref(), &nodes)
                && let [mounted] = previous.nodes.as_slice()
                && let Some(text) = mounted
                    .node
                    .last_child()
                    .and_then(|node| node.dyn_into::<web_sys::Text>().ok())
            {
                let _ = text.append_data(&suffix);
                previous.sig = blocks[first].sig;
                previous.rendered = Some(nodes);
                return;
            }
        }

        while self.mounted.len() > first {
            let Some(block) = self.mounted.pop() else {
                break;
            };
            for mounted in block.nodes {
                let _ = container.remove_child(&mounted.node);
            }
        }

        for block in &blocks[first..] {
            let nodes = model::build_block(block, &mut context, &self.options);
            let rendered = (!self.finished && block.kind != BlockKind::Code).then(|| nodes.clone());
            let mut mounted_nodes = Vec::with_capacity(nodes.len());
            for node in &nodes {
                let mounted = mount_node(document, node);
                let _ = container.append_child(&mounted.node);
                mounted_nodes.push(mounted);
            }
            self.mounted.push(MountedBlock {
                sig: block.sig,
                nodes: mounted_nodes,
                rendered,
            });
        }
    }
}

/// Returns the newly appended text when two paragraph render trees are
/// identical except for the final text node. This is the common streaming case
/// and lets the DOM layer append one `Text` node instead of rebuilding the
/// paragraph.
fn paragraph_append_suffix(
    previous: Option<&[RenderNode]>,
    current: &[RenderNode],
) -> Option<String> {
    let [
        RenderNode::Element {
            tag: "p",
            attrs: previous_attrs,
            children: previous_children,
        },
    ] = previous?
    else {
        return None;
    };
    let [
        RenderNode::Element {
            tag: "p",
            attrs,
            children,
        },
    ] = current
    else {
        return None;
    };
    if attrs != previous_attrs || children.len() != previous_children.len() {
        return None;
    }
    let (previous_last, previous_prefix) = previous_children.split_last()?;
    let (last, prefix) = children.split_last()?;
    if prefix != previous_prefix {
        return None;
    }
    let (RenderNode::Text(previous_text), RenderNode::Text(text)) = (previous_last, last) else {
        return None;
    };
    if text.len() > previous_text.len() && text.starts_with(previous_text) {
        Some(text[previous_text.len()..].to_owned())
    } else {
        None
    }
}

/// Finds a single nested code block whose source was extended, leaving every
/// other part of the render tree unchanged.
fn code_append_suffix(previous: &[RenderNode], current: &[RenderNode]) -> Option<(u64, String)> {
    if previous.len() != current.len() {
        return None;
    }
    let mut found = None;
    for (previous, current) in previous.iter().zip(current) {
        match (previous, current) {
            (
                RenderNode::CodeBlock {
                    key: previous_key,
                    lang: previous_lang,
                    code: previous_code,
                    closed: false,
                    ..
                },
                RenderNode::CodeBlock {
                    key,
                    lang,
                    code,
                    closed: false,
                    ..
                },
            ) if previous_key == key && previous_lang == lang => {
                if code == previous_code {
                    continue;
                }
                if !code.starts_with(previous_code) || found.is_some() {
                    return None;
                }
                found = Some((*key, code[previous_code.len()..].to_owned()));
            }
            (
                RenderNode::Element {
                    tag: previous_tag,
                    attrs: previous_attrs,
                    children: previous_children,
                },
                RenderNode::Element {
                    tag,
                    attrs,
                    children,
                },
            ) if previous_tag == tag && previous_attrs == attrs => {
                if previous == current {
                    continue;
                }
                let inner = code_append_suffix(previous_children, children)?;
                if found.is_some() {
                    return None;
                }
                found = Some(inner);
            }
            (previous, current) if previous == current => {}
            _ => return None,
        }
    }
    found
}

fn find_code_state(nodes: &mut [MountedNode], key: u64) -> Option<&mut MountedCode> {
    for node in nodes {
        if let Some(code) = node.code.as_mut()
            && code.key == key
            && code.open
        {
            return Some(code);
        }
        if let Some(found) = find_code_state(&mut node.children, key) {
            return Some(found);
        }
    }
    None
}

fn mount_node(document: &Document, node: &RenderNode) -> MountedNode {
    match node {
        RenderNode::Element {
            tag,
            attrs,
            children,
        } => {
            let element = create_element(document, tag);
            for (name, value) in attrs {
                let _ = element.set_attribute(name, value);
            }
            let mut mounted_children = Vec::with_capacity(children.len());
            for child in children {
                let mounted = mount_node(document, child);
                let _ = element.append_child(&mounted.node);
                mounted_children.push(mounted);
            }
            MountedNode {
                node: element.into(),
                code: None,
                children: mounted_children,
                _listeners: Vec::new(),
                _key_listeners: Vec::new(),
            }
        }
        RenderNode::Text(text) => MountedNode {
            node: document.create_text_node(text).into(),
            code: None,
            children: Vec::new(),
            _listeners: Vec::new(),
            _key_listeners: Vec::new(),
        },
        RenderNode::RawHtml(html) => {
            let element = create_element(document, "div");
            let _ = element.set_attribute("class", "markdown-raw-html");
            element.set_inner_html(html);
            MountedNode {
                node: element.into(),
                code: None,
                children: Vec::new(),
                _listeners: Vec::new(),
                _key_listeners: Vec::new(),
            }
        }
        RenderNode::Math { tex, display } => {
            let element = create_element(document, if *display { "div" } else { "span" });
            let class = if *display {
                "math math-display"
            } else {
                "math math-inline"
            };
            let _ = element.set_attribute("class", class);
            match math::render(tex, *display) {
                Some(html) => {
                    element.set_inner_html(&html);
                }
                None => {
                    let code = create_element(document, "code");
                    let _ = code.set_attribute("class", "math-fallback");
                    code.set_text_content(Some(tex));
                    let _ = element.append_child(&code);
                }
            }
            MountedNode {
                node: element.into(),
                code: None,
                children: Vec::new(),
                _listeners: Vec::new(),
                _key_listeners: Vec::new(),
            }
        }
        RenderNode::Diagram { source, .. } => {
            let element = create_element(document, "div");
            let _ = element.set_attribute("class", "diagram");
            let _ = element.set_attribute("role", "button");
            let _ = element.set_attribute("tabindex", "0");
            let _ = element.set_attribute("aria-haspopup", "dialog");
            let _ = element.set_attribute("aria-label", "查看图表大图");
            let _ = element.set_attribute("title", "点击查看大图");
            let loading = create_element(document, "div");
            let _ = loading.set_attribute("class", "diagram-loading");
            loading.set_text_content(Some("正在渲染图表…"));
            let _ = element.append_child(&loading);
            let node: Node = element.clone().into();
            let (listeners, key_listeners) = attach_diagram_preview(&element, source.clone());
            let connected = node.clone();
            let source = source.clone();
            let document = document.clone();
            spawn_local(async move {
                match diagram::render_svg(&source).await {
                    Ok(svg) => {
                        if connected.is_connected() {
                            let _ = element.set_attribute("class", "diagram diagram-ready");
                            element.set_inner_html(&svg);
                        }
                    }
                    Err(error) => {
                        if connected.is_connected() {
                            let _ = element.remove_attribute("role");
                            let _ = element.remove_attribute("tabindex");
                            let _ = element.remove_attribute("aria-haspopup");
                            let _ = element.remove_attribute("aria-label");
                            let _ = element.remove_attribute("title");
                            element.set_inner_html("");
                            let message = create_element(&document, "div");
                            let _ = message.set_attribute("class", "diagram-error");
                            message.set_text_content(Some(&format!("图表渲染失败：{error}")));
                            let _ = element.append_child(&message);
                            let pre = create_element(&document, "pre");
                            let _ = pre.set_attribute("class", "code-block-pre");
                            let code = create_element(&document, "code");
                            let _ = code.set_attribute("class", "language-mermaid");
                            code.set_text_content(Some(&source));
                            let _ = pre.append_child(&code);
                            let _ = element.append_child(&pre);
                        }
                    }
                }
            });
            MountedNode {
                node,
                code: None,
                children: Vec::new(),
                _listeners: listeners,
                _key_listeners: key_listeners,
            }
        }
        RenderNode::CodeBlock {
            lang,
            code,
            closed,
            highlighted,
            key,
        } => mount_code_block(document, lang, code, *closed, highlighted.as_deref(), *key),
    }
}

fn mount_code_block(
    document: &Document,
    lang: &str,
    code: &str,
    closed: bool,
    highlighted: Option<&str>,
    key: u64,
) -> MountedNode {
    let wrapper = create_element(document, "div");
    let _ = wrapper.set_attribute("class", "code-block");

    let header = create_element(document, "div");
    let _ = header.set_attribute("class", "code-block-header");
    let label = create_element(document, "span");
    let _ = label.set_attribute("class", "code-lang");
    label.set_text_content(Some(if lang.is_empty() { "text" } else { lang }));
    let _ = header.append_child(&label);
    let copy = create_element(document, "button");
    let _ = copy.set_attribute("class", "code-copy");
    let _ = copy.set_attribute("type", "button");
    let _ = copy.set_attribute("title", "复制代码");
    let icon = icons::create_svg(document, icons::COPY);
    let _ = copy.append_child(&icon);
    let label = create_element(document, "span");
    let _ = label.set_attribute("class", "code-copy-label");
    label.set_text_content(Some("复制"));
    let _ = copy.append_child(&label);
    let _ = header.append_child(&copy);
    let _ = wrapper.append_child(&header);

    let pre = create_element(document, "pre");
    let _ = pre.set_attribute("class", "code-block-pre");
    let code_element = create_element(document, "code");
    if !lang.is_empty() {
        let _ = code_element.set_attribute("class", &format!("language-{lang}"));
    }
    let mut text_node = None;
    if let Some(html) = highlighted {
        code_element.set_inner_html(html);
    } else {
        let text = document.create_text_node(code);
        let _ = code_element.append_child(&text);
        text_node = Some(text);
    }
    let _ = pre.append_child(&code_element);
    let _ = wrapper.append_child(&pre);

    let listeners = vec![attach_copy_handler(&copy, &code_element)];
    let code = text_node.map(|text| MountedCode {
        key,
        text,
        lang: lang.to_owned(),
        code: code.to_owned(),
        open: !closed,
    });
    MountedNode {
        node: wrapper.into(),
        code,
        children: Vec::new(),
        _listeners: listeners,
        _key_listeners: Vec::new(),
    }
}

fn attach_diagram_preview(
    element: &Element,
    source: String,
) -> (
    Vec<Closure<dyn FnMut()>>,
    Vec<Closure<dyn FnMut(web_sys::KeyboardEvent)>>,
) {
    let mut listeners = Vec::with_capacity(1);
    let mut key_listeners = Vec::with_capacity(1);

    let click_element = element.clone();
    let click_source = source.clone();
    let click = Closure::<dyn FnMut()>::new(move || {
        // Selecting text inside a diagram should not open the preview.
        if has_text_selection() {
            return;
        }
        open_diagram_preview(&click_element, &click_source);
    });
    let _ = element.add_event_listener_with_callback("click", click.as_ref().unchecked_ref());
    listeners.push(click);

    let key_element = element.clone();
    let key =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |event: web_sys::KeyboardEvent| {
            if matches!(event.key().as_str(), "Enter" | " ") {
                event.prevent_default();
                open_diagram_preview(&key_element, &source);
            }
        });
    let _ = element.add_event_listener_with_callback("keydown", key.as_ref().unchecked_ref());
    key_listeners.push(key);

    (listeners, key_listeners)
}

fn has_text_selection() -> bool {
    web_sys::window()
        .and_then(|window| window.get_selection().ok().flatten())
        .is_some_and(|selection| !selection.is_collapsed())
}

fn open_diagram_preview(element: &Element, source: &str) {
    let Ok(Some(svg)) = element.query_selector("svg") else {
        return;
    };
    let natural_width = svg_natural_width(&svg);
    let svg = svg.outer_html();
    if svg.is_empty() {
        return;
    }
    diagram::request_preview(svg, source.to_owned(), natural_width);
}

fn svg_natural_width(svg: &Element) -> f64 {
    svg.get_attribute("viewBox")
        .map_or(0.0, |view_box| parse_view_box_width(&view_box))
}

fn parse_view_box_width(view_box: &str) -> f64 {
    let values = view_box
        .split(|character: char| character.is_ascii_whitespace() || character == ',')
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<f64>().ok())
        .collect::<Vec<_>>();
    match values.as_slice() {
        [_, _, width, _] if width.is_finite() && *width > 0.0 => *width,
        _ => 0.0,
    }
}

fn attach_copy_handler(button: &Element, code_element: &Element) -> Closure<dyn FnMut()> {
    let code_element = code_element.clone();
    let button = button.clone();
    let listener_button = button.clone();
    let closure = Closure::<dyn FnMut()>::new(move || {
        let code = code_element.text_content().unwrap_or_default();
        let button = listener_button.clone();
        spawn_local(async move {
            let copied = copy_text(&code).await;
            set_copy_label(&button, if copied { "已复制" } else { "复制失败" });
            if copied {
                set_copy_icon(&button, icons::CHECK);
            }
            TimeoutFuture::new(1200).await;
            set_copy_label(&button, "复制");
            set_copy_icon(&button, icons::COPY);
        });
    });
    let _ = button.add_event_listener_with_callback("click", closure.as_ref().unchecked_ref());
    // The caller stores the closure in the mounted node; dropping the node
    // drops the listener with it.
    closure
}

fn set_copy_label(button: &Element, text: &str) {
    if let Ok(Some(label)) = button.query_selector(".code-copy-label") {
        label.set_text_content(Some(text));
    }
}

fn set_copy_icon(button: &Element, icon: icondata::Icon) {
    if let Ok(Some(svg)) = button.query_selector("svg")
        && let Some(svg) = svg.dyn_ref::<Element>()
    {
        svg.set_inner_html(icon.data);
    }
}

async fn copy_text(text: &str) -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let navigator = window.navigator();
    let Ok(clipboard) =
        js_sys::Reflect::get(&navigator, &wasm_bindgen::JsValue::from_str("clipboard"))
    else {
        return false;
    };
    if clipboard.is_undefined() || clipboard.is_null() {
        return false;
    }
    let Ok(clipboard) = clipboard.dyn_into::<web_sys::Clipboard>() else {
        return false;
    };
    let promise = clipboard.write_text(text);
    JsFuture::from(promise).await.is_ok()
}

fn create_element(document: &Document, tag: &str) -> Element {
    match document.create_element(tag) {
        Ok(element) => element,
        Err(_) => document
            .create_element("span")
            .unwrap_or_else(|_| unreachable!("document cannot create span")),
    }
}

/// A no-op mount used by host-side tests that want to exercise the generic
/// mounting contract.
#[allow(dead_code)]
pub trait Mount {
    type Handle;
    fn mount(&mut self, node: &RenderNode) -> Self::Handle;
    fn unmount(&mut self, handle: Self::Handle);
    fn append_code_text(&mut self, handle: &Self::Handle, more: &str) -> bool;
}

/// Collects rendered nodes for tests. It intentionally does not touch the DOM.
#[allow(dead_code)]
pub struct CollectMount {
    pub nodes: Vec<RenderNode>,
}

impl Mount for CollectMount {
    type Handle = usize;

    fn mount(&mut self, node: &RenderNode) -> Self::Handle {
        let handle = self.nodes.len();
        self.nodes.push(node.clone());
        handle
    }

    fn unmount(&mut self, handle: Self::Handle) {
        self.nodes.remove(handle);
    }

    fn append_code_text(&mut self, handle: &Self::Handle, more: &str) -> bool {
        match self.nodes.get_mut(*handle) {
            Some(RenderNode::CodeBlock { code, .. }) => {
                code.push_str(more);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_mount_tracks_nodes() {
        let mut mount = CollectMount { nodes: Vec::new() };
        let handle = mount.mount(&RenderNode::Text("x".to_owned()));
        assert_eq!(mount.nodes.len(), 1);
        mount.unmount(handle);
        assert!(mount.nodes.is_empty());
    }

    #[test]
    fn collect_mount_appends_code_text() {
        let mut mount = CollectMount { nodes: Vec::new() };
        let handle = mount.mount(&RenderNode::CodeBlock {
            lang: "rust".to_owned(),
            code: "fn ".to_owned(),
            closed: false,
            highlighted: None,
            key: 0,
        });
        assert!(mount.append_code_text(&handle, "main() {}"));
        assert!(matches!(
            &mount.nodes[0],
            RenderNode::CodeBlock { code, .. } if code == "fn main() {}"
        ));
    }

    #[test]
    fn view_box_width_parser_handles_units_separators_and_invalid_values() {
        for (value, expected) in [
            ("0 0 800 600", 800.0),
            ("0,0,640,480", 640.0),
            (" 0 0 1024 768 ", 1024.0),
            ("0 0 1e3 10", 1000.0),
            ("0 0 -1 10", 0.0),
            ("0 0 0 10", 0.0),
            ("0 0 NaN 10", 0.0),
            ("0 0 1e999 10", 0.0),
            ("0 0 1 2 3", 0.0),
            ("", 0.0),
        ] {
            assert_eq!(parse_view_box_width(value), expected, "{value:?}");
        }
    }

    #[test]
    fn paragraph_append_suffix_only_accepts_a_text_tail_extension() {
        let previous = vec![RenderNode::element_with(
            "p",
            Vec::new(),
            vec![
                RenderNode::element("strong", vec![RenderNode::Text("a".to_owned())]),
                RenderNode::Text("hello".to_owned()),
            ],
        )];
        let appended = vec![RenderNode::element_with(
            "p",
            Vec::new(),
            vec![
                RenderNode::element("strong", vec![RenderNode::Text("a".to_owned())]),
                RenderNode::Text("hello world".to_owned()),
            ],
        )];
        assert_eq!(
            paragraph_append_suffix(Some(&previous), &appended).as_deref(),
            Some(" world")
        );

        let replaced = vec![RenderNode::element_with(
            "p",
            Vec::new(),
            vec![
                RenderNode::element("strong", vec![RenderNode::Text("b".to_owned())]),
                RenderNode::Text("hello world".to_owned()),
            ],
        )];
        assert!(paragraph_append_suffix(Some(&previous), &replaced).is_none());
        assert!(paragraph_append_suffix(Some(&previous), &previous).is_none());
    }

    #[test]
    fn code_append_suffix_finds_a_nested_open_code_block() {
        let previous = vec![RenderNode::element(
            "blockquote",
            vec![
                RenderNode::element("p", vec![RenderNode::Text("quote".to_owned())]),
                RenderNode::CodeBlock {
                    lang: "rust".to_owned(),
                    code: "fn main".to_owned(),
                    closed: false,
                    highlighted: None,
                    key: 7,
                },
            ],
        )];
        let current = vec![RenderNode::element(
            "blockquote",
            vec![
                RenderNode::element("p", vec![RenderNode::Text("quote".to_owned())]),
                RenderNode::CodeBlock {
                    lang: "rust".to_owned(),
                    code: "fn main() {}".to_owned(),
                    closed: false,
                    highlighted: None,
                    key: 7,
                },
            ],
        )];
        assert_eq!(
            code_append_suffix(&previous, &current),
            Some((7, "() {}".to_owned()))
        );

        let changed_prose = vec![RenderNode::element(
            "blockquote",
            vec![
                RenderNode::element("p", vec![RenderNode::Text("changed".to_owned())]),
                RenderNode::CodeBlock {
                    lang: "rust".to_owned(),
                    code: "fn main() {}".to_owned(),
                    closed: false,
                    highlighted: None,
                    key: 7,
                },
            ],
        )];
        assert!(code_append_suffix(&previous, &changed_prose).is_none());

        let two_blocks = |first: &str, second: &str| {
            vec![RenderNode::element(
                "blockquote",
                vec![
                    RenderNode::CodeBlock {
                        lang: "rust".to_owned(),
                        code: first.to_owned(),
                        closed: false,
                        highlighted: None,
                        key: 1,
                    },
                    RenderNode::CodeBlock {
                        lang: "rust".to_owned(),
                        code: second.to_owned(),
                        closed: false,
                        highlighted: None,
                        key: 2,
                    },
                ],
            )]
        };
        assert!(code_append_suffix(&two_blocks("a", "b"), &two_blocks("a!", "b!")).is_none());
        let closed = vec![RenderNode::element(
            "blockquote",
            vec![
                RenderNode::element("p", vec![RenderNode::Text("quote".to_owned())]),
                RenderNode::CodeBlock {
                    lang: "rust".to_owned(),
                    code: "fn main() {}".to_owned(),
                    closed: true,
                    highlighted: None,
                    key: 7,
                },
            ],
        )];
        assert!(code_append_suffix(&previous, &closed).is_none());
    }

    #[test]
    fn renderer_starts_empty() {
        let renderer = MarkdownRenderer::new();
        assert!(renderer.is_empty());
    }

    #[test]
    fn incremental_rebuild_count_only_covers_the_changed_suffix() {
        let mut renderer = MarkdownRenderer::with_options(RenderOptions { highlight: false });
        renderer.push("a\n\nb\n\nc");
        assert_eq!(renderer.last_rebuilt_blocks(), 3);
        renderer.push(" grows");
        assert_eq!(renderer.last_rebuilt_blocks(), 1);
        renderer.push("!");
        assert_eq!(renderer.last_rebuilt_blocks(), 1);
        renderer.reset();
        assert_eq!(renderer.last_rebuilt_blocks(), 0);
    }

    #[test]
    fn finish_keeps_unclosed_markers_literal() {
        let mut renderer = MarkdownRenderer::with_options(RenderOptions { highlight: false });
        renderer.push("**partial \"\"");
        renderer.finish();
        let text = renderer
            .last_document()
            .map(|document| document.plain_text())
            .unwrap_or_default();
        assert_eq!(text, "**partial \"\"");
        renderer.reset();
        assert!(renderer.last_document().is_none());
    }

    fn assert_incremental_matches(text: &str) {
        let mut renderer = MarkdownRenderer::with_options(RenderOptions { highlight: false });
        let mut buffer = String::new();
        for character in text.chars() {
            buffer.push(character);
            let mut encoded = [0u8; 4];
            renderer.push(character.encode_utf8(&mut encoded));
            let expected =
                document::render_document(&buffer, false, &RenderOptions { highlight: false });
            assert_eq!(
                renderer.last_document(),
                Some(&expected),
                "incremental state diverged at prefix {buffer:?}"
            );
        }
        renderer.finish();
        let expected = document::render_document(text, true, &RenderOptions { highlight: false });
        assert_eq!(
            renderer.last_document(),
            Some(&expected),
            "final incremental state diverged for {text:?}"
        );
    }

    #[test]
    fn host_incremental_state_matches_stateless_rendering() {
        for text in [
            "# Title\n\nA **bold** paragraph with `code`.\n\n- one\n- two\n",
            "***注意：***中文\n\n[https://example.com](https://other.example)\n",
            "> [!WARNING]\n> careful\n\n```rust\nfn main() {}\n```\n",
            "> ```rust\n> fn main() {}\n> ```\n",
            "- one\n\n  - ```mermaid\n    graph TD; A-->B\n    ```\n",
            "| a | b |\n|---|---|\n| 1 | 2 |\n\nfootnote[^1]\n\n[^1]: note\n",
            "hello*world and 2**3 and M*A*S*H\n",
        ] {
            assert_incremental_matches(text);
        }
    }

    #[test]
    fn host_chunking_does_not_change_the_final_tree() {
        for text in [
            "# Title\n\nA **bold** paragraph with `code`.\n\n- one\n- two\n",
            "***注意：***中文\n\n[https://example.com](https://other.example)\n",
            "| a | b |\n|---|---|\n| 1 | 2 |\n\nfootnote[^1]\n\n[^1]: note\n",
        ] {
            let expected =
                document::render_document(text, true, &RenderOptions { highlight: false });
            for chunk_size in [1, 2, 3, 7, 16] {
                let mut renderer =
                    MarkdownRenderer::with_options(RenderOptions { highlight: false });
                let mut buffer = String::new();
                let mut chunk = String::new();
                for character in text.chars() {
                    buffer.push(character);
                    chunk.push(character);
                    if buffer.len() % chunk_size == 0 {
                        renderer.push(&chunk);
                        chunk.clear();
                    }
                }
                renderer.push(&chunk);
                renderer.finish();
                assert_eq!(
                    renderer.last_document(),
                    Some(&expected),
                    "chunk size {chunk_size} diverged for {text:?}"
                );
            }
        }
    }

    #[test]
    fn footnote_renumbering_invalidates_earlier_definition_blocks() {
        let steps = [
            "[^a]: A\n\n[^b]: B\n\ntext",
            "[^a]: A\n\n[^b]: B\n\ntext[^b]",
            "[^a]: A\n\n[^b]: B\n\ntext[^a]",
            "[^a]: A\n\n[^b]: B\n\ntext[^a] and [^b]",
        ];
        let mut renderer = MarkdownRenderer::with_options(RenderOptions { highlight: false });
        let mut buffer = String::new();
        for step in steps {
            let delta = &step[buffer.len()..];
            buffer.push_str(delta);
            renderer.push(delta);
            let expected =
                document::render_document(&buffer, false, &RenderOptions { highlight: false });
            assert_eq!(
                renderer.last_document(),
                Some(&expected),
                "footnote definitions kept stale ids for {buffer:?}"
            );
        }
    }

    fn next_random(seed: &mut u64) -> usize {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (*seed >> 33) as usize
    }

    #[test]
    fn random_incremental_prefixes_match_stateless() {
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
            let mut renderer = MarkdownRenderer::with_options(RenderOptions { highlight: false });
            let mut buffer = String::new();
            for character in document.chars() {
                buffer.push(character);
                let mut encoded = [0u8; 4];
                renderer.push(character.encode_utf8(&mut encoded));
                let expected =
                    document::render_document(&buffer, false, &RenderOptions { highlight: false });
                assert_eq!(
                    renderer.last_document(),
                    Some(&expected),
                    "random incremental state diverged for {buffer:?}\nfull: {document:?}"
                );
            }
            renderer.finish();
            let expected =
                document::render_document(&document, true, &RenderOptions { highlight: false });
            assert_eq!(
                renderer.last_document(),
                Some(&expected),
                "random final state diverged for {document:?}"
            );
        }
    }
}
