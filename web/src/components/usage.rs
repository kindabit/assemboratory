use leptos::{prelude::*, task::spawn_local};

use crate::{
    api,
    app::AppState,
    models::{UsageStatisticsPage, UsageStatisticsQuery},
};

use super::dialogs::{Dialog, format_optional_timestamp};

const PAGE_SIZE: u32 = 50;
const DAY_MILLISECONDS: i64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum UsageRange {
    Days7,
    Days30,
    All,
}

impl UsageRange {
    fn label(self) -> &'static str {
        match self {
            Self::Days7 => "近 7 天",
            Self::Days30 => "近 30 天",
            Self::All => "全部",
        }
    }

    fn start_time(self, now: i64) -> Option<i64> {
        match self {
            Self::Days7 => Some(now.saturating_sub(7 * DAY_MILLISECONDS)),
            Self::Days30 => Some(now.saturating_sub(30 * DAY_MILLISECONDS)),
            Self::All => None,
        }
    }
}

fn page_count(total: i64, page_size: u32) -> u32 {
    if total <= 0 || page_size == 0 {
        return 1;
    }
    let total = total as u64;
    let page_size = u64::from(page_size);
    total.div_ceil(page_size).min(u64::from(u32::MAX)) as u32
}

fn optional_tokens(value: Option<i64>) -> String {
    value.map_or_else(|| "—".to_owned(), |value| value.to_string())
}

#[component]
pub fn UsageStatisticsDialog() -> impl IntoView {
    let app = use_context::<AppState>().expect("AppState context");
    let range = RwSignal::new(UsageRange::Days30);
    let provider_id = RwSignal::new(String::new());
    let model_id = RwSignal::new(String::new());
    let data = RwSignal::new(Option::<UsageStatisticsPage>::None);
    let loading = RwSignal::new(false);
    let error = RwSignal::new(Option::<String>::None);
    let generation = RwSignal::new(0_u64);

    let load = move |target_page: u32| {
        let now = js_sys::Date::now() as i64;
        let selected_provider = provider_id.get_untracked();
        let selected_model = model_id.get_untracked();
        let parameter = UsageStatisticsQuery {
            start_time: range.get_untracked().start_time(now),
            end_time: Some(now),
            provider_id: (!selected_provider.is_empty()).then_some(selected_provider),
            model_id: (!selected_model.is_empty()).then_some(selected_model),
            page: target_page.max(1),
            page_size: PAGE_SIZE,
        };
        let current_generation = generation.get_untracked().wrapping_add(1);
        generation.set(current_generation);
        loading.set(true);
        error.set(None);
        spawn_local(async move {
            let response = api::query_usage_statistics(&parameter).await;
            if generation.get_untracked() != current_generation {
                return;
            }
            loading.set(false);
            match response {
                Ok(response) => data.set(Some(response)),
                Err(api_error) => error.set(Some(api_error.to_string())),
            }
        });
    };
    load(1);

    let close = move || app.modal.set(None);
    let current_page = move || data.get().map(|data| data.page).unwrap_or(1);
    let total_pages = move || {
        data.get()
            .map(|data| page_count(data.total, data.page_size))
            .unwrap_or(1)
    };
    let is_empty = move || data.get().is_some_and(|data| data.rows.is_empty());
    let has_next_page = move || current_page() < total_pages();

    view! {
        <Dialog title="用量统计" subtitle="按时间、Provider 与模型查询已完成请求的 token 用量" on_close=close>
            <div class="usage-dialog">
                <form class="usage-filters" on:submit=move |event| {
                    event.prevent_default();
                    load(1);
                }>
                    <div class="usage-range" role="group" aria_label="时间范围">
                        {[UsageRange::Days7, UsageRange::Days30, UsageRange::All]
                            .into_iter()
                            .map(|value| {
                                view! {
                                    <button
                                        type="button"
                                        class:active=move || range.get() == value
                                        on:click=move |_| {
                                            range.set(value);
                                            load(1);
                                        }
                                    >{value.label()}</button>
                                }
                            })
                            .collect_view()}
                    </div>
                    <label class="field"><span>"Provider"</span>
                        <select prop:value=move || provider_id.get() on:change=move |event| {
                            provider_id.set(event_target_value(&event));
                            model_id.set(String::new());
                        }>
                            <option value="">"全部 Provider"</option>
                            <For
                                each=move || app.providers.get()
                                key=|provider| provider.id.clone()
                                children=move |provider| view! { <option value=provider.id.clone()>{provider.name}</option> }
                            />
                        </select>
                    </label>
                    <label class="field"><span>"模型"</span>
                        <select disabled=move || provider_id.get().is_empty() prop:value=move || model_id.get() on:change=move |event| model_id.set(event_target_value(&event))>
                            <option value="">"全部模型"</option>
                            <For
                                each=move || {
                                    let selected = provider_id.get();
                                    app.providers.get().into_iter()
                                        .find(|provider| provider.id == selected)
                                        .map(|provider| provider.models)
                                        .unwrap_or_default()
                                }
                                key=|model| model.id.clone()
                                children=move |model| view! { <option value=model.id.clone()>{model.name}</option> }
                            />
                        </select>
                        <small class="field-hint">"这里列出当前 Provider 下的全部模型"</small>
                    </label>
                    <button type="submit" class="button primary" disabled=move || loading.get()>
                        {move || if loading.get() { "查询中…" } else { "查询" }}
                    </button>
                </form>

                <div class="usage-summary">
                    {move || {
                        let summary = data.get().map(|data| data.summary).unwrap_or_default();
                        [
                            ("请求数", summary.request_count),
                            ("Prompt tokens", summary.prompt_tokens),
                            ("缓存命中", summary.cache_hit_tokens),
                            ("缓存未命中", summary.cache_miss_tokens),
                            ("Completion tokens", summary.completion_tokens),
                            ("思维链 tokens", summary.reasoning_tokens),
                            ("输出 tokens", summary.output_tokens),
                        ]
                        .into_iter()
                        .map(|(label, value)| view! {
                            <div class="usage-stat-card"><span>{label}</span><strong>{value}</strong></div>
                        })
                        .collect_view()
                    }}
                </div>

                <p class="directory-status" hidden=move || !loading.get()>"正在读取用量统计…"</p>
                <div class="usage-error" hidden=move || error.get().is_none()>
                    <span>{move || error.get().unwrap_or_default()}</span>
                    <button type="button" class="button ghost small" on:click=move |_| load(current_page())>"重试"</button>
                </div>
                <p class="list-empty" hidden=move || loading.get() || error.get().is_some() || !is_empty()>
                    "所选范围内没有用量记录。"
                </p>

                <div class="usage-table-wrap" hidden=move || data.get().is_none_or(|data| data.rows.is_empty())>
                    <table class="usage-table">
                        <thead><tr>
                            <th>"时间"</th><th>"Provider"</th><th>"模型"</th>
                            <th class="num">"Prompt"</th><th class="num">"命中"</th><th class="num">"未命中"</th>
                            <th class="num">"Completion"</th><th class="num">"思维链"</th><th class="num">"输出"</th>
                        </tr></thead>
                        <tbody>
                            <For
                                each=move || data.get().map(|data| data.rows).unwrap_or_default()
                                key=|row| row.id
                                children=move |row| view! {
                                    <tr>
                                        <td>{format_optional_timestamp(Some(row.created_at))}</td>
                                        <td>{row.provider_id}</td>
                                        <td class="model-cell" title=row.model_id.clone()>{row.model_id.clone()}</td>
                                        <td class="num">{optional_tokens(row.prompt_tokens)}</td>
                                        <td class="num">{optional_tokens(row.cache_hit_tokens)}</td>
                                        <td class="num">{optional_tokens(row.cache_miss_tokens)}</td>
                                        <td class="num">{optional_tokens(row.completion_tokens)}</td>
                                        <td class="num">{optional_tokens(row.reasoning_tokens)}</td>
                                        <td class="num">{optional_tokens(row.output_tokens)}</td>
                                    </tr>
                                }
                            />
                        </tbody>
                    </table>
                </div>

                <div class="usage-pagination" hidden=move || data.get().is_none_or(|data| data.total == 0)>
                    <button
                        type="button"
                        class="button ghost small"
                        disabled=move || loading.get() || current_page() <= 1
                        on:click=move |_| load(current_page().saturating_sub(1))
                    >"上一页"</button>
                    <span class="page-label">{move || format!("第 {} / {} 页 · 共 {} 条", current_page(), total_pages(), data.get().map(|data| data.total).unwrap_or(0))}</span>
                    <button
                        type="button"
                        class="button ghost small"
                        disabled=move || loading.get() || !has_next_page()
                        on:click=move |_| load(current_page().saturating_add(1))
                    >"下一页"</button>
                </div>
            </div>
        </Dialog>
    }
}

fn event_target_value(event: &web_sys::Event) -> String {
    use wasm_bindgen::JsCast;
    event
        .target()
        .unwrap()
        .unchecked_into::<web_sys::HtmlSelectElement>()
        .value()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_count_handles_empty_partial_and_large_results() {
        assert_eq!(page_count(0, 50), 1);
        assert_eq!(page_count(1, 50), 1);
        assert_eq!(page_count(50, 50), 1);
        assert_eq!(page_count(51, 50), 2);
        assert_eq!(page_count(101, 50), 3);
        assert_eq!(page_count(10, 0), 1);
    }
}
