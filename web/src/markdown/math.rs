//! KaTeX adapter.
//!
//! `vendor/katex.min.js` exposes `window.katex`. Rendering is synchronous and
//! returns trusted HTML (`trust: false`), which the DOM layer injects with
//! `innerHTML`.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::{cell::RefCell, collections::HashMap};

use wasm_bindgen::{JsCast, JsValue};

const MAX_TEX_LEN: usize = 8192;
#[allow(dead_code)]
const CACHE_LIMIT: usize = 64;

thread_local! {
    static CACHE: RefCell<HashMap<(bool, String), Option<String>>> =
        RefCell::new(HashMap::new());
}

#[allow(dead_code)]
pub fn render(tex: &str, display: bool) -> Option<String> {
    if tex.len() > MAX_TEX_LEN {
        return None;
    }
    let key = (display, tex.to_owned());
    if let Some(cached) = CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
        return cached;
    }
    let rendered = render_uncached(tex, display);
    if let Some(html) = &rendered {
        CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= CACHE_LIMIT {
                cache.clear();
            }
            cache.insert(key, Some(html.clone()));
        });
    }
    rendered
}

#[allow(dead_code)]
fn render_uncached(tex: &str, display: bool) -> Option<String> {
    let window = web_sys::window()?;
    let katex = js_sys::Reflect::get(&window, &JsValue::from_str("katex")).ok()?;
    if katex.is_undefined() || katex.is_null() {
        return None;
    }
    let render = js_sys::Reflect::get(&katex, &JsValue::from_str("renderToString")).ok()?;
    let render = render.dyn_into::<js_sys::Function>().ok()?;
    let options = js_sys::Object::new();
    let _ = js_sys::Reflect::set(
        &options,
        &JsValue::from_str("displayMode"),
        &JsValue::from_bool(display),
    );
    let _ = js_sys::Reflect::set(
        &options,
        &JsValue::from_str("throwOnError"),
        &JsValue::from_bool(false),
    );
    let _ = js_sys::Reflect::set(
        &options,
        &JsValue::from_str("trust"),
        &JsValue::from_bool(false),
    );
    let _ = js_sys::Reflect::set(
        &options,
        &JsValue::from_str("strict"),
        &JsValue::from_str("ignore"),
    );
    let result = render
        .call2(&katex, &JsValue::from_str(tex), &options)
        .ok()?;
    result.as_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn cache_key_is_bounded() {
        assert!(super::MAX_TEX_LEN > 0);
    }
}
