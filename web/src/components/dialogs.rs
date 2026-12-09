use leptos::{html, prelude::*, task::spawn_local};

use crate::{
    api,
    app::{AppState, Modal},
    models::{
        Agent, AgentPreset, DirectoryListing, Format, Model, NetworkParameter, Preset, Provider,
    },
    settings::{EditorSettings, SendMode, TabMode},
};

#[component]
pub fn ModalRoot() -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    view! {
        {move || match app.modal.get() {
            None => ().into_any(),
            Some(Modal::Settings) => view! { <SettingsDialog /> }.into_any(),
            Some(Modal::CreateAgent) => view! { <CreateAgentDialog /> }.into_any(),
            Some(Modal::Presets) => view! { <PresetListDialog /> }.into_any(),
            Some(Modal::PresetForm(existing)) => view! { <PresetForm existing /> }.into_any(),
            Some(Modal::AgentConfig(agent)) => view! { <AgentConfigDialog agent /> }.into_any(),
            Some(Modal::CacheHeartbeat(agent)) => view! { <CacheHeartbeatDialog agent /> }.into_any(),
            Some(Modal::UsageStatistics) => view! { <super::usage::UsageStatisticsDialog /> }.into_any(),
            Some(Modal::Preview(preview)) => view! { <super::media::AttachmentPreviewDialog preview /> }.into_any(),
            Some(Modal::Diagram { svg, source, natural_width }) => view! { <DiagramDialog svg source natural_width /> }.into_any(),
        }}
    }
}

#[component]
pub(super) fn Dialog(
    title: &'static str,
    #[prop(optional)] subtitle: &'static str,
    children: Children,
    on_close: impl Fn() + Clone + 'static,
) -> impl IntoView {
    let close_from_backdrop = on_close.clone();
    let close_from_button = on_close.clone();
    view! {
        <div class="modal-layer" role="presentation">
            <button class="modal-backdrop" aria_label="关闭对话框" on:click=move |_| close_from_backdrop()></button>
            <section class="dialog" role="dialog" aria_modal="true" aria_label=title>
                <header class="dialog-header">
                    <div><h2>{title}</h2>{(!subtitle.is_empty()).then_some(view! { <p>{subtitle}</p> })}</div>
                    <button class="icon-button" aria_label="关闭" on:click=move |_| close_from_button()>
                        <svg viewBox="0 0 20 20"><path d="m5 5 10 10M15 5 5 15"/></svg>
                    </button>
                </header>
                <div class="dialog-body">{children()}</div>
            </section>
        </div>
    }
}

#[component]
fn DiagramDialog(svg: String, source: String, natural_width: f64) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let close = move || app.modal.set(None);
    let has_natural_size = natural_width.is_finite() && natural_width > 0.0;
    let fit = RwSignal::new(!has_natural_size);
    let scale = RwSignal::new(1.0_f64);
    let preview = NodeRef::<html::Div>::new();
    let locked_height = RwSignal::new(Option::<f64>::None);

    Effect::new(move |_| {
        if locked_height.get_untracked().is_some() {
            return;
        }
        let Some(node) = preview.get() else {
            return;
        };
        let height = node.offset_height();
        if height > 0 {
            locked_height.set(Some(f64::from(height)));
        }
    });

    let show_actual = move |_| {
        fit.set(false);
        scale.set(1.0);
    };
    let show_fit = move |_| {
        fit.set(true);
        scale.set(1.0);
    };
    let zoom_out = move |_| {
        fit.set(false);
        scale.update(|scale| *scale = (*scale - 0.25).max(0.5));
    };
    let zoom_in = move |_| {
        fit.set(false);
        scale.update(|scale| *scale = (*scale + 0.25).min(3.0));
    };
    let is_fit = move || fit.get();
    let is_actual = move || !fit.get() && (scale.get() - 1.0).abs() < 0.001;
    let zoom_label = move || {
        if fit.get() {
            "自动".to_owned()
        } else {
            format!("{:.0}%", scale.get() * 100.0)
        }
    };
    let preview_style = move || {
        let mut style = String::new();
        if has_natural_size {
            style.push_str(&format!(
                "--diagram-width: {:.2}px;",
                natural_width * scale.get()
            ));
        }
        if let Some(height) = locked_height.get() {
            style.push_str(&format!("height: {height:.2}px;"));
        }
        style
    };

    view! {
        <Dialog title="图表预览" subtitle="点击背景或按 Esc 关闭" on_close=close>
            <div class="diagram-toolbar" hidden=move || !has_natural_size>
                <button type="button" title="按原始尺寸显示" class:active=is_actual on:click=show_actual>"实际大小"</button>
                <button type="button" class:active=is_fit on:click=show_fit>"适应宽度"</button>
                <span class="diagram-zoom-separator"></span>
                <button type="button" title="缩小" aria_label="缩小" on:click=zoom_out>"−"</button>
                <span class="diagram-zoom-value">{zoom_label}</span>
                <button type="button" title="放大" aria_label="放大" on:click=zoom_in>"+"</button>
            </div>
            <div
                class="markdown-body diagram-preview"
                class:diagram-fit=move || fit.get()
                style=preview_style
                node_ref=preview
            >
                <div class="diagram" inner_html=svg></div>
            </div>
            <details class="diagram-source">
                <summary>"Mermaid 源码"</summary>
                <pre>{source}</pre>
            </details>
        </Dialog>
    }
}

#[component]
fn SettingsDialog() -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let close = move || app.modal.set(None);
    view! {
        <Dialog title="编辑器设置" subtitle="即时生效，并保存在当前浏览器的 localStorage" on_close=close>
            <div class="settings-section">
                <h3>"发送消息"</h3>
                <label class="radio-card">
                    <input type="radio" name="send-mode" checked=move || app.settings.get().send_mode == SendMode::CtrlEnter on:change=move |_| app.settings.update(|settings| settings.send_mode = SendMode::CtrlEnter) />
                    <span><strong>"Ctrl + Enter 发送"</strong><small>"Enter 插入换行（默认，适合长文本与代码）"</small></span>
                </label>
                <label class="radio-card">
                    <input type="radio" name="send-mode" checked=move || app.settings.get().send_mode == SendMode::Enter on:change=move |_| app.settings.update(|settings| settings.send_mode = SendMode::Enter) />
                    <span><strong>"Enter 发送"</strong><small>"Shift + Enter 插入换行"</small></span>
                </label>
            </div>
            <div class="settings-section">
                <h3>"Tab 缩进"</h3>
                <label class="radio-card">
                    <input type="radio" name="tab-mode" checked=move || app.settings.get().tab_mode == TabMode::Spaces on:change=move |_| app.settings.update(|settings| settings.tab_mode = TabMode::Spaces) />
                    <span><strong>"插入空格"</strong><small>"不会切换焦点；下方可设置空格数量"</small></span>
                </label>
                <div class="inline-setting">
                    <label for="space-count">"空格数量"</label>
                    <input id="space-count" type="number" min="1" max="8" value=move || app.settings.get().space_count disabled=move || app.settings.get().tab_mode != TabMode::Spaces on:input=move |event| {
                        let target: web_sys::HtmlInputElement = event.target().unwrap().unchecked_into();
                        if let Ok(count) = target.value().parse::<u8>() {
                            app.settings.update(|settings| settings.space_count = count.clamp(1, 8));
                        }
                    } />
                </div>
                <label class="radio-card">
                    <input type="radio" name="tab-mode" checked=move || app.settings.get().tab_mode == TabMode::Tab on:change=move |_| app.settings.update(|settings| settings.tab_mode = TabMode::Tab) />
                    <span><strong>"插入 Tab 制表符"</strong><small>"保留原始 \\t 字符"</small></span>
                </label>
            </div>
            <div class="settings-note">"输入法组词期间的 Enter 永远不会触发发送。macOS 也可使用 ⌘ + Enter。"</div>
            <div class="dialog-actions split">
                <button class="button ghost" on:click=move |_| app.settings.set(EditorSettings::default())>"恢复默认"</button>
                <button class="button primary" on:click=move |_| app.modal.set(None)>"完成"</button>
            </div>
        </Dialog>
    }
}

#[component]
fn PresetListDialog() -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let close = move || app.modal.set(None);
    view! {
        <Dialog title="Agent 预设" subtitle="保存可复用的模型、推理强度、网络超时与凭据" on_close=close>
            <div class="preset-list">
                <For
                    each=move || app.presets.get()
                    key=|preset| preset.name.clone()
                    children=move |preset| {
                        let edit_preset = preset.clone();
                        let delete_preset = preset.clone();
                        view! {
                            <article class="preset-card">
                                <div><h3>{preset.name.clone()}</h3><p>{preset.description.clone()}</p><code>{preset.model_id.clone()}</code></div>
                                <div class="preset-actions">
                                    <button class="button ghost small" on:click=move |_| app.modal.set(Some(Modal::PresetForm(Some(edit_preset.clone()))))>"编辑"</button>
                                    <button class="button ghost small danger" on:click=move |_| {
                                        let preset = delete_preset.clone();
                                        let confirmed = web_sys::window().and_then(|window| window.confirm_with_message(&format!("删除预设“{}”？", preset.name)).ok()).unwrap_or(false);
                                        if !confirmed { return; }
                                        spawn_local(async move {
                                            match api::delete_preset(&preset.name).await {
                                                Ok(_) => {
                                                    app.presets.update(|presets| presets.retain(|item| item.name != preset.name));
                                                    app.toast("预设已删除".to_owned(), false);
                                                }
                                                Err(error) => app.toast(format!("删除预设失败：{error}"), true),
                                            }
                                        });
                                    }>"删除"</button>
                                </div>
                            </article>
                        }
                    }
                />
                <div class="list-empty" hidden=move || !app.presets.with(|presets| presets.is_empty())>"还没有预设。新建一个后即可创建 Agent。"</div>
            </div>
            <div class="dialog-actions split">
                <button class="button ghost" on:click=move |_| app.modal.set(None)>"关闭"</button>
                <button class="button primary" on:click=move |_| app.modal.set(Some(Modal::PresetForm(None)))>"新建预设"</button>
            </div>
        </Dialog>
    }
}

#[derive(Clone, Copy)]
struct NetworkSignals {
    connection: RwSignal<String>,
    first_token: RwSignal<String>,
    sse: RwSignal<String>,
    non_streaming: RwSignal<String>,
}

impl NetworkSignals {
    fn new(parameter: &NetworkParameter) -> Self {
        Self {
            connection: RwSignal::new(parameter.connection_timeout.to_string()),
            first_token: RwSignal::new(parameter.streaming_first_token_timeout.to_string()),
            sse: RwSignal::new(parameter.streaming_sse_timeout.to_string()),
            non_streaming: RwSignal::new(parameter.non_streaming_response_timeout.to_string()),
        }
    }

    fn parse(self) -> Result<NetworkParameter, &'static str> {
        let parse = |value: String| value.parse::<u64>().ok().filter(|value| *value > 0);
        Ok(NetworkParameter {
            connection_timeout: parse(self.connection.get_untracked())
                .ok_or("超时必须是大于 0 的整数")?,
            streaming_first_token_timeout: parse(self.first_token.get_untracked())
                .ok_or("超时必须是大于 0 的整数")?,
            streaming_sse_timeout: parse(self.sse.get_untracked())
                .ok_or("超时必须是大于 0 的整数")?,
            non_streaming_response_timeout: parse(self.non_streaming.get_untracked())
                .ok_or("超时必须是大于 0 的整数")?,
        })
    }
}

#[derive(Clone, Copy)]
struct RetrySignals {
    network: RwSignal<String>,
    server: RwSignal<String>,
    malformed_output: RwSignal<String>,
}

impl RetrySignals {
    fn new(network: i64, server: i64, malformed_output: i64) -> Self {
        Self {
            network: RwSignal::new(network.to_string()),
            server: RwSignal::new(server.to_string()),
            malformed_output: RwSignal::new(malformed_output.to_string()),
        }
    }

    fn parse(self) -> Result<(i64, i64, i64), &'static str> {
        let parse = |value: String| {
            value
                .parse::<i64>()
                .map_err(|_| "重试次数必须是整数；0 表示不重试，负数表示无限重试")
        };
        Ok((
            parse(self.network.get_untracked())?,
            parse(self.server.get_untracked())?,
            parse(self.malformed_output.get_untracked())?,
        ))
    }
}

#[derive(Clone, Copy)]
struct CacheHeartbeatSignals {
    interval: RwSignal<String>,
    minimal_context: RwSignal<String>,
}

impl CacheHeartbeatSignals {
    fn new(interval: i64, minimal_context: i64) -> Self {
        Self {
            interval: RwSignal::new(interval.to_string()),
            minimal_context: RwSignal::new(minimal_context.to_string()),
        }
    }

    fn parse(self) -> Result<(i64, i64), &'static str> {
        let parse = |value: String| {
            value
                .parse::<i64>()
                .ok()
                .filter(|value| *value >= 0)
                .ok_or("心跳间隔和最小上下文必须是非负整数")
        };
        Ok((
            parse(self.interval.get_untracked())?,
            parse(self.minimal_context.get_untracked())?,
        ))
    }
}

#[component]
fn ProviderModelFields(
    provider_id: RwSignal<String>,
    model_id: RwSignal<String>,
    format: RwSignal<Format>,
    preset: RwSignal<Preset>,
    network: NetworkSignals,
    retry: RetrySignals,
    cache_heartbeat: CacheHeartbeatSignals,
) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");

    Effect::new(move |_| {
        let providers = app.providers.get();
        if providers.is_empty() || !provider_id.get_untracked().is_empty() {
            return;
        }
        if let Some(provider) = providers.first() {
            provider_id.set(provider.id.clone());
            if let Some(model) = provider.models.first() {
                apply_model_defaults(model, model_id, format, preset);
            }
        }
    });

    let providers_for_change = app.providers;
    view! {
        <div class="form-grid">
            <label class="field full"><span>"Provider"</span>
                <select prop:value=move || provider_id.get() on:change=move |event| {
                    let target: web_sys::HtmlSelectElement = event.target().unwrap().unchecked_into();
                    let selected = target.value();
                    provider_id.set(selected.clone());
                    if let Some(model) = providers_for_change.get_untracked().into_iter().find(|provider| provider.id == selected).and_then(|provider| provider.models.into_iter().next()) {
                        apply_model_defaults(&model, model_id, format, preset);
                    }
                }>
                    <For each=move || app.providers.get() key=|provider| provider.id.clone() children=move |provider| view! { <option value=provider.id.clone()>{provider.name}</option> } />
                </select>
            </label>
            <label class="field full"><span>"模型"</span>
                <select prop:value=move || model_id.get() on:change={
                    move |event| {
                        let target: web_sys::HtmlSelectElement = event.target().unwrap().unchecked_into();
                        let selected = target.value();
                        model_id.set(selected.clone());
                        if let Some(model) = find_model(&app.providers.get_untracked(), &provider_id.get_untracked(), &selected) {
                            apply_model_defaults(&model, model_id, format, preset);
                        }
                    }
                }>
                    <For each=move || selected_models(&app.providers.get(), &provider_id.get()) key=|model| model.id.clone() children=move |model| view! { <option value=model.id.clone()>{model.name}</option> } />
                </select>
            </label>
            <label class="field"><span>"接口格式"</span>
                <select prop:value=move || format!("{:?}", format.get()) on:change=move |event| {
                    let target: web_sys::HtmlSelectElement = event.target().unwrap().unchecked_into();
                    if let Ok(value) = serde_json::from_str(&format!("\"{}\"", target.value())) { format.set(value); }
                }>
                    <For each=move || selected_model(&app.providers.get(), &provider_id.get(), &model_id.get()).map(|model| model.formats).unwrap_or_default() key=|format| format!("{format:?}") children=move |value| view! { <option value=format!("{value:?}")>{value.label()}</option> } />
                </select>
            </label>
            <label class="field"><span>"推理强度"</span>
                <select prop:value=move || format!("{preset:?}", preset = preset.get()) on:change=move |event| {
                    let target: web_sys::HtmlSelectElement = event.target().unwrap().unchecked_into();
                    if let Ok(value) = serde_json::from_str(&format!("\"{}\"", target.value())) { preset.set(value); }
                }>
                    <For each=move || selected_model(&app.providers.get(), &provider_id.get(), &model_id.get()).map(|model| model.presets).unwrap_or_default() key=|preset| format!("{preset:?}") children=move |value| view! { <option value=format!("{value:?}")>{value.label()}</option> } />
                </select>
            </label>
        </div>
        <fieldset class="network-fields"><legend>"网络超时（毫秒）"</legend><div class="form-grid four">
            <NumberField label="连接" value=network.connection />
            <NumberField label="首个字节" value=network.first_token />
            <NumberField label="SSE 间隔" value=network.sse />
            <NumberField label="非流式总时限" value=network.non_streaming />
        </div></fieldset>
        <fieldset class="network-fields"><legend>"失败重试次数（0 不重试，负数无限重试）"</legend><div class="form-grid">
            <RetryNumberField label="网络错误" value=retry.network />
            <RetryNumberField label="服务端错误（API Key 错误除外）" value=retry.server />
            <RetryNumberField label="模型输出异常" value=retry.malformed_output />
        </div></fieldset>
        <fieldset class="network-fields"><legend>"缓存保活"</legend><div class="form-grid">
            <NonNegativeNumberField label="心跳间隔（分钟，0 关闭）" value=cache_heartbeat.interval />
            <NonNegativeNumberField label="最小上下文（token）" value=cache_heartbeat.minimal_context />
        </div><p class="cache-heartbeat-note">"执行缓存保活必须同时设置非零心跳间隔和正保活时长。"</p></fieldset>
    }
}

#[component]
fn NumberField(label: &'static str, value: RwSignal<String>) -> impl IntoView {
    view! { <label class="field"><span>{label}</span><input type="number" min="1" step="1" prop:value=move || value.get() on:input=move |event| {
        let target: web_sys::HtmlInputElement = event.target().unwrap().unchecked_into();
        value.set(target.value());
    } /></label> }
}

#[component]
fn NonNegativeNumberField(label: &'static str, value: RwSignal<String>) -> impl IntoView {
    view! { <label class="field"><span>{label}</span><input type="number" min="0" step="1" prop:value=move || value.get() on:input=move |event| {
        let target: web_sys::HtmlInputElement = event.target().unwrap().unchecked_into();
        value.set(target.value());
    } /></label> }
}

#[component]
fn RetryNumberField(label: &'static str, value: RwSignal<String>) -> impl IntoView {
    view! { <label class="field"><span>{label}</span><input type="number" step="1" prop:value=move || value.get() on:input=move |event| {
        let target: web_sys::HtmlInputElement = event.target().unwrap().unchecked_into();
        value.set(target.value());
    } /></label> }
}

fn selected_models(providers: &[Provider], provider_id: &str) -> Vec<Model> {
    providers
        .iter()
        .find(|provider| provider.id == provider_id)
        .map(|provider| provider.models.clone())
        .unwrap_or_default()
}

fn selected_model(providers: &[Provider], provider_id: &str, model_id: &str) -> Option<Model> {
    find_model(providers, provider_id, model_id)
}

fn find_model(providers: &[Provider], provider_id: &str, model_id: &str) -> Option<Model> {
    providers
        .iter()
        .find(|provider| provider.id == provider_id)?
        .models
        .iter()
        .find(|model| model.id == model_id)
        .cloned()
}

fn apply_model_defaults(
    model: &Model,
    model_id: RwSignal<String>,
    format: RwSignal<Format>,
    preset: RwSignal<Preset>,
) {
    model_id.set(model.id.clone());
    if let Some(value) = model.formats.first() {
        format.set(*value);
    }
    if let Some(value) = model.presets.first() {
        preset.set(*value);
    }
}

const MILLISECONDS_PER_HOUR: f64 = 60.0 * 60.0 * 1_000.0;
const I64_UPPER_BOUND_EXCLUSIVE: f64 = 9_223_372_036_854_775_808.0;
const CACHE_HEARTBEAT_DURATION_ERROR: &str =
    "保活时长必须是有限的非负数值，且换算后的截止时间不能超出 i64 范围";

fn cache_heartbeat_deadline(value: &str, now_ms: i64) -> Result<Option<i64>, &'static str> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let hours = value
        .parse::<f64>()
        .map_err(|_| CACHE_HEARTBEAT_DURATION_ERROR)?;
    if !hours.is_finite() || hours < 0.0 {
        return Err(CACHE_HEARTBEAT_DURATION_ERROR);
    }
    if hours == 0.0 {
        return Ok(None);
    }
    let deadline = (now_ms as f64 + hours * MILLISECONDS_PER_HOUR).round();
    if !deadline.is_finite() || deadline < i64::MIN as f64 || deadline >= I64_UPPER_BOUND_EXCLUSIVE
    {
        return Err(CACHE_HEARTBEAT_DURATION_ERROR);
    }
    Ok(Some(deadline as i64))
}

fn remaining_cache_heartbeat_hours(deadline: Option<i64>, now_ms: i64) -> Option<String> {
    let remaining_ms = i128::from(deadline?) - i128::from(now_ms);
    if remaining_ms <= 0 {
        return None;
    }
    let hours = remaining_ms as f64 / MILLISECONDS_PER_HOUR;
    let formatted = format!("{hours:.9}");
    Some(
        formatted
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned(),
    )
}

fn cache_heartbeat_deadline_for_save(
    value: &str,
    initial_value: &str,
    initial_deadline: Option<i64>,
    now_ms: i64,
) -> Result<Option<i64>, &'static str> {
    // 剩余小时数只是绝对截止时间的另一种表示；未修改时保留原值，避免普通编辑延长保活。
    if value == initial_value {
        return Ok(initial_deadline);
    }
    cache_heartbeat_deadline(value, now_ms)
}

#[component]
fn PresetForm(existing: Option<AgentPreset>) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let defaults = existing.clone().unwrap_or_else(|| AgentPreset {
        name: String::new(),
        description: String::new(),
        provider_id: String::new(),
        model_id: String::new(),
        format: Format::OpenAIChatCompletions,
        preset: Preset::Medium,
        network_parameter: NetworkParameter::default(),
        network_error_retry: 0,
        server_error_retry: 0,
        malformed_output_retry: 0,
        cache_heartbeat_interval: 0,
        cache_heartbeat_minimal_context: 0,
    });
    let name = RwSignal::new(defaults.name);
    let description = RwSignal::new(defaults.description);
    let provider_id = RwSignal::new(defaults.provider_id);
    let model_id = RwSignal::new(defaults.model_id);
    let format = RwSignal::new(defaults.format);
    let preset = RwSignal::new(defaults.preset);
    let key = RwSignal::new(String::new());
    let network = NetworkSignals::new(&defaults.network_parameter);
    let retry = RetrySignals::new(
        defaults.network_error_retry,
        defaults.server_error_retry,
        defaults.malformed_output_retry,
    );
    let cache_heartbeat = CacheHeartbeatSignals::new(
        defaults.cache_heartbeat_interval,
        defaults.cache_heartbeat_minimal_context,
    );
    let saving = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let is_edit = existing.is_some();
    let close = move || app.modal.set(Some(Modal::Presets));

    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let network_parameter = match network.parse() {
            Ok(parameter) => parameter,
            Err(message) => {
                error.set(Some(message.to_owned()));
                return;
            }
        };
        let (network_error_retry, server_error_retry, malformed_output_retry) = match retry.parse()
        {
            Ok(retry) => retry,
            Err(message) => {
                error.set(Some(message.to_owned()));
                return;
            }
        };
        let (cache_heartbeat_interval, cache_heartbeat_minimal_context) =
            match cache_heartbeat.parse() {
                Ok(cache_heartbeat) => cache_heartbeat,
                Err(message) => {
                    error.set(Some(message.to_owned()));
                    return;
                }
            };
        if name.get_untracked().trim().is_empty() {
            error.set(Some("预设名称不能为空".to_owned()));
            return;
        }
        let key_value = key.get_untracked();
        if !is_edit && key_value.is_empty() {
            error.set(Some("新建预设必须填写 API Key".to_owned()));
            return;
        }
        saving.set(true);
        error.set(None);
        spawn_local(async move {
            match api::upsert_preset(
                name.get_untracked().trim(),
                &description.get_untracked(),
                &provider_id.get_untracked(),
                &model_id.get_untracked(),
                format.get_untracked(),
                preset.get_untracked(),
                (!key_value.is_empty()).then_some(key_value.as_str()),
                &network_parameter,
                network_error_retry,
                server_error_retry,
                malformed_output_retry,
                cache_heartbeat_interval,
                cache_heartbeat_minimal_context,
            )
            .await
            {
                Ok(saved) => {
                    app.presets.update(|presets| {
                        presets.retain(|preset| preset.name != saved.name);
                        presets.push(saved);
                        presets.sort_by(|left, right| left.name.cmp(&right.name));
                    });
                    app.modal.set(Some(Modal::Presets));
                    app.toast("预设已保存".to_owned(), false);
                }
                Err(api_error) => error.set(Some(api_error.to_string())),
            }
            saving.set(false);
        });
    };

    view! {
        <Dialog title=if is_edit { "编辑预设" } else { "新建预设" } subtitle="API Key 由服务端保存到操作系统 keyring，不会写入浏览器存储" on_close=close>
            <form on:submit=save>
                <div class="form-grid">
                    <label class="field"><span>"预设名称"</span><input autofocus disabled=is_edit prop:value=move || name.get() on:input=move |event| name.set(event_target_value(&event)) /></label>
                    <label class="field full"><span>"描述"</span><input prop:value=move || description.get() placeholder="可选" on:input=move |event| description.set(event_target_value(&event)) /></label>
                </div>
                <ProviderModelFields provider_id model_id format preset network retry cache_heartbeat />
                <label class="field full key-field"><span>{if is_edit { "更新 API Key（留空则保留）" } else { "API Key" }}</span><input type="password" autocomplete="off" prop:value=move || key.get() on:input=move |event| key.set(event_target_value(&event)) /></label>
                <p class="form-error" hidden=move || error.get().is_none()>{move || error.get().unwrap_or_default()}</p>
                <div class="dialog-actions"><button type="button" class="button ghost" on:click=move |_| app.modal.set(Some(Modal::Presets))>"取消"</button><button type="submit" class="button primary" disabled=move || saving.get()>{move || if saving.get() { "保存中…" } else { "保存预设" }}</button></div>
            </form>
        </Dialog>
    }
}

#[component]
fn DirectoryBrowser(selected_cwd: RwSignal<Option<String>>) -> impl IntoView {
    let current_path = RwSignal::new(Option::<String>::None);
    let listing = RwSignal::new(Option::<DirectoryListing>::None);
    let loading = RwSignal::new(false);
    let error = RwSignal::new(Option::<String>::None);
    let generation = RwSignal::new(0_u64);
    let requested_path = RwSignal::new(Option::<String>::None);

    // 只接受最后一次浏览请求的响应，避免快速点击目录时旧响应覆盖新目录。
    let load = move |path: Option<String>| {
        requested_path.set(path.clone());
        let current_generation = generation.get_untracked().wrapping_add(1);
        generation.set(current_generation);
        loading.set(true);
        error.set(None);
        spawn_local(async move {
            let response = api::list_directory(path.as_deref()).await;
            if generation.get_untracked() != current_generation {
                return;
            }
            loading.set(false);
            match response {
                Ok(response) => {
                    current_path.set(response.current_path.clone());
                    listing.set(Some(response));
                }
                Err(api_error) => error.set(Some(api_error.to_string())),
            }
        });
    };

    // 始终从虚拟根开始：Windows 显示盘符，其他平台从 `/` 开始。
    load(None);

    let can_go_up =
        move || listing.with(|listing| listing.as_ref().is_some_and(|listing| listing.can_go_up));
    let has_current = move || current_path.get().is_some();
    let is_empty = move || {
        listing.with(|listing| {
            listing
                .as_ref()
                .is_some_and(|listing| listing.directories.is_empty())
        })
    };
    view! {
        <div class="directory-browser">
            <div class="directory-browser-toolbar">
                <code class="directory-current" title=move || current_path.get().unwrap_or_else(|| "根目录".to_owned())>
                    {move || current_path.get().unwrap_or_else(|| "选择磁盘或目录".to_owned())}
                </code>
                <button type="button" class="button ghost small" disabled=move || loading.get() || !can_go_up() on:click=move |_| {
                    let parent = listing.get_untracked().and_then(|listing| listing.parent_path);
                    load(parent);
                }>"上级"</button>
                <button type="button" class="button primary small" disabled=move || loading.get() || !has_current() on:click=move |_| {
                    if let Some(path) = current_path.get_untracked() {
                        selected_cwd.set(Some(path));
                    }
                }>"选择当前目录"</button>
            </div>
            <div class="directory-selected">
                <span>"已选工作目录"</span>
                <code title=move || selected_cwd.get().unwrap_or_else(|| "尚未选择".to_owned())>
                    {move || selected_cwd.get().unwrap_or_else(|| "尚未选择".to_owned())}
                </code>
            </div>
            <div class="directory-list" hidden=move || loading.get() && listing.get().is_none()>
                <For
                    each=move || listing.get().map(|listing| listing.directories).unwrap_or_default()
                    key=|entry| entry.path.clone()
                    children=move |entry| {
                        let path = entry.path.clone();
                        let load = load;
                        view! {
                            <button type="button" class="directory-entry" on:click=move |_| load(Some(path.clone()))>
                                <span class="directory-entry-icon" aria_hidden="true">"▸"</span>
                                <span class="directory-entry-name">{entry.name}</span>
                            </button>
                        }
                    }
                />
            </div>
            <p class="directory-status" hidden=move || !loading.get()>"正在读取目录…"</p>
            <div class="directory-error" hidden=move || error.get().is_none()>
                <span>{move || error.get().unwrap_or_default()}</span>
                <button type="button" class="button ghost small" on:click=move |_| load(requested_path.get_untracked())>"重试"</button>
            </div>
            <p class="list-empty directory-empty" hidden=move || loading.get() || error.get().is_some() || !is_empty()>
                {move || if has_current() { "此目录下没有子目录。" } else { "没有可用的磁盘。" }}
            </p>
        </div>
    }
}

#[component]
fn CreateAgentDialog() -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let name = RwSignal::new(String::new());
    let preset = RwSignal::new(
        app.presets
            .get_untracked()
            .first()
            .map(|preset| preset.name.clone())
            .unwrap_or_default(),
    );
    let cwd = RwSignal::new(Option::<String>::None);
    let saving = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    Effect::new(move |_| {
        if preset.get_untracked().is_empty()
            && let Some(first) = app.presets.get().first()
        {
            preset.set(first.name.clone());
        }
    });
    let close = move || app.modal.set(None);
    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let Some(cwd_value) = cwd.get_untracked() else {
            error.set(Some("必须选择一个工作目录".to_owned()));
            return;
        };
        saving.set(true);
        error.set(None);
        spawn_local(async move {
            match api::create_agent(&name.get_untracked(), &preset.get_untracked(), &cwd_value)
                .await
            {
                Ok(agent) => {
                    app.upsert_agent(agent.clone());
                    app.open_agent(agent.id);
                    app.modal.set(None);
                }
                Err(api_error) => error.set(Some(api_error.to_string())),
            }
            saving.set(false);
        });
    };
    view! {
        <Dialog title="新建 Agent" subtitle="从预设继承模型配置，随后会作为新分屏打开" on_close=close>
            <form on:submit=save>
                <label class="field full"><span>"名称"</span><input autofocus prop:value=move || name.get() placeholder="例如：代码审查" on:input=move |event| name.set(event_target_value(&event)) /></label>
                <label class="field full"><span>"Agent 预设"</span><select prop:value=move || preset.get() on:change=move |event| preset.set(select_target_value(&event))><For each=move || app.presets.get() key=|preset| preset.name.clone() children=move |preset| view! { <option value=preset.name.clone()>{preset.name.clone()}</option> } /></select></label>
                <div class="field full directory-field"><span>"工作目录（必选，创建后不可修改）"</span><DirectoryBrowser selected_cwd=cwd /></div>
                <div class="list-empty" hidden=move || !app.presets.with(|presets| presets.is_empty())>"请先创建一个 Agent 预设。"</div>
                <p class="form-error" hidden=move || error.get().is_none()>{move || error.get().unwrap_or_default()}</p>
                <div class="dialog-actions"><button type="button" class="button ghost" on:click=move |_| app.modal.set(None)>"取消"</button><button type="submit" class="button primary" disabled=move || saving.get() || preset.with(|value| value.is_empty()) || cwd.with(|value| value.is_none())>{move || if saving.get() { "创建中…" } else { "创建并打开" }}</button></div>
            </form>
        </Dialog>
    }
}

#[component]
fn AgentConfigDialog(agent: Agent) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let provider_id = RwSignal::new(agent.provider_id.clone());
    let model_id = RwSignal::new(agent.model_id.clone());
    let format = RwSignal::new(agent.format);
    let preset = RwSignal::new(agent.preset);
    let key = RwSignal::new(String::new());
    let network = NetworkSignals::new(&agent.network_parameter);
    let retry = RetrySignals::new(
        agent.network_error_retry,
        agent.server_error_retry,
        agent.malformed_output_retry,
    );
    let cache_heartbeat = CacheHeartbeatSignals::new(
        agent.cache_heartbeat_interval,
        agent.cache_heartbeat_minimal_context,
    );
    let auto_mode = RwSignal::new(agent.auto_mode);
    let saving = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let agent_name = agent.name.clone();
    let agent_cwd = agent.cwd.clone();
    let close = move || app.modal.set(None);
    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let network_parameter = match network.parse() {
            Ok(parameter) => parameter,
            Err(message) => {
                error.set(Some(message.to_owned()));
                return;
            }
        };
        let (network_error_retry, server_error_retry, malformed_output_retry) = match retry.parse()
        {
            Ok(retry) => retry,
            Err(message) => {
                error.set(Some(message.to_owned()));
                return;
            }
        };
        let (cache_heartbeat_interval, cache_heartbeat_minimal_context) =
            match cache_heartbeat.parse() {
                Ok(cache_heartbeat) => cache_heartbeat,
                Err(message) => {
                    error.set(Some(message.to_owned()));
                    return;
                }
            };
        saving.set(true);
        error.set(None);
        let id = agent.id.clone();
        let key_value = key.get_untracked();
        spawn_local(async move {
            match api::config_agent(
                &id,
                &provider_id.get_untracked(),
                &model_id.get_untracked(),
                format.get_untracked(),
                preset.get_untracked(),
                (!key_value.is_empty()).then_some(key_value.as_str()),
                &network_parameter,
                network_error_retry,
                server_error_retry,
                malformed_output_retry,
                cache_heartbeat_interval,
                cache_heartbeat_minimal_context,
                auto_mode.get_untracked(),
            )
            .await
            {
                Ok(saved) => {
                    app.upsert_agent(saved);
                    app.modal.set(None);
                    app.toast("Agent 配置已保存".to_owned(), false);
                }
                Err(api_error) => error.set(Some(api_error.to_string())),
            }
            saving.set(false);
        });
    };
    view! {
        <Dialog title="配置 Agent" subtitle="仅允许配置离线且未归档的 Agent" on_close=close>
            <form on:submit=save>
                <div class="config-agent-name">"正在配置 "<strong>{agent_name}</strong></div>
                <div class="config-agent-cwd"><span>"工作目录（创建后不可修改）"</span><code title=agent_cwd.clone()>{agent_cwd.clone()}</code></div>
                <ProviderModelFields provider_id model_id format preset network retry cache_heartbeat />
                <div class="settings-section auto-mode-setting">
                    <h3>"执行模式"</h3>
                    <label class="radio-card">
                        <input type="checkbox" checked=move || auto_mode.get() on:change=move |event| {
                            let target: web_sys::HtmlInputElement = event.target().unwrap().unchecked_into();
                            auto_mode.set(target.checked());
                        } />
                        <span><strong>"自动模式"</strong><small>"跳过所有工具审批（包括 Shell）；question 等需要用户输入的交互会直接失败。新建子 Agent 继承此设置。"</small></span>
                    </label>
                </div>
                <label class="field full key-field"><span>"更新 API Key（留空则保留）"</span><input type="password" autocomplete="off" prop:value=move || key.get() on:input=move |event| key.set(event_target_value(&event)) /></label>
                <p class="form-error" hidden=move || error.get().is_none()>{move || error.get().unwrap_or_default()}</p>
                <div class="dialog-actions"><button type="button" class="button ghost" on:click=move |_| app.modal.set(None)>"取消"</button><button type="submit" class="button primary" disabled=move || saving.get()>{move || if saving.get() { "保存中…" } else { "保存配置" }}</button></div>
            </form>
        </Dialog>
    }
}

#[component]
fn CacheHeartbeatDialog(agent: Agent) -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let opened_at = js_sys::Date::now() as i64;
    let initial_max_cache_heartbeat_time = agent
        .max_cache_heartbeat_time
        .filter(|deadline| *deadline > opened_at);
    let initial_cache_heartbeat_duration =
        remaining_cache_heartbeat_hours(initial_max_cache_heartbeat_time, opened_at)
            .unwrap_or_default();
    let cache_heartbeat_duration = RwSignal::new(initial_cache_heartbeat_duration.clone());
    let archived = agent.archived;
    let context_summary = format!("当前上下文：{} tokens", agent.context_size);
    let inference_summary = format!(
        "最近普通推理：{}",
        format_optional_timestamp(agent.last_inference_request_time)
    );
    let heartbeat_summary = format!(
        "最近缓存保活：{}",
        format_optional_timestamp(agent.last_cache_heartbeat_time)
    );
    let interval_summary = format!("心跳间隔：{} 分钟", agent.cache_heartbeat_interval);
    let minimal_context_summary = format!(
        "最小上下文：{} tokens",
        agent.cache_heartbeat_minimal_context
    );
    let saving = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let agent_name = agent.name.clone();
    let close = move || app.modal.set(None);
    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if archived {
            error.set(Some("归档 Agent 不能修改缓存保活".to_owned()));
            return;
        }
        if saving.get_untracked() {
            return;
        }
        let max_cache_heartbeat_time = match cache_heartbeat_deadline_for_save(
            &cache_heartbeat_duration.get_untracked(),
            &initial_cache_heartbeat_duration,
            initial_max_cache_heartbeat_time,
            js_sys::Date::now() as i64,
        ) {
            Ok(deadline) => deadline,
            Err(message) => {
                error.set(Some(message.to_owned()));
                return;
            }
        };
        saving.set(true);
        error.set(None);
        let id = agent.id.clone();
        spawn_local(async move {
            match api::toggle_cache_heartbeat(&id, max_cache_heartbeat_time).await {
                Ok(saved) => {
                    app.upsert_agent(saved);
                    app.modal.set(None);
                    app.toast("缓存保活已更新".to_owned(), false);
                }
                Err(api_error) => error.set(Some(api_error.to_string())),
            }
            saving.set(false);
        });
    };
    view! {
        <Dialog title="缓存保活" subtitle="独立设置保活截止时间；运行、暂停或停止状态均可保存" on_close=close>
            <form on:submit=save>
                <div class="config-agent-name">"正在设置 "<strong>{agent_name}</strong></div>
                <label class="field full cache-heartbeat-duration"><span>"保活时长（小时）"</span><input autofocus type="number" min="0" step="any" placeholder="空或 0 表示不执行保活" disabled=move || archived || saving.get() prop:value=move || cache_heartbeat_duration.get() on:input=move |event| cache_heartbeat_duration.set(event_target_value(&event)) /></label>
                <p class="cache-heartbeat-note">"正数从本次保存时刻起算；未修改已有剩余时长时保留原截止时间。清空或输入 0 可关闭。"</p>
                <div class="cache-heartbeat-summary"><span>{context_summary}</span><span>{inference_summary}</span><span>{heartbeat_summary}</span><span>{interval_summary}</span><span>{minimal_context_summary}</span></div>
                <p class="form-error" hidden=move || error.get().is_none()>{move || error.get().unwrap_or_default()}</p>
                <div class="dialog-actions"><button type="button" class="button ghost" on:click=move |_| app.modal.set(None)>"取消"</button><button type="submit" class="button primary" disabled=move || archived || saving.get()>{move || if saving.get() { "保存中…" } else { "保存保活设置" }}</button></div>
            </form>
        </Dialog>
    }
}

pub(super) fn format_optional_timestamp(timestamp: Option<i64>) -> String {
    let Some(timestamp) = timestamp else {
        return "无".to_owned();
    };
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(timestamp as f64));
    if !date.get_time().is_finite() {
        return timestamp.to_string();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        date.get_full_year(),
        date.get_month() + 1,
        date.get_date(),
        date.get_hours(),
        date.get_minutes(),
        date.get_seconds()
    )
}

fn event_target_value(event: &web_sys::Event) -> String {
    use wasm_bindgen::JsCast;
    event
        .target()
        .unwrap()
        .unchecked_into::<web_sys::HtmlInputElement>()
        .value()
}

fn select_target_value(event: &web_sys::Event) -> String {
    use wasm_bindgen::JsCast;
    event
        .target()
        .unwrap()
        .unchecked_into::<web_sys::HtmlSelectElement>()
        .value()
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

use wasm_bindgen::JsCast;

#[cfg(test)]
mod tests {
    use super::{
        cache_heartbeat_deadline, cache_heartbeat_deadline_for_save,
        remaining_cache_heartbeat_hours,
    };

    const NOW: i64 = 1_700_000_000_000;

    #[test]
    fn cache_heartbeat_hours_convert_to_absolute_unix_milliseconds() {
        assert_eq!(cache_heartbeat_deadline("", NOW), Ok(None));
        assert_eq!(cache_heartbeat_deadline("  ", NOW), Ok(None));
        assert_eq!(cache_heartbeat_deadline("0", NOW), Ok(None));
        assert_eq!(cache_heartbeat_deadline("0.0", NOW), Ok(None));
        assert_eq!(
            cache_heartbeat_deadline("1.5", NOW),
            Ok(Some(NOW + 5_400_000))
        );
        assert_eq!(
            cache_heartbeat_deadline("0.5", NOW),
            Ok(Some(NOW + 1_800_000))
        );
    }

    #[test]
    fn cache_heartbeat_hours_reject_invalid_or_out_of_range_values() {
        for value in ["NaN", "inf", "-inf", "-1", "not-a-number", "1e100"] {
            assert!(
                cache_heartbeat_deadline(value, NOW).is_err(),
                "expected {value:?} to be rejected"
            );
        }
        assert!(cache_heartbeat_deadline("1", i64::MAX).is_err());
    }

    #[test]
    fn remaining_cache_heartbeat_hours_are_precise_and_expire_to_empty() {
        assert_eq!(
            remaining_cache_heartbeat_hours(Some(NOW + 5_400_000), NOW).as_deref(),
            Some("1.5")
        );
        assert_eq!(
            remaining_cache_heartbeat_hours(Some(NOW + 1), NOW).as_deref(),
            Some("0.000000278")
        );
        assert_eq!(remaining_cache_heartbeat_hours(Some(NOW), NOW), None);
        assert_eq!(remaining_cache_heartbeat_hours(Some(NOW - 1), NOW), None);
        assert_eq!(remaining_cache_heartbeat_hours(None, NOW), None);
    }

    #[test]
    fn unchanged_remaining_hours_preserve_the_original_deadline() {
        let original_deadline = NOW + 3_600_000;
        let initial_value = remaining_cache_heartbeat_hours(Some(original_deadline), NOW).unwrap();
        assert_eq!(
            cache_heartbeat_deadline_for_save(
                &initial_value,
                &initial_value,
                Some(original_deadline),
                NOW + 600_000,
            ),
            Ok(Some(original_deadline))
        );
        assert_eq!(
            cache_heartbeat_deadline_for_save("2", &initial_value, Some(original_deadline), NOW),
            Ok(Some(NOW + 7_200_000))
        );
        assert_eq!(
            cache_heartbeat_deadline_for_save("", "", None, NOW),
            Ok(None)
        );
    }
}
