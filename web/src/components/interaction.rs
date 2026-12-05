use std::sync::Arc;

use leptos::{prelude::*, task::spawn_local};
use wasm_bindgen::JsCast;
use web_sys::{HtmlInputElement, HtmlTextAreaElement};

use crate::{
    api,
    app::AppState,
    models::{
        Interaction, InteractionResult, PendingInteraction, Question, QuestionAnswer,
        QuestionOption,
    },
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

/// 用户正在填写的一个问题的回答
#[derive(Clone, Default)]
struct QuestionDraft {
    selected_options: Vec<usize>,
    free_answer: String,
}

impl From<QuestionDraft> for QuestionAnswer {
    fn from(draft: QuestionDraft) -> Self {
        Self {
            selected_options: draft.selected_options,
            free_answer: draft.free_answer.trim().to_owned(),
        }
    }
}

/// 选中或取消一个候选项；单选问题在选中时取消其他候选项
fn toggle_option(
    drafts: RwSignal<Vec<QuestionDraft>>,
    question_index: usize,
    option_index: usize,
    multiple: bool,
    checked: bool,
) {
    drafts.update(|drafts| {
        let draft = &mut drafts[question_index];
        draft
            .selected_options
            .retain(|selected| *selected != option_index);
        if checked {
            if !multiple {
                draft.selected_options.clear();
            }
            draft.selected_options.push(option_index);
            draft.selected_options.sort_unstable();
        }
    });
}

/// 渲染一个问题：简述、详情、候选选项和自由回答输入
fn question_view(
    index: usize,
    question: &Question,
    drafts: RwSignal<Vec<QuestionDraft>>,
    submitting: RwSignal<bool>,
) -> impl IntoView {
    let brief = question.brief.clone();
    let detail = question.detail.clone();
    // 没有候选项时后端不会提供 multiple，此时没有选项可渲染。
    let multiple = question.multiple.unwrap_or(false);
    let selection_hint =
        (!question.options.is_empty()).then_some(if multiple { "可多选" } else { "单选" });
    let option_views = question
        .options
        .iter()
        .enumerate()
        .map(|(option_index, option)| {
            option_view(index, option_index, option, multiple, drafts, submitting)
        })
        .collect_view();
    view! {
        <div class="interaction-question">
            <div class="interaction-question-brief">
                <strong>{brief}</strong>
                {selection_hint.map(|hint| view! { <span>{hint}</span> })}
            </div>
            {detail.map(|detail| view! { <p class="interaction-detail">{detail}</p> })}
            {option_views}
            <textarea
                class="interaction-answer"
                rows="2"
                placeholder="自由回答（可选）"
                prop:value=move || drafts.with(|drafts| drafts[index].free_answer.clone())
                disabled=move || submitting.get()
                on:input=move |event| {
                    let target: HtmlTextAreaElement = event.target().unwrap().unchecked_into();
                    drafts.update(|drafts| drafts[index].free_answer = target.value());
                }
            ></textarea>
        </div>
    }
}

/// 渲染一个候选选项，勾选状态来自用户正在填写的回答
fn option_view(
    question_index: usize,
    option_index: usize,
    option: &QuestionOption,
    multiple: bool,
    drafts: RwSignal<Vec<QuestionDraft>>,
    submitting: RwSignal<bool>,
) -> impl IntoView {
    let brief = option.brief.clone();
    let detail = option.detail.clone();
    view! {
        <label class="interaction-option">
            <input
                type="checkbox"
                prop:checked=move || drafts.with(|drafts| {
                    drafts[question_index].selected_options.contains(&option_index)
                })
                disabled=move || submitting.get()
                on:change=move |event| {
                    let target: HtmlInputElement = event.target().unwrap().unchecked_into();
                    toggle_option(
                        drafts,
                        question_index,
                        option_index,
                        multiple,
                        target.checked(),
                    );
                }
            />
            <span>
                <span class="interaction-option-brief">{brief}</span>
                {detail.map(|detail| view! {
                    <span class="interaction-option-detail">{detail}</span>
                })}
            </span>
        </label>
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
    let reject = resolve.clone();
    let submit = resolve.clone();
    let skip = resolve;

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
        Interaction::Question { questions } => {
            let question_count = questions.len();
            let drafts = RwSignal::new(vec![QuestionDraft::default(); question_count]);
            let has_answer = move || {
                drafts.with(|drafts| {
                    drafts.iter().any(|draft| {
                        !draft.selected_options.is_empty() || !draft.free_answer.trim().is_empty()
                    })
                })
            };
            let question_views = questions
                .iter()
                .enumerate()
                .map(|(index, question)| question_view(index, question, drafts, submitting))
                .collect_view();
            view! {
                <div class="interaction-heading">
                    <strong>"需要回答"</strong>
                    <span>"Agent 正在等待你的回答"</span>
                </div>
                {question_views}
                <div class="interaction-actions">
                    <button
                        class="approve"
                        disabled=move || submitting.get() || !has_answer()
                        on:click=move |_| submit(InteractionResult::Question {
                            answers: drafts
                                .get_untracked()
                                .into_iter()
                                .map(QuestionAnswer::from)
                                .collect(),
                        })
                    >"提交回答"</button>
                    <button
                        class="reject"
                        disabled=move || submitting.get()
                        on:click=move |_| skip(InteractionResult::Question {
                            answers: vec![QuestionAnswer::default(); question_count],
                        })
                    >"不回答"</button>
                </div>
            }
            .into_any()
        }
        // 不需要交互的变体不会出现在待结算列表里。
        Interaction::None => ().into_any(),
    };

    view! { <div class="interaction-item">{content}</div> }
}
