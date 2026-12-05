use std::sync::Arc;

use leptos::{prelude::*, task::spawn_local};
use wasm_bindgen::JsCast;
use web_sys::HtmlTextAreaElement;

use crate::{
    api,
    app::AppState,
    models::{Interaction, InteractionResult, PendingInteraction},
};

/// 指定 Agent 窗口内尚未结算的交互：按交互的变体渲染，用户操作后结算交互
#[component]
pub fn InteractionList(
    agent_id: String,
    interactions: RwSignal<Vec<Arc<PendingInteraction>>>,
) -> impl IntoView {
    view! {
        <div class="interaction-list" hidden=move || interactions.with(|items| items.is_empty())>
            <For
                each=move || interactions.get()
                key=|pending| pending.interaction_id
                children=move |pending| view! { <InteractionCard agent_id=agent_id.clone() pending /> }
            />
        </div>
    }
}

#[component]
fn InteractionCard(agent_id: String, pending: Arc<PendingInteraction>) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let submitting = RwSignal::new(false);
    let reject_reason = RwSignal::new(String::new());
    let interaction_id = pending.interaction_id;

    let resolve = {
        let agent_id = agent_id.clone();
        move |interaction_result: InteractionResult| {
            if submitting.get_untracked() {
                return;
            }
            submitting.set(true);
            let agent_id = agent_id.clone();
            spawn_local(async move {
                match api::resolve_tool_interaction(&agent_id, interaction_id, &interaction_result)
                    .await
                {
                    // 卡片随 InteractionResolved 事件消失，在此之前保持禁用。
                    Ok(()) => {}
                    Err(error) => {
                        app.toast(format!("结算交互失败：{error}"), true);
                        submitting.set(false);
                    }
                }
            });
        }
    };
    let approve = resolve.clone();
    let reject = resolve;

    let content = match &pending.interaction {
        Interaction::Approval { message } => {
            let message = message.clone();
            view! {
                <div class="interaction-heading">
                    <strong>"需要审批"</strong>
                    <span>"Agent 正在等待你的决定"</span>
                </div>
                <pre class="interaction-message">{message}</pre>
                <textarea
                    class="interaction-reason"
                    rows="2"
                    placeholder="拒绝理由（可选）"
                    prop:value=move || reject_reason.get()
                    disabled=move || submitting.get()
                    on:input=move |event| {
                        let target: HtmlTextAreaElement = event.target().unwrap().unchecked_into();
                        reject_reason.set(target.value());
                    }
                ></textarea>
                <div class="interaction-actions">
                    <button
                        class="approve"
                        disabled=move || submitting.get()
                        on:click=move |_| approve(InteractionResult::Approval {
                            is_approved: true,
                            reject_reason: String::new(),
                        })
                    >"批准"</button>
                    <button
                        class="reject"
                        disabled=move || submitting.get()
                        on:click=move |_| reject(InteractionResult::Approval {
                            is_approved: false,
                            reject_reason: reject_reason.get_untracked().trim().to_owned(),
                        })
                    >"拒绝"</button>
                </div>
            }
            .into_any()
        }
        // 不需要交互的变体不会出现在待结算列表里。
        Interaction::None => ().into_any(),
    };

    view! { <div class="interaction-item">{content}</div> }
}
