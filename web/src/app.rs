use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use futures_channel::mpsc;
use futures_util::StreamExt;
use gloo_timers::future::TimeoutFuture;
use leptos::{prelude::*, task::spawn_local};
use serde_json::Value;

use crate::{
    api::{self, SseConnection, SseItem, drain_receiver},
    components::{agent_panel::AgentPanel, dialogs::ModalRoot},
    markdown::diagram,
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
    CacheHeartbeat(Agent),
    UsageStatistics,
    Preview(AttachmentPreview),
    Diagram {
        svg: String,
        source: String,
        natural_width: f64,
    },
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
    diagram::set_preview_handler(Rc::new(move |svg, source, natural_width| {
        app.modal.set(Some(Modal::Diagram {
            svg,
            source,
            natural_width,
        }));
    }));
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
    let collapsed_agents = RwSignal::new(HashSet::<String>::new());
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
                <div class="agent-list-heading"><span>"AGENTS"</span><small>{move || app.agents.with(|agents| agents.len())}</small></div>
                <nav class="agent-list">
                    <AgentTreeList
                        collapsed=collapsed_agents
                        on_open={move || sidebar_open.set(false)}
                    />
                    <div class="sidebar-empty" hidden=move || app.agents.with(|agents| !agents.is_empty())>
                        <span>"还没有 Agent"</span>
                        <button hidden=move || !app.presets.with(|presets| presets.is_empty()) on:click=move |_| app.modal.set(Some(Modal::PresetForm(None)))>"先创建预设"</button>
                    </div>
                </nav>
                <div class="sidebar-footer">
                    <div class="server-state">
                        <span class=move || format!("connection-pulse is-{:?}", app.server_status.get()).to_lowercase()></span>
                        <div><strong>{move || app.server_status.get().label()}</strong><small>"127.0.0.1:4000"</small></div>
                    </div>
                    <div class="sidebar-footer-actions">
                        <button class="icon-button" title="用量统计" aria_label="用量统计" on:click=move |_| app.modal.set(Some(Modal::UsageStatistics))>
                            <svg viewBox="0 0 20 20"><path d="M4 16V9M10 16V4M16 16v-5"/></svg>
                        </button>
                        <button class="icon-button" title="编辑器设置" aria_label="编辑器设置" on:click=move |_| app.modal.set(Some(Modal::Settings))>
                            <svg viewBox="0 0 20 20"><path d="M10 7a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z"/><path d="m3 10 1.5-1 .5-2 2-.5 1.5-2h3l1.5 2 2 .5.5 2 1.5 1-1.5 2-.5 2-2 .5-1.5 2h-3l-1.5-2-2-.5-.5-2Z"/></svg>
                        </button>
                    </div>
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

#[derive(Clone, Debug)]
struct AgentTreeRow {
    agent: Agent,
    depth: usize,
    has_children: bool,
    is_collapsed: bool,
}

fn visible_agent_rows(agents: &[Agent], collapsed: &HashSet<String>) -> Vec<AgentTreeRow> {
    fn visit(
        agent: &Agent,
        depth: usize,
        children: &HashMap<String, Vec<Agent>>,
        collapsed: &HashSet<String>,
        visited: &mut HashSet<String>,
        rows: &mut Vec<AgentTreeRow>,
    ) {
        if !visited.insert(agent.id.clone()) {
            return;
        }
        let child_nodes = children.get(&agent.id).cloned().unwrap_or_default();
        let is_collapsed = collapsed.contains(&agent.id);
        rows.push(AgentTreeRow {
            agent: agent.clone(),
            depth,
            has_children: !child_nodes.is_empty(),
            is_collapsed,
        });
        for child in child_nodes {
            if is_collapsed {
                mark_subtree(&child, children, visited);
            } else {
                visit(
                    &child,
                    depth.saturating_add(1),
                    children,
                    collapsed,
                    visited,
                    rows,
                );
            }
        }
    }

    fn mark_subtree(
        agent: &Agent,
        children: &HashMap<String, Vec<Agent>>,
        visited: &mut HashSet<String>,
    ) {
        if !visited.insert(agent.id.clone()) {
            return;
        }
        if let Some(child_nodes) = children.get(&agent.id) {
            for child in child_nodes {
                mark_subtree(child, children, visited);
            }
        }
    }

    // 归档状态不再拆分列表：父级归档后子级仍留在同一棵树里，层级关系不会断裂。
    let ids: HashSet<_> = agents.iter().map(|agent| agent.id.clone()).collect();
    let mut roots = Vec::new();
    let mut children: HashMap<String, Vec<Agent>> = HashMap::new();
    for agent in agents {
        if let Some(parent_id) = agent
            .parent_id
            .as_ref()
            .filter(|parent_id| **parent_id != agent.id && ids.contains(*parent_id))
        {
            children
                .entry(parent_id.clone())
                .or_default()
                .push(agent.clone());
        } else {
            roots.push(agent.clone());
        }
    }

    let mut rows = Vec::new();
    let mut visited = HashSet::new();
    for root in &roots {
        visit(root, 0, &children, collapsed, &mut visited, &mut rows);
    }
    // 损坏数据中的循环引用没有根；兜底遍历保证每个 Agent 仍恰好出现一次。
    for agent in agents {
        if !visited.contains(&agent.id) {
            visit(agent, 0, &children, collapsed, &mut visited, &mut rows);
        }
    }
    rows
}

#[component]
fn AgentTreeList(
    collapsed: RwSignal<HashSet<String>>,
    on_open: impl Fn() + Clone + Send + Sync + 'static,
) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    view! {
        {move || {
            visible_agent_rows(&app.agents.get(), &collapsed.get())
                .into_iter()
                .map(|row| {
                    let toggle_id = row.agent.id.clone();
                    let toggle_label = format!(
                        "{} {}",
                        if row.is_collapsed { "展开" } else { "折叠" },
                        row.agent.name
                    );
                    let toggle = if row.has_children {
                        view! {
                            <button
                                class="agent-tree-toggle"
                                class:is-collapsed=row.is_collapsed
                                aria_expanded=(!row.is_collapsed).to_string()
                                aria_label=toggle_label
                                on:click=move |_| collapsed.update(|items| {
                                    if !items.remove(&toggle_id) {
                                        items.insert(toggle_id.clone());
                                    }
                                })
                            >"›"</button>
                        }
                        .into_any()
                    } else {
                        view! { <span class="agent-tree-toggle-placeholder" aria_hidden="true"></span> }
                            .into_any()
                    };
                    view! {
                        <div class="agent-tree-row" style=format!("--agent-depth: {}", row.depth)>
                            {toggle}
                            <AgentListItem agent={row.agent} on_open={on_open.clone()} />
                        </div>
                    }
                    .into_any()
                })
                .collect_view()
        }}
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
    let archived = agent.archived;
    view! {
        <button class="agent-list-item" class:open=is_open class:archived=archived on:click=move |_| open()>
            <span class=format!("status-dot actor-{}", actor_css(agent.actor_state))></span>
            <span class="agent-list-copy"><strong>{agent.name}</strong><small>{short_model(&agent.model_id)}</small></span>
            {archived.then(|| view! { <span class="archived-badge">"已归档"</span> })}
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ActorState, Format, NetworkParameter, Preset};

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
    fn tree_is_preorder_even_when_parents_arrive_after_children() {
        let agents = vec![
            agent("grandchild", Some("child"), false),
            agent("root", None, false),
            agent("child", Some("root"), false),
            agent("other", None, false),
        ];
        let rows = visible_agent_rows(&agents, &HashSet::new());
        assert_eq!(
            rows.iter()
                .map(|row| (row.agent.id.as_str(), row.depth))
                .collect::<Vec<_>>(),
            [("root", 0), ("child", 1), ("grandchild", 2), ("other", 0)]
        );
        assert!(rows[0].has_children);
        assert!(!rows[1].is_collapsed);
    }

    #[test]
    fn collapsed_subtrees_are_hidden_without_becoming_fallback_roots() {
        let agents = vec![
            agent("root", None, false),
            agent("child", Some("root"), false),
            agent("grandchild", Some("child"), false),
            agent("other", None, false),
        ];
        let collapsed = HashSet::from(["root".to_owned()]);
        let rows = visible_agent_rows(&agents, &collapsed);
        assert_eq!(
            rows.iter()
                .map(|row| row.agent.id.as_str())
                .collect::<Vec<_>>(),
            ["root", "other"]
        );
        assert!(rows[0].is_collapsed);
        assert_eq!(visible_agent_rows(&agents, &HashSet::new()).len(), 4);
    }

    #[test]
    fn archived_agents_keep_their_place_in_the_tree() {
        let agents = vec![
            agent("archived-parent", None, true),
            agent("active-child", Some("archived-parent"), false),
            agent("archived-child", Some("active-child"), true),
        ];
        let rows = visible_agent_rows(&agents, &HashSet::new());
        assert_eq!(
            rows.iter()
                .map(|row| (row.agent.id.as_str(), row.depth))
                .collect::<Vec<_>>(),
            [
                ("archived-parent", 0),
                ("active-child", 1),
                ("archived-child", 2)
            ]
        );
        assert_eq!(
            rows.iter()
                .map(|row| row.agent.archived)
                .collect::<Vec<_>>(),
            [true, false, true]
        );
    }

    #[test]
    fn orphans_and_cycles_never_hide_agents() {
        let agents = vec![
            agent("archived-parent", None, true),
            agent("active-child", Some("archived-parent"), false),
            agent("orphan", Some("missing"), false),
            agent("cycle-a", Some("cycle-b"), false),
            agent("cycle-b", Some("cycle-a"), false),
        ];
        let rows = visible_agent_rows(&agents, &HashSet::new());
        assert_eq!(
            rows.iter()
                .map(|row| (row.agent.id.as_str(), row.depth))
                .collect::<Vec<_>>(),
            [
                ("archived-parent", 0),
                ("active-child", 1),
                ("orphan", 0),
                ("cycle-a", 0),
                ("cycle-b", 1)
            ]
        );
        assert!(rows.iter().all(|row| row.depth <= 1));
    }
}
