use std::rc::Rc;

use leptos::prelude::*;
use wasm_bindgen::JsValue;
use web_sys::{Blob, Url};

use crate::{
    api,
    app::{AppState, Modal},
    models::{AttachmentPreview, Media},
};

use super::dialogs::{Dialog, format_bytes};

#[component]
pub fn MediaList(medias: Vec<Media>) -> impl IntoView {
    let is_empty = medias.is_empty();
    view! {
        <div class="media-list" hidden=is_empty>
            <For
                each=move || medias.clone()
                key=|media| media.id.clone()
                children=move |media| view! { <MediaItem media /> }
            />
        </div>
    }
}

#[component]
fn MediaItem(media: Media) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let preview_url = if media.has_preview {
        api::preview_url(&media.id)
            .ok()
            .filter(|url| !url.is_empty())
    } else {
        None
    };
    let has_preview = preview_url.is_some();

    let actual_url = api::media_url(&media.id).unwrap_or_default();
    let open_preview = {
        let id = media.id.clone();
        let mime = media.mime.clone();
        let url = actual_url.clone();
        Rc::new(move || {
            if url.is_empty() {
                app.toast("无法生成媒体地址".to_owned(), true);
                return;
            }
            app.modal.set(Some(Modal::Preview(AttachmentPreview {
                name: format!("附件 {id}"),
                mime: mime.clone(),
                size: media.size,
                url: url.clone(),
                revoke_on_close: false,
            })));
        })
    };
    let preview_from_thumbnail = open_preview.clone();
    let download_name = media.id.clone();

    let media_label = media.mime.clone();
    let media_size = media.size;
    let fallback_label = media
        .mime
        .split('/')
        .next_back()
        .unwrap_or("FILE")
        .to_uppercase();
    view! {
        <div class="media-item">
            <button class="media-thumbnail" title="预览附件" on:click=move |_| preview_from_thumbnail()>
                <Show when=move || has_preview fallback=move || view! { <span>{fallback_label.clone()}</span> }>
                    <img src=preview_url.clone().unwrap_or_default() alt="媒体预览" loading="lazy" />
                </Show>
                <span class="preview-overlay">"点击预览"</span>
            </button>
            <div class="media-file-row">
                <div><strong>{media_label}</strong><small>{format_bytes(media_size)}</small></div>
                <button on:click=move |_| open_preview()>"预览原文件"</button>
                <a href=actual_url download=download_name title="直接下载原始媒体">"下载"</a>
            </div>
        </div>
    }
}

pub(super) fn blob_object_url(blob: &Blob, mime: &str) -> Result<String, JsValue> {
    let typed = if mime.is_empty() || blob.type_() == mime {
        blob.clone()
    } else {
        blob.slice_with_f64_and_f64_and_content_type(0.0, blob.size(), mime)?
    };
    Url::create_object_url_with_blob(&typed)
}

#[derive(Clone, Copy)]
enum PreviewKind {
    Image,
    Video,
    Audio,
    Embedded,
    Unsupported,
}

#[component]
pub fn AttachmentPreviewDialog(preview: AttachmentPreview) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let close = move || app.modal.set(None);
    let url_for_cleanup = preview.url.clone();
    let revoke_on_close = preview.revoke_on_close;
    on_cleanup(move || {
        if revoke_on_close {
            let _ = Url::revoke_object_url(&url_for_cleanup);
        }
    });

    let kind = if preview.mime.starts_with("image/") {
        PreviewKind::Image
    } else if preview.mime.starts_with("video/") {
        PreviewKind::Video
    } else if preview.mime.starts_with("audio/") {
        PreviewKind::Audio
    } else if preview.mime.starts_with("text/") || preview.mime == "application/pdf" {
        PreviewKind::Embedded
    } else {
        PreviewKind::Unsupported
    };
    let name = preview.name.clone();
    let url = preview.url.clone();
    let content = match kind {
        PreviewKind::Image => view! { <img class="preview-image" src=url.clone() alt=name.clone() /> }.into_any(),
        PreviewKind::Video => view! { <video class="preview-video" src=url.clone() controls></video> }.into_any(),
        PreviewKind::Audio => view! { <div class="preview-audio"><span>"音频附件"</span><audio src=url.clone() controls></audio></div> }.into_any(),
        PreviewKind::Embedded => view! { <iframe class="preview-frame" src=url.clone() title=name.clone()></iframe> }.into_any(),
        PreviewKind::Unsupported => view! { <div class="preview-unsupported"><span>"FILE"</span><h3>"此类型无法内嵌预览"</h3><p>"可以在新窗口中尝试打开，或下载后使用本地应用查看。"</p></div> }.into_any(),
    };

    view! {
        <Dialog title="附件预览" on_close=close>
            <div class="preview-file-meta"><strong>{preview.name.clone()}</strong><span>{format!("{} · {}", preview.mime, format_bytes(preview.size))}</span></div>
            <div class="attachment-preview-content">{content}</div>
            <div class="dialog-actions preview-actions">
                <a class="button ghost" href=preview.url.clone() target="_blank" rel="noreferrer">"新窗口打开"</a>
                <a class="button ghost" href=preview.url.clone() download=preview.name.clone()>"下载"</a>
                <button class="button primary" on:click=move |_| app.modal.set(None)>"关闭"</button>
            </div>
        </Dialog>
    }
}
