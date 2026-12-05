mod api;
mod app;
mod attachments;
mod components;
mod conversation;
mod markdown;
mod models;
mod settings;

use app::App;
use leptos::prelude::*;

fn main() {
    console_error_panic_hook::set_once();
    if let Some(document) = web_sys::window().and_then(|window| window.document())
        && let Some(root) = document.document_element()
    {
        let _ = root.class_list().remove_1("wasm-loading");
    }
    mount_to_body(App);
}
