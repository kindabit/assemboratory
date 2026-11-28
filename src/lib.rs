mod entrance;
mod logging;
mod service;
mod system;
mod types;

pub use logging::init as init_logging;
pub use system::System;

use crate::service::provider_store::types::{Format, Preset};

pub async fn playground() -> Result<(), Box<dyn std::error::Error>> {
    let system = System::new("sqlite://assemboratory.sqlite?mode=rwc").await?;

    system
        .upsert_agent_preset(system::agent_preset::UpsertAgentPresetParameter {
            name: "test agent preset".to_string(),
            description: "test agent preset description".to_string(),
            provider_id: "commandcode".to_string(),
            model_id: "deepseek/deepseek-v4.1-flash".to_string(),
            format: Format::OpenAIChatCompletions,
            preset: Preset::Max,
            key: Some("test key".to_string()),
            network_parameter: types::NetworkParameter {
                connection_timeout: 1000,
                streaming_first_token_timeout: 1000,
                streaming_sse_timeout: 1000,
                non_streaming_response_timeout: 100,
            },
        })
        .await?;

    Ok(())
}
