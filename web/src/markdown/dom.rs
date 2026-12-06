//! DOM mounting and the incremental renderer.
//!
//! The renderer keeps the previous block signatures and only replaces the DOM
//! suffix that actually changed. An open fenced code block is updated with
//! `Text::append_data` so selection and scroll position survive.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use gloo_timers::future::TimeoutFuture;
use wasm_bindgen::{JsCast, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Document, Element, Node};

use crate::markdown::{
    diagram, document, icons, math,
    model::{RenderNode, RenderOptions},
    segment::BlockSig,
};

#[cfg(target_arch = "wasm32")]
use crate::markdown::{model, segment};

#[derive(Clone, Debug)]
struct MountedCode {
    text: web_sys::Text,
    lang: String,
    code: String,
    open: bool,
}

struct MountedNode {
    node: Node,
    code: Option<MountedCode>,
    _listeners: Vec<Closure<dyn FnMut()>>,
    _key_listeners: Vec<Closure<dyn FnMut(web_sys::KeyboardEvent)>>,
}

struct MountedBlock {
    sig: BlockSig,
    nodes: Vec<MountedNode>,
}

/// Incremental Markdown renderer attached to a container element.
pub struct MarkdownRenderer {
    text: String,
    options: RenderOptions,
    container: Option<Element>,
    mounted: Vec<MountedBlock>,
    #[cfg(not(target_arch = "wasm32"))]
    last: Option<crate::markdown::model::RenderedDocument>,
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
            #[cfg(not(target_arch = "wasm32"))]
            last: None,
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
        self.sync(false);
    }

    /// Clears the container and detaches from it.
    pub fn destroy(&mut self) {
        if let Some(container) = &self.container {
            container.set_text_content(None);
        }
        self.container = None;
        self.mounted.clear();
    }

    /// Clears the buffered text, DOM and mounted blocks.
    pub fn reset(&mut self) {
        self.text.clear();
        self.mounted.clear();
        if let Some(container) = &self.container {
            container.set_text_content(None);
        }
    }

    pub fn push(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.text.push_str(delta);
        self.sync(false);
    }

    pub fn finish(&mut self) {
        self.sync(true);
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
            let rendered = document::render_document(&self.text, final_, &self.options);
            let _ = final_;
            self.last = Some(rendered);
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
            let held = document::hold_back(&self.text, final_);
            let source = document::heal_source(held, final_);
            let blocks = segment::parse(&source, final_);
            let previous: Vec<BlockSig> = self.mounted.iter().map(|block| block.sig).collect();
            let current: Vec<BlockSig> = blocks.iter().map(|block| block.sig).collect();
            let first = document::diff_prefix(&previous, &current);
            if first == current.len() && self.mounted.len() == current.len() {
                return;
            }
            let mut context = model::RenderContext::new(&blocks);
            context.seed_footnote_refs(&blocks[..first.min(blocks.len())]);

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
                let mut mounted_nodes = Vec::with_capacity(nodes.len());
                for node in &nodes {
                    let mounted = mount_node(&document, node);
                    let _ = container.append_child(&mounted.node);
                    mounted_nodes.push(mounted);
                }
                self.mounted.push(MountedBlock {
                    sig: block.sig,
                    nodes: mounted_nodes,
                });
            }
        }
    }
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
            for child in children {
                let mounted = mount_node(document, child);
                let _ = element.append_child(&mounted.node);
            }
            MountedNode {
                node: element.into(),
                code: None,
                _listeners: Vec::new(),
                _key_listeners: Vec::new(),
            }
        }
        RenderNode::Text(text) => MountedNode {
            node: document.create_text_node(text).into(),
            code: None,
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
                _listeners: listeners,
                _key_listeners: key_listeners,
            }
        }
        RenderNode::CodeBlock {
            lang,
            code,
            closed,
            highlighted,
            ..
        } => mount_code_block(document, lang, code, *closed, highlighted.as_deref()),
    }
}

fn mount_code_block(
    document: &Document,
    lang: &str,
    code: &str,
    closed: bool,
    highlighted: Option<&str>,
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
        text,
        lang: lang.to_owned(),
        code: code.to_owned(),
        open: !closed,
    });
    MountedNode {
        node: wrapper.into(),
        code,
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
    let Some(view_box) = svg.get_attribute("viewBox") else {
        return 0.0;
    };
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
    fn renderer_starts_empty() {
        let renderer = MarkdownRenderer::new();
        assert!(renderer.is_empty());
    }
}
