//! Lazy mermaid.js loader and renderer.
//!
//! `web/vendor/mermaid.min.js` is copied by Trunk but not loaded until the
//! first closed `mermaid` fence appears.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use gloo_timers::future::TimeoutFuture;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::markdown::sanitize;

static RENDER_SEQUENCE: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static INITIALIZED: Cell<bool> = const { Cell::new(false) };
    static PREVIEW_HANDLER: RefCell<Option<Rc<dyn Fn(String, String, f64)>>> = const { RefCell::new(None) };
}

/// Registers how a rendered diagram should be shown in the app's preview
/// dialog. The arguments are the sanitized SVG markup, the original Mermaid
/// source and the natural width from the SVG `viewBox` (zero when unknown).
pub fn set_preview_handler(handler: Rc<dyn Fn(String, String, f64)>) {
    PREVIEW_HANDLER.with(|slot| *slot.borrow_mut() = Some(handler));
}

pub(crate) fn request_preview(svg: String, source: String, natural_width: f64) {
    let handler = PREVIEW_HANDLER.with(|slot| slot.borrow().clone());
    if let Some(handler) = handler {
        handler(svg, source, natural_width);
    }
}

fn global() -> Option<JsValue> {
    let window = web_sys::window()?;
    let value = js_sys::Reflect::get(&window, &JsValue::from_str("mermaid")).ok()?;
    (!value.is_undefined() && !value.is_null()).then_some(value)
}

async fn load() -> Result<JsValue, String> {
    if let Some(value) = global() {
        return Ok(value);
    }
    let window = web_sys::window().ok_or_else(|| "no window".to_owned())?;
    let document = window.document().ok_or_else(|| "no document".to_owned())?;
    if document.get_element_by_id("mermaid-loader").is_none() {
        let script = document
            .create_element("script")
            .map_err(|error| format!("{error:?}"))?
            .dyn_into::<web_sys::HtmlScriptElement>()
            .map_err(|_| "script element".to_owned())?;
        script.set_id("mermaid-loader");
        script.set_src("/mermaid.min.js");
        script.set_async(true);
        let head = document
            .head()
            .ok_or_else(|| "no document head".to_owned())?;
        head.append_child(&script)
            .map_err(|error| format!("{error:?}"))?;
    }
    for _ in 0..120 {
        if let Some(value) = global() {
            return Ok(value);
        }
        TimeoutFuture::new(50).await;
    }
    Err("mermaid.js 加载超时".to_owned())
}

fn initialize(mermaid: &JsValue) {
    if INITIALIZED.with(Cell::get) {
        return;
    }
    let Ok(initialize) = js_sys::Reflect::get(mermaid, &JsValue::from_str("initialize"))
        .and_then(|value| value.dyn_into::<js_sys::Function>())
    else {
        return;
    };
    let config = js_sys::Object::new();
    for (key, value) in [
        ("startOnLoad", JsValue::from_bool(false)),
        ("securityLevel", JsValue::from_str("strict")),
        ("theme", JsValue::from_str("base")),
        (
            "fontFamily",
            JsValue::from_str(
                "Inter, \"Segoe UI\", \"PingFang SC\", \"Microsoft YaHei\", system-ui, sans-serif",
            ),
        ),
        ("suppressErrorRendering", JsValue::from_bool(true)),
    ] {
        set(&config, key, value);
    }

    let variables = js_sys::Object::new();
    for (key, value) in [
        ("background", "#fbfbf8"),
        ("primaryColor", "#f7e8e0"),
        ("primaryTextColor", "#3e433a"),
        ("primaryBorderColor", "#d9aa95"),
        ("secondaryColor", "#eef4e8"),
        ("secondaryTextColor", "#4f6b3c"),
        ("secondaryBorderColor", "#b9cfae"),
        ("tertiaryColor", "#f0f1eb"),
        ("tertiaryTextColor", "#5d6257"),
        ("tertiaryBorderColor", "#d8dacf"),
        ("mainBkg", "#fbfbf8"),
        ("nodeBkg", "#f7f3ec"),
        ("nodeBorder", "#d9aa95"),
        ("nodeTextColor", "#3e433a"),
        ("lineColor", "#b7b1a7"),
        ("textColor", "#3e433a"),
        ("titleColor", "#3e433a"),
        ("edgeLabelBackground", "#fbfbf8"),
        ("clusterBkg", "#f6f5f1"),
        ("clusterBorder", "#e0ded7"),
        (
            "fontFamily",
            "Inter, \"Segoe UI\", \"PingFang SC\", \"Microsoft YaHei\", system-ui, sans-serif",
        ),
        ("fontSize", "14px"),
        (
            "dropShadow",
            "drop-shadow(0 1px 2px rgba(60, 60, 50, 0.12))",
        ),
        // gitGraph: one muted color per branch.
        ("git0", "#b85f3f"),
        ("git1", "#4f8f72"),
        ("git2", "#5f7f9a"),
        ("git3", "#a9823f"),
        ("git4", "#7d6593"),
        ("git5", "#a35b55"),
        ("git6", "#7c8176"),
        ("git7", "#4f5b64"),
        ("gitBranchLabel0", "#fffaf7"),
        ("gitBranchLabel1", "#fffaf7"),
        ("gitBranchLabel2", "#fffaf7"),
        ("gitBranchLabel3", "#fffaf7"),
        ("gitBranchLabel4", "#fffaf7"),
        ("gitBranchLabel5", "#fffaf7"),
        ("gitBranchLabel6", "#fffaf7"),
        ("gitBranchLabel7", "#fffaf7"),
        ("gitInv0", "#e0a184"),
        ("gitInv1", "#a8cbb9"),
        ("gitInv2", "#b4c4d2"),
        ("gitInv3", "#d8c293"),
        ("gitInv4", "#c0b0d0"),
        ("gitInv5", "#d3a7a2"),
        ("gitInv6", "#c2c6bf"),
        ("gitInv7", "#a8b2b9"),
        ("commitLabelColor", "#3e433a"),
        ("commitLabelBackground", "#f1f2ec"),
        ("tagLabelColor", "#7f412b"),
        ("tagLabelBackground", "#f7e8e0"),
        ("tagLabelBorder", "#d9aa95"),
        // Mindmap: root uses git0/cScale0, depths use cScale1..cScale11.
        ("cScale0", "#b85f3f"),
        ("cScale1", "#f7e8e0"),
        ("cScale2", "#eef4e8"),
        ("cScale3", "#edf1f6"),
        ("cScale4", "#fbf3e5"),
        ("cScale5", "#f3eef8"),
        ("cScale6", "#f8ece9"),
        ("cScale7", "#f0f1eb"),
        ("cScale8", "#eaf3f3"),
        ("cScale9", "#f5eedf"),
        ("cScale10", "#eef0f7"),
        ("cScale11", "#f4eadf"),
        ("cScaleLabel0", "#fffaf7"),
        ("cScaleLabel1", "#7f412b"),
        ("cScaleLabel2", "#4f6b3c"),
        ("cScaleLabel3", "#45596b"),
        ("cScaleLabel4", "#7a5a2e"),
        ("cScaleLabel5", "#5d4a70"),
        ("cScaleLabel6", "#7f4038"),
        ("cScaleLabel7", "#5d6257"),
        ("cScaleLabel8", "#3f6262"),
        ("cScaleLabel9", "#6f5b36"),
        ("cScaleLabel10", "#4c5570"),
        ("cScaleLabel11", "#6f523b"),
    ] {
        set(&variables, key, JsValue::from_str(value));
    }
    let xy_chart = js_sys::Object::new();
    set(
        &xy_chart,
        "plotColorPalette",
        JsValue::from_str("#d76843,#3d9b74,#6f9fc7,#cb9a4e,#9a7bc0,#c46a5a,#8b8f84,#e0a184"),
    );
    set(&variables, "xyChart", xy_chart.into());
    set(&variables, "useGradient", JsValue::from_bool(false));
    set(&config, "themeVariables", variables.into());

    let mindmap = js_sys::Object::new();
    set(&mindmap, "colorBy", JsValue::from_str("branch"));
    set(&config, "mindmap", mindmap.into());

    match initialize.call1(mermaid, &config) {
        Ok(_) => INITIALIZED.with(|value| value.set(true)),
        Err(error) => {
            leptos::logging::error!("mermaid.initialize 失败：{}", error_message(&error));
        }
    }
}

fn set(object: &js_sys::Object, key: &str, value: JsValue) {
    let _ = js_sys::Reflect::set(object, &JsValue::from_str(key), &value);
}

fn error_message(error: &JsValue) -> String {
    js_sys::Reflect::get(error, &JsValue::from_str("message"))
        .ok()
        .and_then(|value| value.as_string())
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

/// Renders a closed mermaid fence to sanitized SVG markup.
pub async fn render_svg(source: &str) -> Result<String, String> {
    let mermaid = load().await?;
    initialize(&mermaid);
    let render = js_sys::Reflect::get(&mermaid, &JsValue::from_str("render"))
        .ok()
        .and_then(|value| value.dyn_into::<js_sys::Function>().ok())
        .ok_or_else(|| "mermaid.render 不可用".to_owned())?;
    let id = format!(
        "mermaid-{}",
        RENDER_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    );
    let value = render
        .call2(
            &mermaid,
            &JsValue::from_str(&id),
            &JsValue::from_str(source),
        )
        .map_err(|error| error_message(&error))?;
    let promise = value
        .dyn_into::<js_sys::Promise>()
        .map_err(|_| "mermaid.render 没有返回 Promise".to_owned())?;
    let result = JsFuture::from(promise)
        .await
        .map_err(|error| error_message(&error))?;
    let svg = js_sys::Reflect::get(&result, &JsValue::from_str("svg"))
        .ok()
        .and_then(|value| value.as_string())
        .ok_or_else(|| "mermaid.render 没有返回 SVG".to_owned())?;
    let svg = sanitize::sanitize_svg(&svg);
    if svg.trim().is_empty() {
        return Err("图表渲染结果为空".to_owned());
    }
    Ok(svg)
}
