use futures_channel::mpsc;
use futures_util::StreamExt;
use gloo_timers::future::TimeoutFuture;
use leptos::{prelude::*, task::spawn_local};
use serde_json::Value;

use crate::{
    api::{self, SseConnection, SseItem, drain_receiver},
    components::{agent_panel::AgentPanel, dialogs::ModalRoot},
    models::{Agent, AgentPreset, AttachmentPreview, ConnectionStatus, Provider, ServerEvent},
    settings::{self, EditorSettings},
};

#[derive(Clone)]
pub enum Modal {
    Settings,
    CreateAgent,
    Presets,
    PresetForm(Option<AgentPreset>),
    AgentConfig(Agent),
    Preview(AttachmentPreview),
}

#[derive(Clone)]
struct Toast {
    id: u64,
    message: String,
    is_error: bool,
}

#[derive(Clone, Copy)]
pub struct AppState {
    pub agents: RwSignal<Vec<Agent>>,
    pub presets: RwSignal<Vec<AgentPreset>>,
    pub providers: RwSignal<Vec<Provider>>,
    pub open_agents: RwSignal<Vec<String>>,
    pub settings: RwSignal<EditorSettings>,
    pub modal: RwSignal<Option<Modal>>,
    pub server_status: RwSignal<ConnectionStatus>,
    pub initialized: RwSignal<bool>,
    toasts: RwSignal<Vec<Toast>>,
}

impl AppState {
    fn new() -> Self {
        Self {
            agents: RwSignal::new(Vec::new()),
            presets: RwSignal::new(Vec::new()),
            providers: RwSignal::new(Vec::new()),
            open_agents: RwSignal::new(Vec::new()),
            settings: RwSignal::new(settings::load_settings()),
            modal: RwSignal::new(None),
            server_status: RwSignal::new(ConnectionStatus::Connecting),
            initialized: RwSignal::new(false),
            toasts: RwSignal::new(Vec::new()),
        }
    }

    pub fn open_agent(self, agent_id: String) {
        self.open_agents.update(|open| {
            if !open.contains(&agent_id) {
                open.push(agent_id);
            }
        });
    }

    pub fn close_agent(self, agent_id: &str) {
        self.open_agents
            .update(|open| open.retain(|id| id != agent_id));
    }

    pub fn upsert_agent(self, agent: Agent) {
        self.agents.update(|agents| {
            if let Some(existing) = agents.iter_mut().find(|item| item.id == agent.id) {
                *existing = agent;
            } else {
                agents.insert(0, agent);
            }
        });
    }

    pub fn toast(self, message: String, is_error: bool) {
        let id = (js_sys::Date::now() as u64) ^ (js_sys::Math::random() * 1_000_000.0) as u64;
        self.toasts.update(|toasts| {
            toasts.push(Toast {
                id,
                message,
                is_error,
            });
            if toasts.len() > 4 {
                toasts.remove(0);
            }
        });
        spawn_local(async move {
            TimeoutFuture::new(if is_error { 7_000 } else { 3_500 }).await;
            self.toasts
                .update(|toasts| toasts.retain(|toast| toast.id != id));
        });
    }
}

#[component]
pub fn App() -> impl IntoView {
    let app = AppState::new();
    provide_context(app);
    settings::clear_legacy_workspace_storage();
    settings::persist_settings(app.settings);
    start_server_listener(app);

    spawn_local(async move {
        match api::list_providers().await {
            Ok(providers) => app.providers.set(providers),
            Err(error) => app.toast(format!("Provider 加载失败：{error}"), true),
        }
    });
    spawn_local(async move {
        match api::list_presets().await {
            Ok(presets) => app.presets.set(presets),
            Err(error) => app.toast(format!("预设加载失败：{error}"), true),
        }
    });

    let keydown =
        leptos::leptos_dom::helpers::window_event_listener(leptos::ev::keydown, move |event| {
            if event.key() == "Escape" {
                app.modal.set(None);
            }
        });
    on_cleanup(move || keydown.remove());

    let sidebar_open = RwSignal::new(false);
    view! {
        <div class="app-shell">
            <aside class="sidebar" class:mobile-open=move || sidebar_open.get()>
                <div class="brand">
                    <div class="brand-mark"><span></span><span></span><span></span></div>
                    <div><strong>"ASSEMBORATORY"</strong><small>"AGENT WORKSPACE"</small></div>
                </div>
                <div class="sidebar-actions">
                    <button class="new-agent-button" on:click=move |_| app.modal.set(Some(Modal::CreateAgent))>
                        <svg viewBox="0 0 20 20"><path d="M10 4v12M4 10h12"/></svg>
                        "新建 Agent"
                    </button>
                    <button class="preset-button" title="管理 Agent 预设" on:click=move |_| app.modal.set(Some(Modal::Presets))>
                        <svg viewBox="0 0 20 20"><path d="M4 5h12M4 10h12M4 15h12"/><circle cx="7" cy="5" r="2"/><circle cx="13" cy="10" r="2"/><circle cx="8" cy="15" r="2"/></svg>
                    </button>
                </div>
                <div class="agent-list-heading"><span>"AGENTS"</span><small>{move || app.agents.with(|agents| agents.iter().filter(|agent| !agent.archived).count())}</small></div>
                <nav class="agent-list">
                    <For
                        each={move || app.agents.get().into_iter().filter(|agent| !agent.archived).collect::<Vec<_>>()}
                        key={|agent: &Agent| agent.id.clone()}
                        children={move |agent| view! { <AgentListItem agent={agent} on_open={move || sidebar_open.set(false)} /> }}
                    />
                    <div class="sidebar-empty" hidden=move || app.agents.with(|agents| agents.iter().any(|agent| !agent.archived))>
                        <span>"还没有活动中的 Agent"</span>
                        <button hidden=move || !app.presets.with(|presets| presets.is_empty()) on:click=move |_| app.modal.set(Some(Modal::PresetForm(None)))>"先创建预设"</button>
                    </div>
                </nav>
                <details class="archived-list">
                    <summary><span>"已归档"</span><small>{move || app.agents.with(|agents| agents.iter().filter(|agent| agent.archived).count())}</small></summary>
                    <For
                        each={move || app.agents.get().into_iter().filter(|agent| agent.archived).collect::<Vec<_>>()}
                        key={|agent: &Agent| agent.id.clone()}
                        children={move |agent| view! { <AgentListItem agent={agent} on_open={move || sidebar_open.set(false)} /> }}
                    />
                </details>
                <div class="sidebar-footer">
                    <div class="server-state">
                        <span class=move || format!("connection-pulse is-{:?}", app.server_status.get()).to_lowercase()></span>
                        <div><strong>{move || app.server_status.get().label()}</strong><small>"127.0.0.1:4000"</small></div>
                    </div>
                    <button class="icon-button" title="编辑器设置" aria_label="编辑器设置" on:click=move |_| app.modal.set(Some(Modal::Settings))>
                        <svg viewBox="0 0 20 20"><path d="M10 7a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z"/><path d="m3 10 1.5-1 .5-2 2-.5 1.5-2h3l1.5 2 2 .5.5 2 1.5 1-1.5 2-.5 2-2 .5-1.5 2h-3l-1.5-2-2-.5-.5-2Z"/></svg>
                    </button>
                </div>
            </aside>
            <button class="mobile-scrim" aria_label="关闭导航" hidden=move || !sidebar_open.get() on:click=move |_| sidebar_open.set(false)></button>

            <main class="workspace">
                <header class="workspace-header">
                    <button class="icon-button mobile-menu" aria_label="打开导航" on:click=move |_| sidebar_open.set(true)><svg viewBox="0 0 20 20"><path d="M3 5h14M3 10h14M3 15h14"/></svg></button>
                    <div><h1>"并行工作台"</h1><p>{move || if app.server_status.get() == ConnectionStatus::Connected { "独立上下文，共享一个视野" } else { "正在与服务器同步…" }}</p></div>
                    <div class="workspace-summary"><span>{move || app.open_agents.with(|open| open.len())}</span><small>"个分屏"</small></div>
                    <button class="header-settings" on:click=move |_| app.modal.set(Some(Modal::Settings))><svg viewBox="0 0 20 20"><path d="M4 5h12M4 10h12M4 15h12"/></svg><span>"输入设置"</span></button>
                </header>
                <Show when=move || app.initialized.get() fallback=move || view! { <div class="workspace-loading"><span class="loader"></span><p>"正在恢复工作区…"</p></div> }>
                    <Show
                        when=move || !app.open_agents.with(|open| open.is_empty())
                        fallback=move || view! { <WorkspaceWelcome /> }
                    >
                        <div class="panes-viewport">
                            <div class="panes">
                                <For
                                    each=move || app.open_agents.get()
                                    key=|agent_id| agent_id.clone()
                                    children=move |agent_id| {
                                        let agent = app.agents.get_untracked().into_iter().find(|agent| agent.id == agent_id);
                                        agent.map(|agent| view! { <AgentPanel agent /> }.into_any()).unwrap_or_else(|| ().into_any())
                                    }
                                />
                            </div>
                        </div>
                    </Show>
                </Show>
            </main>
            <ModalRoot />
            <div class="toast-region" aria_live="polite">
                <For each=move || app.toasts.get() key=|toast| toast.id children=move |toast| view! { <div class="toast" class:error=toast.is_error><span></span><p>{toast.message}</p></div> } />
            </div>
        </div>
    }
}

#[component]
fn AgentListItem(agent: Agent, on_open: impl Fn() + Clone + 'static) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let id = agent.id.clone();
    let is_open = move || app.open_agents.with(|open| open.contains(&id));
    let open_id = agent.id.clone();
    let open = move || {
        app.open_agent(open_id.clone());
        on_open();
    };
    view! {
        <button class="agent-list-item" class:open=is_open on:click=move |_| open()>
            <span class=format!("status-dot actor-{}", actor_css(agent.actor_state))></span>
            <span class="agent-list-copy"><strong>{agent.name}</strong><small>{short_model(&agent.model_id)}</small></span>
            <span class="open-indicator">"↗"</span>
        </button>
    }
}

#[component]
fn WorkspaceWelcome() -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    view! {
        <div class="workspace-welcome">
            <div class="welcome-art"><div></div><div></div><div></div><span>"A"</span></div>
            <p class="eyebrow">"YOUR AGENT ASSEMBLY LINE"</p>
            <h2>"把不同的思路，放在同一张桌面上。"</h2>
            <p class="welcome-description">"从左侧打开 Agent，即可创建独立分屏。窗口保留最小宽度，任务再多也能横向浏览，不会挤成难以阅读的小列。"</p>
            <div class="welcome-actions"><button class="button primary" on:click=move |_| app.modal.set(Some(Modal::CreateAgent))>"新建 Agent"</button><button class="button ghost" on:click=move |_| app.modal.set(Some(Modal::Presets))>"管理预设"</button></div>
            <div class="shortcut-hint"><kbd>"Ctrl"</kbd><span>"+"</span><kbd>"Enter"</kbd><span>"发送 · Enter 换行 · 可在设置中修改"</span></div>
        </div>
    }
}

fn start_server_listener(app: AppState) {
    spawn_local(async move {
        let mut retry_delay = 400;
        let mut reported_connect_error = false;
        loop {
            app.server_status.set(ConnectionStatus::Reconnecting);
            let connection = match SseConnection::connect_empty("/server/listen-server-event").await
            {
                Ok(connection) => connection,
                Err(error) => {
                    app.server_status.set(ConnectionStatus::Offline);
                    if !app.initialized.get_untracked() && !reported_connect_error {
                        app.toast(format!("无法连接服务端：{error}"), true);
                        reported_connect_error = true;
                    }
                    TimeoutFuture::new(retry_delay).await;
                    retry_delay = (retry_delay * 2).min(5_000);
                    continue;
                }
            };
            let (sender, mut receiver) = mpsc::unbounded();
            spawn_local(connection.pump(sender));
            match api::list_agents().await {
                Ok(agents) => {
                    let valid_ids: Vec<String> =
                        agents.iter().map(|agent| agent.id.clone()).collect();
                    app.agents.set(agents);
                    app.open_agents
                        .update(|open| open.retain(|id| valid_ids.contains(id)));
                    app.initialized.set(true);
                    app.server_status.set(ConnectionStatus::Connected);
                    reported_connect_error = false;
                    retry_delay = 400;
                }
                Err(error) => {
                    app.server_status.set(ConnectionStatus::Offline);
                    app.toast(format!("Agent 列表加载失败：{error}"), true);
                    drop(receiver);
                    TimeoutFuture::new(retry_delay).await;
                    retry_delay = (retry_delay * 2).min(5_000);
                    continue;
                }
            }

            let (pending, _) = drain_receiver(&mut receiver);
            for item in pending {
                if let SseItem::Event(value) = item {
                    apply_server_event(app, value);
                }
            }
            while let Some(item) = receiver.next().await {
                match item {
                    SseItem::Event(value) => apply_server_event(app, value),
                    SseItem::Closed(_) => break,
                }
            }
            app.server_status.set(ConnectionStatus::Offline);
            TimeoutFuture::new(retry_delay).await;
            retry_delay = (retry_delay * 2).min(5_000);
        }
    });
}

fn apply_server_event(app: AppState, value: Value) {
    let event = match serde_json::from_value::<ServerEvent>(value) {
        Ok(event) => event,
        Err(error) => {
            leptos::logging::error!("无法识别服务器事件：{error}");
            return;
        }
    };
    match event {
        ServerEvent::Shutdown => {
            app.server_status.set(ConnectionStatus::Offline);
            app.toast("服务端正在关闭".to_owned(), true);
        }
        ServerEvent::AgentCreate { agent } | ServerEvent::AgentUpdate { agent } => {
            app.upsert_agent(agent)
        }
        ServerEvent::AgentDelete { agent_id } => {
            app.agents
                .update(|agents| agents.retain(|agent| agent.id != agent_id));
            app.close_agent(&agent_id);
        }
    }
}

fn actor_css(state: crate::models::ActorState) -> &'static str {
    use crate::models::ActorState;
    match state {
        ActorState::NoActor => "idle",
        ActorState::Running => "running",
        ActorState::Pausing | ActorState::Stopping => "transition",
        ActorState::Paused | ActorState::Stopped => "paused",
    }
}

fn short_model(model_id: &str) -> String {
    model_id
        .rsplit('/')
        .next()
        .unwrap_or(model_id)
        .replace("-flash", "")
}
