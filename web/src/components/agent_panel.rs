use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use futures_channel::mpsc;
use futures_util::StreamExt;
use gloo_timers::future::TimeoutFuture;
use leptos::{html, prelude::*, task::spawn_local};
use serde_json::Value;
use wasm_bindgen::JsCast;
use web_sys::{AbortController, ClipboardEvent, HtmlElement, HtmlTextAreaElement, KeyboardEvent};

use crate::{
    api::{self, SseConnection, SseItem, drain_receiver, request_animation_frame},
    app::{AppState, Modal},
    conversation::Conversation,
    markdown::MarkdownView,
    models::{ActorState, Agent, AgentCommand, AgentEvent, Message, MessageType},
    settings::{SendMode, TabMode},
};

use super::{dialogs::format_bytes, interaction::InteractionList, media::MediaList};

/// 是否存在直接子 Agent。与服务端 `delete_agent` 的判定一致：不区分子级是否归档。
pub fn has_child_agents(agents: &[Agent], agent_id: &str) -> bool {
    agents
        .iter()
        .any(|agent| agent.parent_id.as_deref() == Some(agent_id))
}

struct HistoryScrollPosition {
    element: web_sys::Element,
    document_top: f64,
    scroll_top: i32,
}

impl HistoryScrollPosition {
    fn capture(node: &HtmlElement, before: i64) -> Option<Self> {
        let selector = format!(".message-card[data-message-id=\"{before}\"][data-inbox=\"false\"]");
        let element = node.query_selector(&selector).ok().flatten()?;
        let document_top = Self::document_top(node, &element);
        Some(Self {
            element,
            document_top,
            scroll_top: node.scroll_top(),
        })
    }

    fn restore(self, node: &HtmlElement) {
        if !self.element.is_connected() {
            return;
        }
        // 只测量锚点自身的位移，底部流式输出不会混入分页补偿。
        // 写入绝对位置也避免与浏览器原生 scroll anchoring 重复补偿。
        let delta = Self::document_top(node, &self.element) - self.document_top;
        node.set_scroll_top(self.scroll_top + delta.round() as i32);
    }

    fn document_top(node: &HtmlElement, element: &web_sys::Element) -> f64 {
        element.get_bounding_client_rect().top() - node.get_bounding_client_rect().top()
            + f64::from(node.scroll_top())
    }
}

#[component]
pub fn AgentPanel(agent: Agent) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let agent_id = agent.id.clone();
    let conversation = Conversation::new(agent_id.clone());
    let disposed = Arc::new(AtomicBool::new(false));
    let abort = Rc::new(RefCell::new(None::<AbortController>));
    start_agent_listener(conversation.clone(), disposed.clone(), abort.clone());
    {
        let disposed = disposed.clone();
        let abort = send_wrapper::SendWrapper::new(abort);
        on_cleanup(move || {
            disposed.store(true, Ordering::Relaxed);
            if let Some(controller) = abort.borrow().as_ref() {
                controller.abort();
            }
        });
    }

    let fallback_agent = agent.clone();
    let memo_id = agent_id.clone();
    let current_agent = Memo::new(move |_| {
        app.agents
            .get()
            .into_iter()
            .find(|agent| agent.id == memo_id)
            .unwrap_or_else(|| fallback_agent.clone())
    });
    let children_id = agent_id.clone();
    let has_children = Memo::new(move |_| {
        app.agents
            .with(|agents| has_child_agents(agents, children_id.as_str()))
    });
    let accepted_mime_types = Memo::new(move |_| {
        let agent = current_agent.get();
        crate::attachments::accepted_mime_types(&app.providers.get(), &agent)
    });
    let menu_open = RwSignal::new(false);
    let draft = RwSignal::new(String::new());
    let attachments = RwSignal::new(Vec::<PendingAttachment>::new());
    let sending = RwSignal::new(false);
    let compose_error = RwSignal::new(None::<String>);
    let textarea = NodeRef::<html::Textarea>::new();
    let nodes = conversation.nodes();
    {
        let attachments = send_wrapper::SendWrapper::new(attachments);
        on_cleanup(move || {
            for attachment in attachments.get_untracked() {
                revoke_attachment_url(&attachment);
            }
        });
    }

    let send = make_sender(
        app,
        agent_id.clone(),
        draft,
        attachments,
        sending,
        compose_error,
        textarea,
    );
    let send_from_button = send.clone();

    let command = {
        let agent_id = agent_id.clone();
        move |command| {
            let agent_id = agent_id.clone();
            spawn_local(async move {
                if let Err(error) = api::command_agent(&agent_id, command).await {
                    app.toast(format!("命令发送失败：{error}"), true);
                }
            });
        }
    };
    let pause_command = command.clone();
    let stop_command = command.clone();
    let resume_command = command.clone();

    let archive = {
        let agent_id = agent_id.clone();
        move |_| {
            let agent = current_agent.get_untracked();
            let agent_id = agent_id.clone();
            menu_open.set(false);
            spawn_local(async move {
                let result = if agent.archived {
                    api::unarchive_agent(&agent_id).await
                } else {
                    api::archive_agent(&agent_id).await
                };
                match result {
                    Ok(agent) => {
                        app.upsert_agent(agent);
                        app.toast("Agent 状态已更新".to_owned(), false);
                    }
                    Err(error) => app.toast(format!("状态更新失败：{error}"), true),
                }
            });
        }
    };
    let delete = {
        let agent_id = agent_id.clone();
        move |_| {
            menu_open.set(false);
            let confirmed = web_sys::window()
                .and_then(|window| {
                    window
                        .confirm_with_message("永久删除此 Agent 及全部历史？此操作不可撤销。")
                        .ok()
                })
                .unwrap_or(false);
            if !confirmed {
                return;
            }
            let agent_id = agent_id.clone();
            spawn_local(async move {
                match api::delete_agent(&agent_id).await {
                    Ok(_) => {
                        app.agents
                            .update(|agents| agents.retain(|agent| agent.id != agent_id));
                        app.close_agent(&agent_id);
                        app.toast("Agent 已删除".to_owned(), false);
                    }
                    Err(error) => app.toast(format!("删除失败：{error}"), true),
                }
            });
        }
    };

    let load_history = {
        let conversation = conversation.clone();
        let agent_id = agent_id.clone();
        move |_| {
            if conversation.history_loading.get_untracked() {
                return;
            }
            let Some((generation, before)) = conversation.history_request_token() else {
                return;
            };
            conversation.history_loading.set(true);
            let scroll = conversation.scroll_node;
            let conversation = conversation.clone();
            let agent_id = agent_id.clone();
            spawn_local(async move {
                match api::get_history(&agent_id, before).await {
                    Ok(history) => {
                        // 网络等待期间用户可能继续滚动，锚点必须在响应返回后、插入前测量。
                        let position = scroll
                            .get()
                            .and_then(|node| HistoryScrollPosition::capture(&node, before));
                        if conversation.prepend_history(generation, before, history) {
                            if let Some(position) = position {
                                request_animation_frame(move |_| {
                                    if let Some(node) = scroll.get() {
                                        position.restore(&node);
                                    }
                                    conversation.history_loading.set(false);
                                });
                                return;
                            }
                        }
                    }
                    Err(error) => app.toast(format!("历史加载失败：{error}"), true),
                }
                conversation.history_loading.set(false);
            });
        }
    };

    let close_id = agent_id.clone();
    let interaction_agent_id = agent_id.clone();
    view! {
        <section class="agent-panel" aria_label=move || format!("{} 的对话", current_agent.get().name)>
            <header class="panel-header">
                <div class="panel-title-block">
                    <div class="panel-title-row">
                        <span class=move || format!("status-dot actor-{}", current_agent.get().actor_state.css_class())></span>
                        <h2>{move || current_agent.get().name}</h2>
                        <span class="archived-badge auto-mode-badge" title="自动批准全部工具审批" hidden=move || !current_agent.get().auto_mode>"自动"</span>
                        <span class="archived-badge" hidden=move || !current_agent.get().archived>"已归档"</span>
                    </div>
                    <p class="panel-meta-row">
                        <span class="panel-model">{move || current_agent.get().model_id}</span>
                        <span class="panel-cwd" title=move || current_agent.get().cwd hidden=move || current_agent.get().cwd.is_empty()>{move || current_agent.get().cwd}</span>
                    </p>
                </div>
                <div class="panel-actions">
                    <InferenceStats agent=current_agent live_tps=conversation.live_tps />
                    <ContextUsage agent=current_agent />
                    <span class="panel-connection" title=move || conversation.connection.get().label()>
                        <span class=move || format!("connection-pulse is-{:?}", conversation.connection.get()).to_lowercase()></span>
                    </span>
                    <button class="icon-button subtle" title="关闭分屏（不会删除 Agent）" aria_label="关闭分屏" on:click=move |_| app.close_agent(&close_id)>
                        <svg viewBox="0 0 20 20"><path d="m5 5 10 10M15 5 5 15"/></svg>
                    </button>
                    <div class="menu-anchor">
                        <button class="icon-button subtle" title="Agent 操作" aria_label="Agent 操作" on:click=move |_| menu_open.update(|open| *open = !*open)>
                            <svg viewBox="0 0 20 20"><circle cx="4" cy="10" r="1"/><circle cx="10" cy="10" r="1"/><circle cx="16" cy="10" r="1"/></svg>
                        </button>
                        <div class="context-menu" hidden=move || !menu_open.get()>
                            <button on:click={
                                move |_| {
                                    menu_open.set(false);
                                    app.modal.set(Some(Modal::AgentConfig(current_agent.get_untracked())));
                                }
                            } disabled=move || current_agent.get().actor_running || current_agent.get().archived>"配置模型与网络"</button>
                            <button on:click=archive disabled=move || {
                                (current_agent.get().actor_running
                                    || !conversation.async_tool_calls.with(|calls| calls.is_empty()))
                                    && !current_agent.get().archived
                            }>{move || if current_agent.get().archived { "解除归档" } else { "归档 Agent" }}</button>
                            <button
                                class="danger"
                                on:click=delete
                                disabled=move || !current_agent.get().archived || has_children.get()
                                title=move || {
                                    if has_children.get() {
                                        "仍有子 Agent，请先删除全部子 Agent"
                                    } else {
                                        "永久删除此 Agent 及全部历史"
                                    }
                                }
                            >"永久删除"</button>
                        </div>
                    </div>
                </div>
            </header>

            <div class="actor-toolbar">
                <span>{move || current_agent.get().actor_state.label()}</span>
                <div>
                    <button hidden=move || current_agent.get().actor_state != ActorState::Running on:click=move |_| pause_command(AgentCommand::Pause)>"暂停"</button>
                    <button hidden=move || !matches!(current_agent.get().actor_state, ActorState::Paused | ActorState::Stopped) on:click=move |_| resume_command(AgentCommand::Resume)>"恢复"</button>
                    <button hidden=move || !current_agent.get().actor_running on:click=move |_| stop_command(AgentCommand::Stop)>"停止"</button>
                </div>
            </div>

            <div class="async-tool-list" hidden=move || conversation.async_tool_calls.with(|calls| calls.is_empty())>
                <For
                    each=move || conversation.async_tool_calls.get()
                    key=|call| call.async_tool_execution_id.clone()
                    children=move |call| {
                        let agent_id = agent_id.clone();
                        let execution_id = call.async_tool_execution_id.clone();
                        let cancel_id = execution_id.clone();
                        view! {
                            <div class="async-tool-item">
                                <div class="async-tool-copy">
                                    <strong>{call.tool_name.clone()}</strong>
                                    <span>"异步执行中"</span>
                                    <code title=execution_id>{call.tool_parameter.clone()}</code>
                                </div>
                                <button on:click=move |_| {
                                    let agent_id = agent_id.clone();
                                    let cancel_id = cancel_id.clone();
                                    spawn_local(async move {
                                        if let Err(error) = api::cancel_async_tool(&agent_id, &cancel_id).await {
                                            app.toast(format!("取消异步工具失败：{error}"), true);
                                        }
                                    });
                                }>"取消"</button>
                            </div>
                        }
                    }
                />
            </div>

            <InteractionList agent_id=interaction_agent_id interactions=conversation.interactions />

            <div class="agent-error" hidden=move || current_agent.get().error.is_none()>
                <strong>"Actor 错误"</strong>
                <span>{move || current_agent.get().error.unwrap_or_default()}</span>
            </div>
            <div class="agent-error stream" hidden=move || conversation.stream_error.get().is_none()>
                <span>{move || conversation.stream_error.get().unwrap_or_default()}</span>
            </div>

            <div
                class="message-scroll"
                node_ref=conversation.scroll_node
                on:scroll=move |event| {
                    let Some(target) = event.current_target() else { return };
                    let Ok(node) = target.dyn_into::<HtmlElement>() else { return };
                    let distance = node.scroll_height() - node.scroll_top() - node.client_height();
                    conversation.follow_output.set(distance < 100);
                }
            >
                <div class="message-column">
                    <button class="history-button" hidden=move || !conversation.has_more_history.get() disabled=move || conversation.history_loading.get() on:click=load_history>
                        {move || if conversation.history_loading.get() { "正在加载…" } else { "加载更早的消息" }}
                    </button>
                    <div class="conversation-empty" hidden=move || {
                        !conversation.messages.with(|messages| messages.is_empty())
                            || !conversation.inbox.with(|inbox| inbox.is_empty())
                            || !conversation.async_tool_calls.with(|calls| calls.is_empty())
                            || conversation.live_visible.get()
                    }>
                        <div class="empty-orbit"><span></span><span></span><span></span></div>
                        <h3>"从一个想法开始"</h3>
                        <p>"消息会保存在服务端。可以并排打开其他 Agent，让多个任务同时推进。"</p>
                    </div>
                    <For
                        each=move || conversation.messages.get()
                        key=|message| message.id
                        children=move |message| view! { <MessageCard message inbox=false /> }
                    />
                    <div class="live-response" class:visible=move || conversation.live_visible.get()>
                        <div class="live-heading">
                            <span class="generating-mark"><i></i><i></i><i></i></span>
                            <span>{move || conversation.live_note.get()}</span>
                        </div>
                        <section class="live-cot">
                            <label>"思考过程"</label>
                            <div class="stream-text cot-text markdown-body" node_ref=nodes.cot></div>
                        </section>
                        <section class="live-output">
                            <div class="stream-text output-text markdown-body" node_ref=nodes.output></div>
                        </section>
                        <pre class="live-tools" node_ref=nodes.tools></pre>
                        <div class="live-usage" node_ref=nodes.usage></div>
                    </div>
                    <For
                        each=move || conversation.inbox.get()
                        key=|message| message.id
                        children=move |message| view! { <MessageCard message inbox=true /> }
                    />
                    <div class="scroll-spacer"></div>
                </div>
            </div>

            <footer class="composer-wrap" on:paste=move |event: ClipboardEvent| {
                if current_agent.get_untracked().archived || sending.get_untracked() {
                    return;
                }
                let Some(data) = event.clipboard_data() else { return };
                let Some(file_list) = data.files() else { return };
                let files = (0..file_list.length())
                    .filter_map(|index| file_list.item(index))
                    .collect::<Vec<_>>();
                if files.is_empty() {
                    return;
                }
                let has_text = data.get_data("text/plain").is_ok_and(|text| !text.is_empty());
                add_pending_attachments(app, current_agent.get_untracked(), attachments, files);
                if !has_text {
                    event.prevent_default();
                }
            }>
                <div class="attachment-list" hidden=move || attachments.with(|files| files.is_empty())>
                    <For
                        each=move || attachments.get()
                        key=|file| file.key.clone()
                        children=move |file| {
                            let key = file.key.clone();
                            let preview_file = file.clone();
                            let name = file.file.name();
                            let size = format_bytes(file.file.size() as u64);
                            let thumbnail = file.preview_url.clone().filter(|_| file.file.type_().starts_with("image/"));
                            let fallback = file.file.type_().split('/').next_back().unwrap_or("FILE").to_uppercase();
                            view! {
                                <span class="attachment-chip">
                                    <button class="attachment-preview-button" title="预览附件" on:click=move |_| preview_pending_attachment(app, &preview_file)>
                                        <span class="attachment-thumb">
                                            {match thumbnail {
                                                Some(url) => view! { <img src=url alt="附件缩略图" /> }.into_any(),
                                                None => view! { <span>{fallback}</span> }.into_any(),
                                            }}
                                        </span>
                                        <span class="attachment-copy"><span title=name.clone()>{name.clone()}</span><small>{size}</small></span>
                                    </button>
                                    <button class="remove-attachment" aria_label="移除附件" on:click=move |_| remove_pending_attachment(attachments, &key)>"×"</button>
                                </span>
                            }
                        }
                    />
                </div>
                <div class="composer">
                    <textarea
                        node_ref=textarea
                        rows="3"
                        placeholder=move || if current_agent.get().archived { "归档 Agent 为只读" } else { "输入消息；Ctrl+V 可粘贴文本或附件…" }
                        prop:value=move || draft.get()
                        disabled=move || current_agent.get().archived || sending.get()
                        on:input=move |event| {
                            let target: HtmlTextAreaElement = event.target().unwrap().unchecked_into();
                            draft.set(target.value());
                        }
                        on:keydown={
                            let send = send.clone();
                            move |event: KeyboardEvent| {
                                if event.key() == "Tab" {
                                    event.prevent_default();
                                    let Some(target) = event.current_target() else { return };
                                    let Ok(target) = target.dyn_into::<HtmlTextAreaElement>() else { return };
                                    let settings = app.settings.get_untracked();
                                    let insertion = match settings.tab_mode {
                                        TabMode::Tab => "\t".to_owned(),
                                        TabMode::Spaces => " ".repeat(settings.space_count as usize),
                                    };
                                    let (Ok(Some(start)), Ok(Some(end))) = (target.selection_start(), target.selection_end()) else { return };
                                    if target.set_range_text_with_start_and_end_and_mode(&insertion, start, end, "end").is_ok() {
                                        draft.set(target.value());
                                    }
                                    return;
                                }
                                if event.key() != "Enter" || event.is_composing() {
                                    return;
                                }
                                let settings = app.settings.get_untracked();
                                let should_send = match settings.send_mode {
                                    SendMode::CtrlEnter => (event.ctrl_key() || event.meta_key()) && !event.alt_key(),
                                    SendMode::Enter => !event.ctrl_key() && !event.meta_key() && !event.alt_key() && !event.shift_key(),
                                };
                                if should_send {
                                    event.prevent_default();
                                    send();
                                }
                            }
                        }
                    ></textarea>
                    <div class="composer-buttons">
                        <label class="attach-button" title=move || {
                            let agent = current_agent.get();
                            crate::attachments::attachment_capability_label(&app.providers.get(), &agent)
                        }>
                            <input type="file" multiple
                                accept=move || accepted_mime_types.get()
                                disabled=move || current_agent.get().archived || sending.get() || accepted_mime_types.get().is_empty()
                                on:change=move |event| {
                                let target: web_sys::HtmlInputElement = event.target().unwrap().unchecked_into();
                                if let Some(list) = target.files() {
                                    let files = (0..list.length()).filter_map(|index| list.item(index)).collect::<Vec<_>>();
                                    add_pending_attachments(app, current_agent.get_untracked(), attachments, files);
                                }
                                target.set_value("");
                            } />
                            <svg viewBox="0 0 20 20"><path d="m7 10 5-5a3 3 0 0 1 4 4l-6 6a4 4 0 0 1-6-6l6-6"/></svg>
                        </label>
                        <button class="send-button" title="发送消息" aria_label="发送消息" disabled=move || current_agent.get().archived || sending.get() || attachments.with(|files| files.iter().any(|file| file.preview_pending)) || draft.with(|text| text.trim().is_empty()) on:click=move |_| send_from_button()>
                            <svg viewBox="0 0 20 20"><path d="m3 3 14 7-14 7 3-7zm3 7h11"/></svg>
                        </button>
                    </div>
                </div>
                <button
                    type="button"
                    class="cache-heartbeat-entry"
                    disabled=move || current_agent.get().archived
                    on:click=move |_| {
                        app.modal.set(Some(Modal::CacheHeartbeat(current_agent.get_untracked())));
                    }
                >
                    <span>{move || cache_heartbeat_entry_label(&current_agent.get(), js_sys::Date::now() as i64)}</span>
                    <small>"设置"</small>
                </button>
                <div class="composer-meta">
                    <span>{move || app.settings.get().send_hint()}</span>
                    <span>{move || app.settings.get().tab_hint()}</span>
                </div>
                <p class="preview-generation" hidden=move || !attachments.with(|files| files.iter().any(|file| file.preview_pending))>"正在生成图片 WebP 预览，完成后即可发送…"</p>
                <p class="compose-error" hidden=move || compose_error.get().is_none()>{move || compose_error.get().unwrap_or_default()}</p>
            </footer>
        </section>
    }
}

fn cache_heartbeat_entry_label(agent: &Agent, now_ms: i64) -> String {
    let status = match agent.max_cache_heartbeat_time {
        None if agent.cache_heartbeat_interval == 0 => "未开启",
        None => "未设置时长",
        Some(deadline) if deadline <= now_ms => "已到期",
        Some(_) if agent.cache_heartbeat_interval == 0 => "未开启（心跳间隔为 0）",
        Some(_) => "保活中",
    };
    format!("缓存保活 · {status}")
}

const CONTEXT_RING_RADIUS: f64 = 9.0;
const CONTEXT_RING_CIRCUMFERENCE: f64 = 2.0 * std::f64::consts::PI * CONTEXT_RING_RADIUS;

/// 标题栏里的实时吞吐与最近一次请求的缓存命中率。
#[component]
fn InferenceStats(agent: Memo<Agent>, live_tps: RwSignal<Option<f64>>) -> impl IntoView {
    let tps = Memo::new(move |_| {
        live_tps.get().or_else(|| {
            let latest_tps = agent.get().latest_tps;
            (latest_tps > 0).then_some(f64::from(latest_tps))
        })
    });
    let cache_rate = Memo::new(move |_| {
        let agent = agent.get();
        (agent.latest_tps > 0 || agent.latest_cache_hit_rate > 0.0)
            .then(|| agent.latest_cache_hit_rate.clamp(0.0, 1.0))
    });
    let describe = move || {
        let mut parts = Vec::new();
        if let Some(tps) = tps.get() {
            let label = format_tps(tps);
            if live_tps.get().is_some() {
                parts.push(format!("实时生成速度约 {label} tokens/秒"));
            } else {
                parts.push(format!("最近一次请求平均 {label} tokens/秒"));
            }
        }
        if let Some(rate) = cache_rate.get() {
            parts.push(format!(
                "最近一次请求缓存命中率 {}",
                format_cache_rate(rate)
            ));
        }
        if parts.is_empty() {
            "等待推理数据".to_owned()
        } else {
            parts.join(" · ")
        }
    };
    view! {
        <div
            class="inference-stats"
            class:is-live=move || live_tps.get().is_some()
            title=describe
            aria_label=describe
        >
            <span class="inference-stat tps">
                <b>{move || tps.get().map(format_tps).unwrap_or_else(|| "—".to_owned())}</b>
                <small>"tok/s"</small>
            </span>
            <span class="inference-stat cache">
                <b>{move || cache_rate.get().map(format_cache_rate).unwrap_or_else(|| "—".to_owned())}</b>
                <small>"缓存"</small>
            </span>
        </div>
    }
}

fn format_tps(tps: f64) -> String {
    if !tps.is_finite() || tps < 0.0 {
        return "—".to_owned();
    }
    if tps >= 10.0 {
        format!("{tps:.0}")
    } else {
        format!("{tps:.1}")
    }
}

fn format_cache_rate(rate: f32) -> String {
    if !rate.is_finite() {
        return "—".to_owned();
    }
    format!("{:.0}%", rate.clamp(0.0, 1.0) * 100.0)
}

/// 面板标题栏里的上下文占用环；没有模型上限元数据时不渲染。
#[component]
fn ContextUsage(agent: Memo<Agent>) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let usage = Memo::new(move |_| {
        let agent = agent.get();
        let context_limit = app
            .providers
            .with(|providers| {
                providers
                    .iter()
                    .find(|provider| provider.id == agent.provider_id)
                    .and_then(|provider| {
                        provider
                            .models
                            .iter()
                            .find(|model| model.id == agent.model_id)
                    })
                    .map(|model| model.context_limit)
            })
            .filter(|limit| *limit > 0)?;
        Some((agent.context_size.max(0), context_limit))
    });
    let percent = Memo::new(move |_| {
        usage
            .get()
            .map_or(0.0, |(used, limit)| context_usage_percent(used, limit))
    });
    let describe = move || {
        usage
            .get()
            .map(|(used, limit)| {
                format!(
                    "上下文占用 {}（{used} / {limit} tokens）",
                    context_percent_label(percent.get())
                )
            })
            .unwrap_or_default()
    };
    view! {
        <span
            class=move || {
                let percent = percent.get();
                if percent >= 90.0 {
                    "context-usage is-critical"
                } else if percent >= 70.0 {
                    "context-usage is-warning"
                } else {
                    "context-usage"
                }
            }
            hidden=move || usage.get().is_none()
            title=describe
            aria_label=describe
        >
            <svg viewBox="0 0 24 24">
                <circle class="context-usage-track" cx="12" cy="12" r="9" />
                <circle
                    class="context-usage-value"
                    cx="12"
                    cy="12"
                    r="9"
                    transform="rotate(-90 12 12)"
                    stroke-dasharray=move || context_ring_dasharray(percent.get())
                />
            </svg>
            <span class="context-usage-percent">{move || context_percent_label(percent.get())}</span>
        </span>
    }
}

fn context_usage_percent(used: i64, limit: i32) -> f64 {
    if limit <= 0 {
        return 0.0;
    }
    used.max(0) as f64 / f64::from(limit) * 100.0
}

fn context_ring_dasharray(percent: f64) -> String {
    let filled = percent.clamp(0.0, 100.0) / 100.0 * CONTEXT_RING_CIRCUMFERENCE;
    format!("{filled:.2} {:.2}", CONTEXT_RING_CIRCUMFERENCE - filled)
}

fn context_percent_label(percent: f64) -> String {
    let value = if percent > 0.0 {
        (percent.floor() as i64).max(1)
    } else {
        0
    };
    format!("{value}%")
}

#[derive(Clone)]
struct PendingAttachment {
    key: String,
    file: web_sys::File,
    preview_url: Option<String>,
    webp_preview: Option<web_sys::Blob>,
    preview_pending: bool,
}

fn add_pending_attachments(
    app: AppState,
    agent: Agent,
    attachments: RwSignal<Vec<PendingAttachment>>,
    files: impl IntoIterator<Item = web_sys::File>,
) -> usize {
    let mut added = 0;
    let mut preview_jobs = Vec::new();
    attachments.update(|attachments| {
        for file in files {
            if let Err(error) = crate::attachments::validate_attachment(
                &app.providers.get_untracked(),
                &agent,
                &file,
            ) {
                app.toast(error, true);
                continue;
            }
            let preview_url = match super::media::blob_object_url(&file, &file.type_()) {
                Ok(url) => Some(url),
                Err(error) => {
                    leptos::logging::error!("创建待发送附件预览失败：{error:?}");
                    None
                }
            };
            let key = format!(
                "{}-{}-{}",
                file.name(),
                file.last_modified(),
                js_sys::Math::random()
            );
            let preview_pending = crate::attachments::should_generate_preview(&file);
            if preview_pending {
                preview_jobs.push((key.clone(), file.clone()));
            }
            attachments.push(PendingAttachment {
                key,
                file,
                preview_url,
                webp_preview: None,
                preview_pending,
            });
            added += 1;
        }
    });
    for (key, file) in preview_jobs {
        let name = file.name();
        crate::attachments::spawn_webp_preview(file, move |result| {
            let exists =
                attachments.with_untracked(|files| files.iter().any(|file| file.key == key));
            if !exists {
                return;
            }
            match result {
                Ok(preview) => attachments.update(|files| {
                    if let Some(file) = files.iter_mut().find(|file| file.key == key) {
                        file.webp_preview = Some(preview);
                        file.preview_pending = false;
                    }
                }),
                Err(error) => {
                    attachments.update(|files| {
                        if let Some(file) = files.iter_mut().find(|file| file.key == key) {
                            file.preview_pending = false;
                        }
                    });
                    app.toast(
                        format!("无法为 {name} 生成 WebP 预览，将只上传原文件：{error}"),
                        true,
                    );
                }
            }
        });
    }
    added
}

fn remove_pending_attachment(attachments: RwSignal<Vec<PendingAttachment>>, key: &str) {
    let removed = attachments.with_untracked(|files| {
        files
            .iter()
            .find(|file| file.key == key)
            .and_then(|file| file.preview_url.clone())
    });
    attachments.update(|files| files.retain(|file| file.key != key));
    if let Some(url) = removed {
        let _ = web_sys::Url::revoke_object_url(&url);
    }
}

fn revoke_attachment_url(attachment: &PendingAttachment) {
    if let Some(url) = &attachment.preview_url {
        let _ = web_sys::Url::revoke_object_url(url);
    }
}

fn preview_pending_attachment(app: AppState, attachment: &PendingAttachment) {
    let file = attachment.file.clone();
    let mime = file.type_();
    match super::media::blob_object_url(&file, &mime) {
        Ok(url) => app
            .modal
            .set(Some(Modal::Preview(crate::models::AttachmentPreview {
                name: file.name(),
                mime,
                size: file.size() as u64,
                url,
                revoke_on_close: true,
            }))),
        Err(error) => app.toast(format!("无法创建附件预览：{error:?}"), true),
    }
}

fn make_sender(
    app: AppState,
    agent_id: String,
    draft: RwSignal<String>,
    attachments: RwSignal<Vec<PendingAttachment>>,
    sending: RwSignal<bool>,
    compose_error: RwSignal<Option<String>>,
    textarea: NodeRef<html::Textarea>,
) -> Rc<dyn Fn()> {
    Rc::new(move || {
        if sending.get_untracked() {
            return;
        }
        let text = draft.get_untracked();
        if text.trim().is_empty() {
            return;
        }
        if attachments.with_untracked(|files| files.iter().any(|file| file.preview_pending)) {
            compose_error.set(Some("图片 WebP 预览仍在生成，请稍候".to_owned()));
            return;
        }
        let files = attachments.get_untracked();
        let Some(agent) = app
            .agents
            .get_untracked()
            .into_iter()
            .find(|agent| agent.id == agent_id)
        else {
            compose_error.set(Some("找不到当前 Agent，无法校验附件".to_owned()));
            return;
        };
        for attachment in &files {
            if let Err(error) = crate::attachments::validate_attachment(
                &app.providers.get_untracked(),
                &agent,
                &attachment.file,
            ) {
                compose_error.set(Some(error));
                return;
            }
        }
        let sent_keys: Vec<String> = files.iter().map(|file| file.key.clone()).collect();
        let sent_urls: Vec<String> = files
            .iter()
            .filter_map(|file| file.preview_url.clone())
            .collect();
        let outgoing: Vec<crate::attachments::OutgoingAttachment> = files
            .into_iter()
            .map(|file| crate::attachments::OutgoingAttachment {
                file: file.file,
                preview: file.webp_preview,
            })
            .collect();
        sending.set(true);
        compose_error.set(None);
        let agent_id = agent_id.clone();
        spawn_local(async move {
            match api::message_agent(&agent_id, &text, &outgoing).await {
                Ok(()) => {
                    if draft.get_untracked() == text {
                        draft.set(String::new());
                    }
                    attachments.update(|remaining| {
                        remaining.retain(|file| !sent_keys.contains(&file.key));
                    });
                    for url in sent_urls {
                        let _ = web_sys::Url::revoke_object_url(&url);
                    }
                    if let Some(textarea) = textarea.get() {
                        let _ = textarea.focus();
                    }
                }
                Err(error) => {
                    compose_error.set(Some(error.to_string()));
                    app.toast(format!("消息发送失败：{error}"), true);
                }
            }
            sending.set(false);
        });
    })
}

fn start_agent_listener(
    conversation: Conversation,
    disposed: Arc<AtomicBool>,
    abort: Rc<RefCell<Option<AbortController>>>,
) {
    spawn_local(async move {
        let mut retry_delay = 400;
        loop {
            if disposed.load(Ordering::Relaxed) {
                break;
            }
            conversation
                .connection
                .set(crate::models::ConnectionStatus::Reconnecting);
            let controller = match AbortController::new() {
                Ok(controller) => controller,
                Err(error) => {
                    conversation
                        .stream_error
                        .set(Some(format!("无法创建取消句柄：{error:?}")));
                    break;
                }
            };
            *abort.borrow_mut() = Some(controller.clone());
            let connection = match SseConnection::connect_cancellable(
                "/agent/listen-agent-event",
                &serde_json::json!({ "agent_id": conversation.agent_id }),
                &controller,
            )
            .await
            {
                Ok(connection) => connection,
                Err(error) => {
                    conversation
                        .stream_error
                        .set(Some(format!("事件连接失败：{error}")));
                    conversation
                        .connection
                        .set(crate::models::ConnectionStatus::Offline);
                    retry_delay = wait_before_retry(retry_delay, &disposed).await;
                    if disposed.load(Ordering::Relaxed) {
                        break;
                    }
                    continue;
                }
            };

            // 响应头返回表示订阅已经建立。读取任务先运行，再取快照，事件不会遗漏。
            let (sender, mut receiver) = mpsc::unbounded();
            spawn_local(connection.pump(sender));
            let snapshot = api::get_snapshot(&conversation.agent_id).await;
            let (pending, receiver_open) = drain_receiver(&mut receiver);
            match snapshot {
                Ok(snapshot) => {
                    conversation.apply_snapshot(snapshot);
                    let events = decode_bootstrap_events(&conversation, pending);
                    conversation.merge_bootstrap_events(events);
                    conversation
                        .connection
                        .set(crate::models::ConnectionStatus::Connected);
                    conversation.stream_error.set(None);
                    retry_delay = 400;
                }
                Err(error) => {
                    conversation
                        .stream_error
                        .set(Some(format!("快照加载失败：{error}")));
                    conversation
                        .connection
                        .set(crate::models::ConnectionStatus::Offline);
                    controller.abort();
                    drop(receiver);
                    retry_delay = wait_before_retry(retry_delay, &disposed).await;
                    if disposed.load(Ordering::Relaxed) {
                        break;
                    }
                    continue;
                }
            }

            let mut closed_error = if receiver_open {
                None
            } else {
                Some("事件流在初始化期间关闭".to_owned())
            };
            if receiver_open {
                while let Some(item) = receiver.next().await {
                    if disposed.load(Ordering::Relaxed) {
                        break;
                    }
                    match item {
                        SseItem::Event(value) => decode_and_apply(&conversation, value),
                        SseItem::Closed(error) => {
                            closed_error = Some(
                                error
                                    .map(|error| error.to_string())
                                    .unwrap_or_else(|| "事件流已关闭".to_owned()),
                            );
                            break;
                        }
                    }
                }
            }
            if disposed.load(Ordering::Relaxed) {
                break;
            }
            conversation
                .connection
                .set(crate::models::ConnectionStatus::Offline);
            if let Some(error) = closed_error {
                conversation
                    .stream_error
                    .set(Some(format!("{error}，将重新同步快照")));
            }
            retry_delay = wait_before_retry(retry_delay, &disposed).await;
        }
    });
}

fn decode_bootstrap_events(conversation: &Conversation, items: Vec<SseItem>) -> Vec<AgentEvent> {
    let mut events = Vec::new();
    for item in items {
        match item {
            SseItem::Event(value) => match serde_json::from_value(value) {
                Ok(event) => events.push(event),
                Err(error) => conversation
                    .stream_error
                    .set(Some(format!("无法识别 Agent 事件：{error}"))),
            },
            SseItem::Closed(_) => {}
        }
    }
    events
}

fn decode_and_apply(conversation: &Conversation, value: Value) {
    match serde_json::from_value(value) {
        Ok(event) => conversation.apply_live_event(event),
        Err(error) => conversation
            .stream_error
            .set(Some(format!("无法识别 Agent 事件：{error}"))),
    }
}

async fn wait_before_retry(delay: u32, disposed: &AtomicBool) -> u32 {
    TimeoutFuture::new(delay).await;
    if disposed.load(Ordering::Relaxed) {
        60_000
    } else {
        (delay * 2).min(5_000)
    }
}

trait ActorStateCss {
    fn css_class(self) -> &'static str;
}

impl ActorStateCss for ActorState {
    fn css_class(self) -> &'static str {
        match self {
            ActorState::NoActor => "idle",
            ActorState::Running => "running",
            ActorState::Pausing | ActorState::Stopping => "transition",
            ActorState::Paused | ActorState::Stopped => "paused",
        }
    }
}

#[component]
fn MessageCard(message: Arc<Message>, inbox: bool) -> impl IntoView {
    let class = match message.message_type {
        MessageType::System => "message-card system-message",
        MessageType::User => "message-card user-message",
        MessageType::Cot => "message-card cot-message",
        MessageType::Output => "message-card output-message",
        MessageType::ToolCall => "message-card tool-message",
        MessageType::ToolResult => "message-card tool-result-message",
    };
    let label = match message.message_type {
        MessageType::System => "系统",
        MessageType::User => "你",
        MessageType::Cot => "思考过程",
        MessageType::Output => "Agent",
        MessageType::ToolCall => message.tool_name.as_deref().unwrap_or("工具调用"),
        MessageType::ToolResult => "工具结果",
    };
    let text = match message.message_type {
        MessageType::ToolCall => message.tool_arguments.clone().unwrap_or_default(),
        _ => message.text.clone().unwrap_or_default(),
    };
    let markdown = matches!(message.message_type, MessageType::Output | MessageType::Cot);
    let text_view = if markdown {
        view! { <div class="message-text markdown-message"><MarkdownView text=text.clone() /></div> }.into_any()
    } else {
        view! { <div class="message-text">{text.clone()}</div> }.into_any()
    };
    let tool_id = message.tool_call_id.clone();
    let time = format_time(message.created_at);
    let has_cut_in = RwSignal::new(message.cut_in);
    let cutting_in = RwSignal::new(false);
    let cut_in_error = RwSignal::new(None::<String>);
    let can_cut_in = inbox && message.message_type == MessageType::User;
    let message_id = message.id;
    let cut_in_button = can_cut_in.then(|| {
        view! {
            <button
                type="button"
                class="cut-in-button"
                aria_label="将这条消息插队"
                title="在当前工具轮次结束后优先处理"
                hidden=move || has_cut_in.get()
                disabled=move || cutting_in.get()
                on:click=move |_| {
                    if cutting_in.get_untracked() || has_cut_in.get_untracked() {
                        return;
                    }
                    cutting_in.set(true);
                    cut_in_error.set(None);
                    spawn_local(async move {
                        match api::user_message_cut_in(message_id).await {
                            Ok(()) => has_cut_in.set(true),
                            Err(error) => {
                                cut_in_error.set(Some(format!("插队失败：{error}")));
                            }
                        }
                        cutting_in.set(false);
                    });
                }
            >{move || if cutting_in.get() { "插队中…" } else { "插队" }}</button>
        }
    });
    let cut_in_error_view = can_cut_in.then(|| {
        view! {
            <div class="message-action-error" hidden=move || cut_in_error.get().is_none()>
                {move || cut_in_error.get().unwrap_or_default()}
            </div>
        }
    });
    let content = view! {
        <div class="message-meta">
            <span>{label}</span>
            {inbox.then_some(view! {
                <em>{move || if has_cut_in.get() { "将插队" } else { "排队中" }}</em>
            })}
            {cut_in_button}
            <time>{time}</time>
        </div>
        {tool_id.map(|id| view! { <code class="tool-call-id">{id}</code> })}
        {text_view}
        <MediaList medias=message.medias.clone() />
        {cut_in_error_view}
    };
    let dom_message_id = message.id.to_string();
    let dom_inbox = inbox.to_string();
    if message.message_type == MessageType::Cot {
        view! {
            <details class=class data-message-id=dom_message_id data-inbox=dom_inbox>
                <summary>"思考过程 · 点击展开"</summary>
                {content}
            </details>
        }
        .into_any()
    } else {
        view! {
            <article class=class data-message-id=dom_message_id data-inbox=dom_inbox>
                {content}
            </article>
        }
        .into_any()
    }
}

fn format_time(timestamp: i64) -> String {
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(timestamp as f64));
    format!("{:02}:{:02}", date.get_hours(), date.get_minutes())
}

#[cfg(test)]
mod tests {
    use super::{
        CONTEXT_RING_CIRCUMFERENCE, context_percent_label, context_ring_dasharray,
        context_usage_percent, format_cache_rate, format_tps, has_child_agents,
    };
    use crate::models::{ActorState, Agent, Format, NetworkParameter, Preset};

    fn agent(id: &str, parent_id: Option<&str>, archived: bool) -> Agent {
        Agent {
            id: id.to_owned(),
            parent_id: parent_id.map(str::to_owned),
            name: id.to_owned(),
            cwd: "C:\\project".to_owned(),
            auto_mode: false,
            provider_id: "provider".to_owned(),
            model_id: "model".to_owned(),
            format: Format::OpenAIChatCompletions,
            preset: Preset::Medium,
            network_parameter: NetworkParameter::default(),
            network_error_retry: 0,
            server_error_retry: 0,
            malformed_output_retry: 0,
            context_size: 0,
            latest_tps: 0,
            latest_cache_hit_rate: 0.0,
            cache_heartbeat_interval: 0,
            cache_heartbeat_minimal_context: 0,
            last_inference_request_time: None,
            last_cache_heartbeat_time: None,
            max_cache_heartbeat_time: None,
            initial_tools: Vec::new(),
            actor_running: false,
            archived,
            actor_state: ActorState::NoActor,
            error: None,
            created_at: 0,
        }
    }

    #[test]
    fn context_usage_ring_tracks_ratio_and_clamps() {
        assert_eq!(context_usage_percent(0, 1000), 0.0);
        assert_eq!(context_usage_percent(500, 1000), 50.0);
        assert_eq!(context_usage_percent(1500, 1000), 150.0);
        assert_eq!(context_usage_percent(10, 0), 0.0);

        assert_eq!(
            context_ring_dasharray(0.0),
            format!("0.00 {:.2}", CONTEXT_RING_CIRCUMFERENCE)
        );
        assert_eq!(
            context_ring_dasharray(100.0),
            format!("{:.2} 0.00", CONTEXT_RING_CIRCUMFERENCE)
        );
        assert_eq!(context_ring_dasharray(150.0), context_ring_dasharray(100.0));

        assert_eq!(context_percent_label(0.0), "0%");
        assert_eq!(context_percent_label(0.2), "1%");
        assert_eq!(context_percent_label(42.9), "42%");
        assert_eq!(context_percent_label(150.0), "150%");
    }

    #[test]
    fn inference_stats_format_compact_values() {
        assert_eq!(format_tps(42.4), "42");
        assert_eq!(format_tps(9.86), "9.9");
        assert_eq!(format_tps(-1.0), "—");
        assert_eq!(format_cache_rate(0.873), "87%");
        assert_eq!(format_cache_rate(0.0), "0%");
        assert_eq!(format_cache_rate(f32::NAN), "—");
    }

    #[test]
    fn direct_children_block_deletion_regardless_of_their_archive_state() {
        let agents = vec![
            agent("parent", None, true),
            agent("active-child", Some("parent"), false),
            agent("archived-child", Some("parent"), true),
            agent("grandchild", Some("active-child"), true),
            agent("other", None, true),
        ];
        assert!(has_child_agents(&agents, "parent"));
        assert!(has_child_agents(&agents, "active-child"));
        assert!(!has_child_agents(&agents, "archived-child"));
        assert!(!has_child_agents(&agents, "other"));
        assert!(!has_child_agents(&agents, "missing"));
        assert!(!has_child_agents(&[], "parent"));
    }
}
