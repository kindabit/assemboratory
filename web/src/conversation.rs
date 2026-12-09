use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    rc::{Rc, Weak},
    sync::Arc,
};

use leptos::{html, prelude::*};

use crate::{
    api::request_animation_frame,
    markdown::MarkdownRenderer,
    models::{
        AgentEvent, AgentSnapshot, AsyncToolCallInfo, ConnectionStatus, Message, MessageType,
        ModelDelta, ModelUsage, PendingInteraction,
    },
};

const FRAME_INTERVAL_MS: f64 = 1000.0 / 30.0;
const HISTORY_PAGE_SIZE: usize = 20;
const TPS_WINDOW_MS: f64 = 2_000.0;
const TPS_MIN_SPAN_MS: f64 = 400.0;

type RenderCallback = Rc<dyn Fn()>;

fn now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|window| window.performance())
            .map_or_else(js_sys::Date::now, |performance| performance.now())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0.0
    }
}

/// 仅根据流式文本估算 token 数；推理结束后以服务端 usage 为准。
fn estimate_delta_tokens(delta: &ModelDelta) -> f64 {
    let text = match delta {
        ModelDelta::Cot(delta) => delta.text.as_str(),
        ModelDelta::Output(delta) => delta.text.as_str(),
        ModelDelta::ToolCallId { text, .. }
        | ModelDelta::ToolCallName { text, .. }
        | ModelDelta::ToolCallArguments { text, .. } => text.as_str(),
        ModelDelta::Usage(_) | ModelDelta::Finish(_) => return 0.0,
    };
    text.chars()
        .map(|character| if character.is_ascii() { 0.25 } else { 1.0 })
        .sum()
}

#[derive(Default)]
struct ThroughputWindow {
    samples: VecDeque<(f64, f64)>,
    tokens: f64,
}

impl ThroughputWindow {
    fn record(&mut self, now_ms: f64, tokens: f64) {
        if tokens <= 0.0 {
            return;
        }
        self.samples.push_back((now_ms, tokens));
        self.tokens += tokens;
        self.prune(now_ms);
    }

    fn prune(&mut self, now_ms: f64) {
        while let Some(&(sampled_at, tokens)) = self.samples.front() {
            if now_ms - sampled_at <= TPS_WINDOW_MS {
                break;
            }
            self.samples.pop_front();
            self.tokens -= tokens;
        }
        if self.samples.is_empty() {
            self.tokens = 0.0;
        }
    }

    fn tps(&self, now_ms: f64) -> Option<f64> {
        let &(first_sample, _) = self.samples.front()?;
        let span_ms = (now_ms - first_sample).max(TPS_MIN_SPAN_MS);
        Some(self.tokens * 1000.0 / span_ms)
    }
}

struct FrameScheduler {
    requested: bool,
    last_flush: f64,
    interval_ms: f64,
    jobs: HashMap<String, RenderCallback>,
}

impl Default for FrameScheduler {
    fn default() -> Self {
        Self {
            requested: false,
            last_flush: -FRAME_INTERVAL_MS,
            interval_ms: FRAME_INTERVAL_MS,
            jobs: HashMap::new(),
        }
    }
}

thread_local! {
    /// 所有 Agent 共用一个 rAF 泵；每个 pump 最多让每个 Agent 写一次 DOM。
    static FRAME_SCHEDULER: RefCell<FrameScheduler> = RefCell::new(FrameScheduler::default());
}

fn adjusted_frame_interval(current: f64, elapsed: f64) -> f64 {
    if elapsed > 12.0 {
        (current + 4.0).min(100.0)
    } else if elapsed < 6.0 {
        (current - 2.0).max(FRAME_INTERVAL_MS)
    } else {
        current
    }
}

fn request_scheduler_frame() {
    request_animation_frame(|timestamp| {
        let jobs = FRAME_SCHEDULER.with(|scheduler| {
            let mut scheduler = scheduler.borrow_mut();
            if timestamp - scheduler.last_flush < scheduler.interval_ms {
                request_scheduler_frame();
                return Vec::new();
            }
            scheduler.last_flush = timestamp;
            scheduler.requested = false;
            scheduler
                .jobs
                .drain()
                .map(|(_, callback)| callback)
                .collect()
        });
        let started = js_sys::Date::now();
        for callback in jobs {
            callback();
        }
        let elapsed = js_sys::Date::now() - started;
        FRAME_SCHEDULER.with(|scheduler| {
            let mut scheduler = scheduler.borrow_mut();
            scheduler.interval_ms = adjusted_frame_interval(scheduler.interval_ms, elapsed);
        });
    });
}

fn schedule_render(agent_id: &str, callback: &RenderCallback) {
    FRAME_SCHEDULER.with(|scheduler| {
        let mut scheduler = scheduler.borrow_mut();
        scheduler.jobs.insert(agent_id.to_owned(), callback.clone());
        if !scheduler.requested {
            scheduler.requested = true;
            request_scheduler_frame();
        }
    });
}

#[derive(Clone, Default)]
struct ToolCallBuffer {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Default)]
struct LiveState {
    pending_cot: String,
    pending_output: String,
    cot_md: MarkdownRenderer,
    output_md: MarkdownRenderer,
    tools: BTreeMap<i64, ToolCallBuffer>,
    tools_dirty: bool,
    usage: Option<ModelUsage>,
    usage_dirty: bool,
    finish: Option<String>,
    throughput: ThroughputWindow,
    throughput_dirty: bool,
    active: bool,
    has_content: bool,
    persisted_in_run: bool,
    completed_in_snapshot: bool,
}

#[derive(Clone)]
pub struct Conversation {
    pub agent_id: String,
    pub messages: RwSignal<Vec<Arc<Message>>>,
    pub inbox: RwSignal<Vec<Arc<Message>>>,
    pub async_tool_calls: RwSignal<Vec<Arc<AsyncToolCallInfo>>>,
    pub interactions: RwSignal<Vec<Arc<PendingInteraction>>>,
    pub connection: RwSignal<ConnectionStatus>,
    pub live_visible: RwSignal<bool>,
    pub live_note: RwSignal<String>,
    pub live_tps: RwSignal<Option<f64>>,
    pub stream_error: RwSignal<Option<String>>,
    pub history_loading: RwSignal<bool>,
    pub has_more_history: RwSignal<bool>,
    pub follow_output: Rc<Cell<bool>>,
    pub scroll_node: NodeRef<html::Div>,
    sync_generation: Rc<Cell<u64>>,
    live: Rc<RefCell<LiveState>>,
    nodes: LiveNodes,
    render_callback: RenderCallback,
}

impl Conversation {
    pub fn new(agent_id: String) -> Self {
        let live = Rc::new(RefCell::new(LiveState::default()));
        let cot_node = NodeRef::new();
        let output_node = NodeRef::new();
        let tools_node = NodeRef::new();
        let usage_node = NodeRef::new();
        let scroll_node = NodeRef::new();
        let follow_output = Rc::new(Cell::new(true));
        let live_tps = RwSignal::new(None);
        let render_callback = make_render_callback(
            Rc::downgrade(&live),
            cot_node,
            output_node,
            tools_node,
            usage_node,
            live_tps,
            scroll_node,
            follow_output.clone(),
        );

        let nodes = LiveNodes {
            cot: cot_node,
            output: output_node,
            tools: tools_node,
            usage: usage_node,
        };

        Self {
            agent_id,
            messages: RwSignal::new(Vec::new()),
            inbox: RwSignal::new(Vec::new()),
            async_tool_calls: RwSignal::new(Vec::new()),
            interactions: RwSignal::new(Vec::new()),
            connection: RwSignal::new(ConnectionStatus::Connecting),
            live_visible: RwSignal::new(false),
            live_note: RwSignal::new(String::new()),
            live_tps,
            stream_error: RwSignal::new(None),
            history_loading: RwSignal::new(false),
            has_more_history: RwSignal::new(false),
            follow_output,
            scroll_node,
            sync_generation: Rc::new(Cell::new(0)),
            live,
            nodes,
            render_callback,
        }
    }

    pub fn nodes(&self) -> LiveNodes {
        self.nodes
    }

    pub fn apply_snapshot(&self, snapshot: AgentSnapshot) {
        self.sync_generation
            .set(self.sync_generation.get().wrapping_add(1));
        let mut messages = snapshot.message;
        messages.sort_by_key(|message| message.id);
        let snapshot_len = messages.len();
        let snapshot_ids: HashSet<i64> = messages.iter().map(|message| message.id).collect();
        let merge_with_current = self.messages.with_untracked(|items| {
            !items.is_empty()
                && items
                    .iter()
                    .any(|message| snapshot_ids.contains(&message.id))
        });
        self.messages.update(|items| {
            if merge_with_current {
                let existing: HashSet<i64> = items.iter().map(|message| message.id).collect();
                items.extend(
                    messages
                        .into_iter()
                        .filter(|message| !existing.contains(&message.id))
                        .map(Arc::new),
                );
                items.sort_by_key(|message| message.id);
            } else {
                // 不相交说明断线期间可能错过了整页消息。保留两段会产生无法由
                // 当前 before 游标补齐的内部缺口，此时只能回到最新快照。
                *items = messages.into_iter().map(Arc::new).collect();
            }
        });
        if !merge_with_current {
            self.has_more_history.set(snapshot_len >= HISTORY_PAGE_SIZE);
        }
        self.inbox
            .set(snapshot.inbox.into_iter().map(Arc::new).collect());
        self.async_tool_calls.set(
            snapshot
                .async_tool_calls
                .into_iter()
                .map(Arc::new)
                .collect(),
        );
        self.interactions
            .set(snapshot.interactions.into_iter().map(Arc::new).collect());
        self.clear_live();
        self.schedule_scroll();
    }

    pub fn merge_bootstrap_events(&self, events: Vec<AgentEvent>) {
        let snapshot_ids = self
            .messages
            .with_untracked(|messages| messages.iter().map(|message| message.id).collect());
        for event in events {
            self.apply_event(event, Some(&snapshot_ids));
        }
    }

    pub fn apply_live_event(&self, event: AgentEvent) {
        self.apply_event(event, None);
    }

    fn apply_event(&self, event: AgentEvent, snapshot_ids: Option<&HashSet<i64>>) {
        match event {
            AgentEvent::NewInbox { inbox } => {
                self.inbox.update(|items| {
                    if !items.iter().any(|item| item.id == inbox.id) {
                        items.push(Arc::new(inbox));
                        items.sort_by_key(|item| item.id);
                    }
                });
                self.schedule_scroll();
            }
            AgentEvent::InboxRemoved { inbox_id } => {
                self.inbox
                    .update(|items| items.retain(|item| item.id != inbox_id));
            }
            AgentEvent::MessageAppended { message } => {
                let already_in_snapshot = snapshot_ids.is_some_and(|ids| ids.contains(&message.id));
                let is_model_message = matches!(
                    message.message_type,
                    MessageType::Cot | MessageType::Output | MessageType::ToolCall
                );
                if is_model_message {
                    let mut live = self.live.borrow_mut();
                    if live.active {
                        if already_in_snapshot {
                            live.completed_in_snapshot = true;
                        } else {
                            live.persisted_in_run = true;
                        }
                    }
                }
                if !already_in_snapshot {
                    self.messages.update(|items| {
                        if !items.iter().any(|item| item.id == message.id) {
                            items.push(Arc::new(message));
                            items.sort_by_key(|item| item.id);
                        }
                    });
                    self.schedule_scroll();
                }
            }
            AgentEvent::AsyncToolExecStarted { async_tool_info } => {
                self.async_tool_calls.update(|calls| {
                    if !calls.iter().any(|call| {
                        call.async_tool_execution_id == async_tool_info.async_tool_execution_id
                    }) {
                        calls.push(Arc::new(async_tool_info));
                    }
                });
            }
            AgentEvent::AsyncToolExecFinished {
                async_tool_execution_id,
            } => {
                self.async_tool_calls.update(|calls| {
                    calls.retain(|call| call.async_tool_execution_id != async_tool_execution_id);
                });
            }
            AgentEvent::NewInteraction { interaction } => {
                self.interactions.update(|items| {
                    if !items
                        .iter()
                        .any(|item| item.interaction_id == interaction.interaction_id)
                    {
                        items.push(Arc::new(interaction));
                        items.sort_by_key(|item| item.interaction_id);
                    }
                });
            }
            AgentEvent::InteractionResolved { interaction_id } => {
                self.interactions
                    .update(|items| items.retain(|item| item.interaction_id != interaction_id));
            }
            AgentEvent::InferenceStarted => {
                self.clear_live_nodes();
                *self.live.borrow_mut() = LiveState {
                    active: true,
                    ..LiveState::default()
                };
                self.live_tps.set(None);
                self.live_note.set("正在生成…".to_owned());
                self.live_visible.set(true);
                self.stream_error.set(None);
                self.schedule_scroll();
            }
            AgentEvent::ModelDelta { delta } => {
                let tokens = estimate_delta_tokens(&delta);
                {
                    let mut live = self.live.borrow_mut();
                    if !live.active {
                        live.active = true;
                        live.throughput = ThroughputWindow::default();
                        self.live_note.set("正在生成…".to_owned());
                        self.live_visible.set(true);
                    }
                    if tokens > 0.0 {
                        live.throughput.record(now_ms(), tokens);
                        live.throughput_dirty = true;
                    }
                    match delta {
                        ModelDelta::Cot(delta) => {
                            live.pending_cot.push_str(&delta.text);
                            live.has_content |= !delta.text.is_empty();
                        }
                        ModelDelta::Output(delta) => {
                            live.pending_output.push_str(&delta.text);
                            live.has_content |= !delta.text.is_empty();
                        }
                        ModelDelta::ToolCallId { index, text } => {
                            live.tools.entry(index).or_default().id.push_str(&text);
                            live.tools_dirty = true;
                            live.has_content |= !text.is_empty();
                        }
                        ModelDelta::ToolCallName { index, text } => {
                            live.tools.entry(index).or_default().name.push_str(&text);
                            live.tools_dirty = true;
                            live.has_content |= !text.is_empty();
                        }
                        ModelDelta::ToolCallArguments { index, text } => {
                            live.tools
                                .entry(index)
                                .or_default()
                                .arguments
                                .push_str(&text);
                            live.tools_dirty = true;
                            live.has_content |= !text.is_empty();
                        }
                        ModelDelta::Usage(usage) => {
                            live.usage = Some(usage);
                            live.usage_dirty = true;
                        }
                        ModelDelta::Finish(reason) => {
                            live.finish = Some(format!("{reason:?}"));
                            live.usage_dirty = true;
                        }
                    }
                }
                self.schedule_render();
            }
            AgentEvent::InferenceFinished { is_error } => {
                let should_hide = {
                    let mut live = self.live.borrow_mut();
                    live.active = false;
                    live.persisted_in_run || live.completed_in_snapshot || !live.has_content
                };
                if should_hide {
                    self.clear_live();
                } else {
                    (self.render_callback)();
                    {
                        let mut live = self.live.borrow_mut();
                        live.cot_md.finish();
                        live.output_md.finish();
                    }
                    self.live_note.set(if is_error {
                        "输出异常中断 · 以下为未落库的部分内容".to_owned()
                    } else {
                        "输出已中断 · 以下为未落库的部分内容".to_owned()
                    });
                    self.live_visible.set(true);
                    if is_error {
                        self.stream_error.set(Some("模型推理异常结束".to_owned()));
                    }
                }
                self.live_tps.set(None);
                self.schedule_scroll();
            }
            AgentEvent::FinalOutput => {}
        }
    }

    pub fn history_request_token(&self) -> Option<(u64, i64)> {
        self.oldest_message_id()
            .map(|before| (self.sync_generation.get(), before))
    }

    /// 只有快照代次和分页游标都没有变化时，历史响应才仍属于当前列表。
    pub fn prepend_history(
        &self,
        expected_generation: u64,
        before: i64,
        history: Vec<Message>,
    ) -> bool {
        if self.sync_generation.get() != expected_generation
            || self.oldest_message_id() != Some(before)
        {
            return false;
        }
        self.has_more_history
            .set(history.len() >= HISTORY_PAGE_SIZE);
        self.messages.update(|items| {
            let existing: HashSet<i64> = items.iter().map(|message| message.id).collect();
            items.extend(
                history
                    .into_iter()
                    .filter(|message| !existing.contains(&message.id))
                    .map(Arc::new),
            );
            items.sort_by_key(|message| message.id);
        });
        true
    }

    fn oldest_message_id(&self) -> Option<i64> {
        self.messages
            .with_untracked(|messages| messages.first().map(|message| message.id))
    }

    pub fn schedule_render(&self) {
        schedule_render(&self.agent_id, &self.render_callback);
    }

    fn schedule_scroll(&self) {
        let node = self.scroll_node;
        let follow = self.follow_output.clone();
        request_animation_frame(move |_| {
            if follow.get()
                && let Some(node) = node.get_untracked()
            {
                node.set_scroll_top(node.scroll_height());
            }
        });
    }

    fn clear_live(&self) {
        self.clear_live_nodes();
        *self.live.borrow_mut() = LiveState::default();
        self.live_visible.set(false);
        self.live_note.set(String::new());
        self.live_tps.set(None);
    }

    fn clear_live_nodes(&self) {
        {
            let mut live = self.live.borrow_mut();
            live.cot_md.destroy();
            live.output_md.destroy();
        }
        let nodes = self.nodes();
        if let Some(node) = nodes.cot.get_untracked() {
            node.set_text_content(None);
        }
        if let Some(node) = nodes.output.get_untracked() {
            node.set_text_content(None);
        }
        if let Some(node) = nodes.tools.get_untracked() {
            node.set_text_content(None);
        }
        if let Some(node) = nodes.usage.get_untracked() {
            node.set_text_content(None);
        }
    }
}

#[derive(Clone, Copy)]
pub struct LiveNodes {
    pub cot: NodeRef<html::Div>,
    pub output: NodeRef<html::Div>,
    pub tools: NodeRef<html::Pre>,
    pub usage: NodeRef<html::Div>,
}

fn make_render_callback(
    live: Weak<RefCell<LiveState>>,
    cot_node: NodeRef<html::Div>,
    output_node: NodeRef<html::Div>,
    tools_node: NodeRef<html::Pre>,
    usage_node: NodeRef<html::Div>,
    live_tps: RwSignal<Option<f64>>,
    scroll_node: NodeRef<html::Div>,
    follow_output: Rc<Cell<bool>>,
) -> RenderCallback {
    Rc::new(move || {
        let Some(live) = live.upgrade() else {
            return;
        };
        let (tools, usage, tps) = {
            let mut live = live.borrow_mut();
            let cot = std::mem::take(&mut live.pending_cot);
            let output = std::mem::take(&mut live.pending_output);
            let tools = if live.tools_dirty {
                live.tools_dirty = false;
                Some(render_tools(&live.tools))
            } else {
                None
            };
            let usage = if live.usage_dirty {
                live.usage_dirty = false;
                Some(render_usage(live.usage.as_ref(), live.finish.as_deref()))
            } else {
                None
            };
            let tps = if live.throughput_dirty {
                live.throughput_dirty = false;
                Some(live.throughput.tps(now_ms()))
            } else {
                None
            };
            if let Some(node) = cot_node.get_untracked() {
                live.cot_md.attach(node.into());
            }
            if let Some(node) = output_node.get_untracked() {
                live.output_md.attach(node.into());
            }
            if !cot.is_empty() {
                live.cot_md.push(&cot);
            }
            if !output.is_empty() {
                live.output_md.push(&output);
            }
            (tools, usage, tps)
        };
        if let Some(tools) = tools
            && let Some(node) = tools_node.get_untracked()
        {
            node.set_text_content(Some(&tools));
        }
        if let Some(usage) = usage
            && let Some(node) = usage_node.get_untracked()
        {
            node.set_text_content(Some(&usage));
        }
        if let Some(tps) = tps {
            live_tps.set(tps);
        }

        // 每次 DOM 写入后至多进行一次布局读取；用户上翻时不强制跟随。
        if follow_output.get()
            && let Some(node) = scroll_node.get_untracked()
        {
            node.set_scroll_top(node.scroll_height());
        }
    })
}

fn render_tools(tools: &BTreeMap<i64, ToolCallBuffer>) -> String {
    let mut output = String::new();
    for (index, tool) in tools {
        output.push_str(&format!(
            "#{index}  {}\nID: {}\n{}\n\n",
            if tool.name.is_empty() {
                "工具调用"
            } else {
                &tool.name
            },
            tool.id,
            tool.arguments
        ));
    }
    output
}

fn render_usage(usage: Option<&ModelUsage>, finish: Option<&str>) -> String {
    let mut text = String::new();
    if let Some(usage) = usage {
        text.push_str(&format!(
            "{} prompt · {} completion tokens",
            usage.prompt_tokens, usage.completion_tokens
        ));
        if let Some(reasoning_tokens) = usage.reasoning_tokens {
            text.push_str(&format!(" · {reasoning_tokens} reasoning tokens"));
        }
    }
    if let Some(finish) = finish {
        if !text.is_empty() {
            text.push_str(" · ");
        }
        text.push_str(finish);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduler_interval_is_thirty_fps() {
        assert!((FRAME_INTERVAL_MS - 33.333).abs() < 0.01);
    }

    #[test]
    fn scheduler_interval_adapts_with_hysteresis_and_bounds() {
        assert_eq!(adjusted_frame_interval(20.0, 13.0), 24.0);
        assert_eq!(adjusted_frame_interval(98.0, 20.0), 100.0);
        assert_eq!(adjusted_frame_interval(40.0, 5.0), 38.0);
        assert_eq!(adjusted_frame_interval(34.0, 1.0), FRAME_INTERVAL_MS);
        assert_eq!(adjusted_frame_interval(20.0, 12.0), 20.0);
        assert_eq!(adjusted_frame_interval(20.0, 6.0), 20.0);
    }

    #[test]
    fn tool_calls_are_ordered_by_provider_index() {
        let mut tools = BTreeMap::new();
        tools.insert(
            2,
            ToolCallBuffer {
                name: "second".to_owned(),
                ..ToolCallBuffer::default()
            },
        );
        tools.insert(
            1,
            ToolCallBuffer {
                name: "first".to_owned(),
                ..ToolCallBuffer::default()
            },
        );
        let rendered = render_tools(&tools);
        assert!(rendered.find("first").unwrap() < rendered.find("second").unwrap());
    }

    fn output_message(id: i64, text: &str) -> Message {
        Message {
            id,
            agent_id: "agent".to_owned(),
            cut_in: false,
            message_type: MessageType::Output,
            text: Some(text.to_owned()),
            tool_call_id: None,
            tool_name: None,
            tool_arguments: None,
            async_tool_execution_id: None,
            created_at: 0,
            medias: Vec::new(),
        }
    }

    fn output_messages(range: std::ops::Range<i64>) -> Vec<Message> {
        range.map(|id| output_message(id, "message")).collect()
    }

    fn snapshot_with_messages(messages: Vec<Message>) -> AgentSnapshot {
        AgentSnapshot {
            message: messages,
            ..AgentSnapshot::default()
        }
    }

    fn loaded_message_ids(conversation: &Conversation) -> Vec<i64> {
        conversation
            .messages
            .with_untracked(|messages| messages.iter().map(|message| message.id).collect())
    }

    fn async_tool(id: &str) -> crate::models::AsyncToolCallInfo {
        crate::models::AsyncToolCallInfo {
            async_tool_execution_id: id.to_owned(),
            tool_execution_id: format!("tool-{id}"),
            agent_id: "agent".to_owned(),
            call_message_id: 1,
            tool_name: "shell".to_owned(),
            tool_parameter: "{}".to_owned(),
        }
    }

    fn pending_interaction(interaction_id: i64) -> PendingInteraction {
        PendingInteraction {
            interaction_id,
            interaction: crate::models::Interaction::Approval {
                message: format!("approve {interaction_id}"),
            },
        }
    }

    #[test]
    fn overlapping_snapshot_preserves_loaded_history_and_pagination_state() {
        let _owner = Owner::new();
        let conversation = Conversation::new("agent".to_owned());
        conversation.apply_snapshot(snapshot_with_messages(output_messages(21..41)));
        let (generation, before) = conversation.history_request_token().unwrap();
        assert!(conversation.prepend_history(generation, before, output_messages(1..21),));
        assert!(conversation.has_more_history.get_untracked());

        conversation.apply_snapshot(snapshot_with_messages(output_messages(30..46)));

        assert_eq!(
            loaded_message_ids(&conversation),
            (1..46).collect::<Vec<_>>()
        );
        assert!(conversation.has_more_history.get_untracked());
    }

    #[test]
    fn disjoint_snapshot_replaces_history_instead_of_creating_a_gap() {
        let _owner = Owner::new();
        let conversation = Conversation::new("agent".to_owned());
        conversation.apply_snapshot(snapshot_with_messages(output_messages(1..21)));

        conversation.apply_snapshot(snapshot_with_messages(output_messages(41..61)));

        assert_eq!(
            loaded_message_ids(&conversation),
            (41..61).collect::<Vec<_>>()
        );
        assert!(conversation.has_more_history.get_untracked());
    }

    #[test]
    fn history_response_with_consumed_cursor_is_rejected() {
        let _owner = Owner::new();
        let conversation = Conversation::new("agent".to_owned());
        conversation.apply_snapshot(snapshot_with_messages(output_messages(21..41)));
        let (generation, before) = conversation.history_request_token().unwrap();
        assert!(conversation.prepend_history(generation, before, output_messages(1..21),));

        assert!(!conversation.prepend_history(generation, before, output_messages(0..1),));
        assert_eq!(
            loaded_message_ids(&conversation),
            (1..41).collect::<Vec<_>>()
        );
        assert!(conversation.has_more_history.get_untracked());
    }

    #[test]
    fn history_response_from_previous_snapshot_is_rejected() {
        let _owner = Owner::new();
        let conversation = Conversation::new("agent".to_owned());
        conversation.apply_snapshot(snapshot_with_messages(output_messages(21..41)));
        let (stale_generation, stale_before) = conversation.history_request_token().unwrap();

        conversation.apply_snapshot(snapshot_with_messages(output_messages(21..41)));

        assert!(!conversation.prepend_history(
            stale_generation,
            stale_before,
            output_messages(1..21),
        ));
        assert_eq!(
            loaded_message_ids(&conversation),
            (21..41).collect::<Vec<_>>()
        );

        let (generation, before) = conversation.history_request_token().unwrap();
        assert!(conversation.prepend_history(generation, before, output_messages(1..21),));
        assert_eq!(
            loaded_message_ids(&conversation),
            (1..41).collect::<Vec<_>>()
        );
    }

    #[test]
    fn interaction_snapshot_and_events_are_merged_idempotently() {
        let _owner = Owner::new();
        let conversation = Conversation::new("agent".to_owned());
        conversation.apply_snapshot(AgentSnapshot {
            message: Vec::new(),
            inbox: Vec::new(),
            async_tool_calls: Vec::new(),
            interactions: vec![pending_interaction(1)],
        });
        conversation.apply_live_event(AgentEvent::NewInteraction {
            interaction: pending_interaction(1),
        });
        conversation.apply_live_event(AgentEvent::NewInteraction {
            interaction: pending_interaction(3),
        });
        conversation.apply_live_event(AgentEvent::NewInteraction {
            interaction: pending_interaction(2),
        });
        conversation.apply_live_event(AgentEvent::InteractionResolved { interaction_id: 1 });

        conversation.interactions.with_untracked(|items| {
            assert_eq!(
                items
                    .iter()
                    .map(|item| item.interaction_id)
                    .collect::<Vec<_>>(),
                [2, 3]
            );
        });
    }

    #[test]
    fn async_tool_snapshot_and_events_are_merged_idempotently() {
        let _owner = Owner::new();
        let conversation = Conversation::new("agent".to_owned());
        conversation.apply_snapshot(AgentSnapshot {
            message: Vec::new(),
            inbox: Vec::new(),
            async_tool_calls: vec![async_tool("first")],
            interactions: Vec::new(),
        });
        conversation.apply_live_event(AgentEvent::AsyncToolExecStarted {
            async_tool_info: async_tool("first"),
        });
        conversation.apply_live_event(AgentEvent::AsyncToolExecStarted {
            async_tool_info: async_tool("second"),
        });
        conversation.apply_live_event(AgentEvent::AsyncToolExecFinished {
            async_tool_execution_id: "first".to_owned(),
        });

        conversation.async_tool_calls.with_untracked(|calls| {
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].async_tool_execution_id, "second");
        });
    }

    #[test]
    fn bootstrap_discards_delta_when_snapshot_already_contains_final_message() {
        let _owner = Owner::new();
        let conversation = Conversation::new("agent".to_owned());
        conversation.apply_snapshot(AgentSnapshot {
            message: vec![output_message(1, "hello")],
            inbox: Vec::new(),
            async_tool_calls: Vec::new(),
            interactions: Vec::new(),
        });
        conversation.merge_bootstrap_events(vec![
            AgentEvent::InferenceStarted,
            AgentEvent::ModelDelta {
                delta: ModelDelta::Output(crate::models::OutputDelta {
                    text: "hello".to_owned(),
                }),
            },
            AgentEvent::MessageAppended {
                message: output_message(1, "hello"),
            },
            AgentEvent::InferenceFinished { is_error: false },
        ]);

        assert_eq!(
            conversation
                .messages
                .with_untracked(|messages| messages.len()),
            1
        );
        assert!(!conversation.live_visible.get_untracked());
        assert!(!conversation.live.borrow().has_content);
        assert!(conversation.live.borrow().pending_output.is_empty());
    }

    #[test]
    fn bootstrap_keeps_snapshot_before_persist_and_finalizes_normally() {
        let _owner = Owner::new();
        let conversation = Conversation::new("agent".to_owned());
        conversation.apply_snapshot(AgentSnapshot::default());
        conversation.merge_bootstrap_events(vec![
            AgentEvent::InferenceStarted,
            AgentEvent::ModelDelta {
                delta: ModelDelta::Output(crate::models::OutputDelta {
                    text: "hello".to_owned(),
                }),
            },
            AgentEvent::MessageAppended {
                message: output_message(1, "hello"),
            },
            AgentEvent::InferenceFinished { is_error: false },
        ]);

        assert_eq!(
            conversation
                .messages
                .with_untracked(|messages| messages.len()),
            1
        );
        assert!(!conversation.live_visible.get_untracked());
        assert!(!conversation.live.borrow().has_content);
    }

    #[test]
    fn delta_token_estimates_follow_text_width() {
        assert_eq!(
            estimate_delta_tokens(&ModelDelta::Output(crate::models::OutputDelta {
                text: "abcd".to_owned(),
            })),
            1.0
        );
        assert_eq!(
            estimate_delta_tokens(&ModelDelta::Output(crate::models::OutputDelta {
                text: "你好".to_owned(),
            })),
            2.0
        );
        assert_eq!(
            estimate_delta_tokens(&ModelDelta::Usage(ModelUsage::default())),
            0.0
        );
        assert_eq!(
            estimate_delta_tokens(&ModelDelta::ToolCallArguments {
                index: 0,
                text: "{\"a\":1}".to_owned(),
            }),
            1.75
        );
    }

    #[test]
    fn throughput_window_uses_only_recent_samples() {
        let mut window = ThroughputWindow::default();
        assert_eq!(window.tps(0.0), None);

        window.record(0.0, 10.0);
        assert_eq!(window.tps(0.0), Some(25.0));

        window.record(1_000.0, 10.0);
        assert_eq!(window.tps(1_000.0), Some(20.0));

        window.record(2_500.0, 5.0);
        assert_eq!(window.tps(2_500.0), Some(10.0));
        assert_eq!(window.tokens, 15.0);
    }

    #[test]
    fn model_delta_updates_live_tps_until_inference_finishes() {
        let _owner = Owner::new();
        let conversation = Conversation::new("agent".to_owned());
        conversation.apply_live_event(AgentEvent::InferenceStarted);
        conversation.apply_live_event(AgentEvent::ModelDelta {
            delta: ModelDelta::Output(crate::models::OutputDelta {
                text: "hello world".to_owned(),
            }),
        });
        assert_eq!(conversation.live_tps.get_untracked(), None);

        (conversation.render_callback)();
        let tps = conversation
            .live_tps
            .get_untracked()
            .expect("a rendered delta should publish an estimated tps");
        assert!(tps > 0.0);

        conversation.apply_live_event(AgentEvent::InferenceFinished { is_error: true });
        assert_eq!(conversation.live_tps.get_untracked(), None);
    }

    #[test]
    fn interrupted_partial_output_remains_visible() {
        let _owner = Owner::new();
        let conversation = Conversation::new("agent".to_owned());
        conversation.apply_live_event(AgentEvent::InferenceStarted);
        conversation.apply_live_event(AgentEvent::ModelDelta {
            delta: ModelDelta::Output(crate::models::OutputDelta {
                text: "partial".to_owned(),
            }),
        });
        conversation.apply_live_event(AgentEvent::InferenceFinished { is_error: true });

        assert!(conversation.live_visible.get_untracked());
        assert!(conversation.live.borrow().has_content);
        // 最后一帧会同步 drain 到 DOM；native 测试没有 DOM，但仍验证 flush 语义。
        assert!(conversation.live.borrow().pending_output.is_empty());
        let live = conversation.live.borrow();
        assert_eq!(live.output_md.text(), "partial");
        assert_eq!(
            live.output_md
                .last_document()
                .map(|document| document.blocks.len()),
            Some(1)
        );
    }
}
