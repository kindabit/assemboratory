use leptos::task::spawn_local;
use wasm_bindgen::{JsCast, JsValue, prelude::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, CanvasRenderingContext2d, File, HtmlCanvasElement, HtmlImageElement, Url};

use crate::models::{Agent, Modality, Model, Provider};

const MAX_PREVIEW_BYTES: f64 = 512.0 * 1024.0;
const MAX_PREVIEW_EDGE: u32 = 640;

#[derive(Clone)]
pub struct OutgoingAttachment {
    pub file: File,
    pub preview: Option<Blob>,
}

fn agent_model<'a>(providers: &'a [Provider], agent: &Agent) -> Option<&'a Model> {
    providers
        .iter()
        .find(|provider| provider.id == agent.provider_id)?
        .models
        .iter()
        .find(|model| model.id == agent.model_id)
}

/// 仅媒体文件参与此处的模态判断。Text 表示提示词输入能力，不代表文本文件上传能力。
pub fn media_modality(mime: &str) -> Option<Modality> {
    if mime.starts_with("image/") {
        Some(Modality::Image)
    } else if mime.starts_with("video/") {
        Some(Modality::Video)
    } else if mime.starts_with("audio/") {
        Some(Modality::Audio)
    } else {
        None
    }
}

pub fn supported_attachment_modalities(providers: &[Provider], agent: &Agent) -> Vec<Modality> {
    agent_model(providers, agent)
        .map(|model| {
            model
                .input_modalities
                .iter()
                .copied()
                .filter(|modality| {
                    matches!(
                        modality,
                        Modality::Image | Modality::Video | Modality::Audio
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn accepted_mime_types(providers: &[Provider], agent: &Agent) -> String {
    supported_attachment_modalities(providers, agent)
        .iter()
        .map(|modality| match modality {
            Modality::Image => "image/*",
            Modality::Video => "video/*",
            Modality::Audio => "audio/*",
            Modality::Text => unreachable!(),
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub fn attachment_capability_label(providers: &[Provider], agent: &Agent) -> String {
    if agent_model(providers, agent).is_none() {
        return "正在加载模型能力信息…".to_owned();
    }
    let modalities = supported_attachment_modalities(providers, agent);
    if modalities.is_empty() {
        "当前模型仅支持文本输入，不能添加媒体附件".to_owned()
    } else {
        format!(
            "当前模型支持：{}",
            modalities
                .iter()
                .map(|modality| modality.label())
                .collect::<Vec<_>>()
                .join("、")
        )
    }
}

fn validate_model_media(model: &Model, name: &str, mime: &str) -> Result<(), String> {
    let Some(modality) = media_modality(mime) else {
        return Err(format!(
            "无法识别 {name} 的媒体模态（MIME：{}）",
            if mime.is_empty() { "空" } else { mime }
        ));
    };
    if !model.input_modalities.contains(&modality) {
        return Err(format!(
            "模型“{}”不支持{}附件：{name}",
            model.name,
            modality.label()
        ));
    }
    Ok(())
}

pub fn validate_attachment(
    providers: &[Provider],
    agent: &Agent,
    file: &File,
) -> Result<(), String> {
    let Some(model) = agent_model(providers, agent) else {
        return Err("模型能力信息尚未加载，暂时不能添加附件".to_owned());
    };
    validate_model_media(model, &file.name(), &file.type_())
}

pub fn should_generate_preview(file: &File) -> bool {
    // SVG 可能引用外部资源，保留原文件但不通过 canvas 解析。
    file.type_().starts_with("image/") && file.type_() != "image/svg+xml"
}

pub fn spawn_webp_preview(file: File, callback: impl FnOnce(Result<Blob, String>) + 'static) {
    spawn_local(async move {
        callback(generate_webp_preview(&file).await);
    });
}

async fn generate_webp_preview(file: &File) -> Result<Blob, String> {
    let source_url = Url::create_object_url_with_blob(file).map_err(js_error)?;
    let image = match load_image(&source_url).await {
        Ok(image) => image,
        Err(error) => {
            let _ = Url::revoke_object_url(&source_url);
            return Err(error);
        }
    };
    let _ = Url::revoke_object_url(&source_url);

    let source_width = image.natural_width();
    let source_height = image.natural_height();
    if source_width == 0 || source_height == 0 {
        return Err("图片尺寸为 0".to_owned());
    }

    let mut max_edge = MAX_PREVIEW_EDGE;
    let mut quality = 0.82;
    for _ in 0..5 {
        let scale = f64::min(
            1.0,
            f64::from(max_edge) / f64::from(source_width.max(source_height)),
        );
        let width = (f64::from(source_width) * scale).round().max(1.0) as u32;
        let height = (f64::from(source_height) * scale).round().max(1.0) as u32;
        let canvas = canvas(width, height)?;
        let context = canvas
            .get_context("2d")
            .map_err(js_error)?
            .ok_or_else(|| "浏览器不支持 Canvas 2D".to_owned())?
            .dyn_into::<CanvasRenderingContext2d>()
            .map_err(|value| js_error(value.into()))?;
        context.set_image_smoothing_enabled(true);
        context
            .draw_image_with_html_image_element_and_dw_and_dh(
                &image,
                0.0,
                0.0,
                f64::from(width),
                f64::from(height),
            )
            .map_err(js_error)?;
        let blob = canvas_to_webp(&canvas, quality).await?;
        if blob.type_() != "image/webp" {
            return Err("浏览器未生成 WebP 预览".to_owned());
        }
        if blob.size() <= MAX_PREVIEW_BYTES {
            return Ok(blob);
        }
        max_edge = (f64::from(max_edge) * 0.75).round().max(32.0) as u32;
        quality = (quality - 0.12).max(0.5);
    }
    Err("WebP 预览仍超过 512 KiB".to_owned())
}

async fn load_image(url: &str) -> Result<HtmlImageElement, String> {
    let image = HtmlImageElement::new().map_err(js_error)?;
    let promise = {
        let image = image.clone();
        js_sys::Promise::new(
            &mut move |resolve: js_sys::Function, reject: js_sys::Function| {
                let onload = Closure::once_into_js(move || {
                    let _ = resolve.call0(&JsValue::NULL);
                });
                image.set_onload(Some(onload.unchecked_ref()));
                let onerror = Closure::once_into_js(move || {
                    let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("图片解码失败"));
                });
                image.set_onerror(Some(onerror.unchecked_ref()));
            },
        )
    };
    image.set_src(url);
    let result = JsFuture::from(promise).await;
    image.set_onload(None);
    image.set_onerror(None);
    result.map(|_| image).map_err(js_error)
}

fn canvas(width: u32, height: u32) -> Result<HtmlCanvasElement, String> {
    let document = web_sys::window()
        .and_then(|window| window.document())
        .ok_or_else(|| "当前环境没有 document".to_owned())?;
    let canvas = document
        .create_element("canvas")
        .map_err(js_error)?
        .dyn_into::<HtmlCanvasElement>()
        .map_err(|value| js_error(value.into()))?;
    canvas.set_width(width);
    canvas.set_height(height);
    Ok(canvas)
}

async fn canvas_to_webp(canvas: &HtmlCanvasElement, quality: f64) -> Result<Blob, String> {
    let promise = js_sys::Promise::new(
        &mut move |resolve: js_sys::Function, reject: js_sys::Function| {
            let reject_callback = reject.clone();
            let callback = Closure::once_into_js(move |blob: JsValue| {
                if blob.is_null() || blob.is_undefined() {
                    let _ = reject_callback.call0(&JsValue::NULL);
                } else {
                    let _ = resolve.call1(&JsValue::NULL, &blob);
                }
            });
            if let Err(error) = canvas.to_blob_with_type_and_encoder_options(
                callback.unchecked_ref(),
                "image/webp",
                &JsValue::from_f64(quality),
            ) {
                let _ = reject.call1(&JsValue::NULL, &error);
            }
        },
    );
    JsFuture::from(promise)
        .await
        .map_err(js_error)?
        .dyn_into::<Blob>()
        .map_err(js_error)
}

fn js_error(error: JsValue) -> String {
    error
        .as_string()
        .unwrap_or_else(|| format!("浏览器媒体操作失败：{error:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_limits_match_server_contract() {
        assert_eq!(MAX_PREVIEW_BYTES, 512.0 * 1024.0);
        assert!(MAX_PREVIEW_EDGE <= 1024);
    }

    fn model(input_modalities: Vec<Modality>) -> Model {
        Model {
            id: "model".to_owned(),
            name: "测试模型".to_owned(),
            formats: vec![crate::models::Format::OpenAIChatCompletions],
            presets: vec![crate::models::Preset::Off],
            input_modalities,
            output_modalities: vec![Modality::Text],
            context_limit: 0,
        }
    }

    #[test]
    fn image_model_accepts_only_image_media() {
        let model = model(vec![Modality::Text, Modality::Image]);
        assert!(validate_model_media(&model, "image.png", "image/png").is_ok());
        assert!(validate_model_media(&model, "video.mp4", "video/mp4").is_err());
        assert!(validate_model_media(&model, "notes.txt", "text/plain").is_err());
        assert!(validate_model_media(&model, "unknown.bin", "").is_err());
    }

    #[test]
    fn text_capability_does_not_imply_file_upload_support() {
        assert_eq!(media_modality("text/plain"), None);
        let model = model(vec![Modality::Text]);
        assert!(validate_model_media(&model, "notes.txt", "text/plain").is_err());
        assert!(validate_model_media(&model, "image.png", "image/png").is_err());
    }
}
