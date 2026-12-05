//! Leptos wrapper for historical messages.

use std::{cell::RefCell, rc::Rc};

use leptos::{html, prelude::*};

use crate::markdown::dom::MarkdownRenderer;

/// Renders a finished Markdown message into a detached DOM container.
///
/// The message list is keyed by message id, so each card is created once and
/// this component renders once. Live messages use `MarkdownRenderer` directly
/// through the shared 30fps scheduler instead.
#[component]
pub fn MarkdownView(text: String) -> impl IntoView {
    let container = NodeRef::<html::Div>::new();
    let renderer = Rc::new(RefCell::new(MarkdownRenderer::new()));
    {
        let renderer = renderer.clone();
        Effect::new(move |_| {
            let Some(node) = container.get() else {
                return;
            };
            let mut renderer = renderer.borrow_mut();
            renderer.attach(node.into());
            renderer.reset();
            renderer.push(&text);
            renderer.finish();
        });
    }
    view! { <div class="markdown-body" node_ref=container></div> }
}
