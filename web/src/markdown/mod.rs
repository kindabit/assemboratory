//! Streaming Markdown rendering.
//!
//! Pure modules (`document`, `segment`, `heal`, `cjk`, `emoji`, `model`,
//! `sanitize`) are host-testable. `dom`, `math` and `diagram` are the web-sys
//! adapters; `view` integrates with Leptos.

pub mod cjk;
pub mod diagram;
pub mod document;
pub mod dom;
pub mod emoji;
pub mod heal;
pub mod highlight;
pub mod icons;
pub mod math;
pub mod model;
pub mod sanitize;
pub mod segment;
pub mod view;

pub use dom::MarkdownRenderer;
pub use view::MarkdownView;
