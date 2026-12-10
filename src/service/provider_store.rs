pub mod types;

use thiserror::Error;

use crate::service::provider_store::types::{Format, Modality, Model, Preset, Provider};

pub struct ProviderStore {
    providers: Vec<Provider>,
}

impl ProviderStore {
    pub fn new(providers: Vec<Provider>) -> Self {
        Self { providers }
    }

    pub fn providers(&self) -> &[Provider] {
        &self.providers
    }

    pub fn validate_quad<'a>(
        &'a self,
        provider_id: &str,
        model_id: &str,
        format: Format,
        preset: Preset,
    ) -> Result<(&'a Provider, &'a Model), ValidateQuadError> {
        let provider = self
            .providers
            .iter()
            .find(|provider| provider.id() == provider_id)
            .ok_or_else(|| ValidateQuadError::UnknownProvider {
                provider_id: provider_id.to_owned(),
            })?;
        let model =
            provider
                .get_model_by_id(model_id)
                .ok_or_else(|| ValidateQuadError::UnknownModel {
                    provider_id: provider.id().to_owned(),
                    model_id: model_id.to_owned(),
                })?;
        if !provider.validate_format(model.id(), format) {
            return Err(ValidateQuadError::UnsupportedFormat {
                provider_id: provider.id().to_owned(),
                model_id: model.id().to_owned(),
                format,
            });
        }
        if !provider.validate_preset(model.id(), preset) {
            return Err(ValidateQuadError::UnsupportedPreset {
                provider_id: provider.id().to_owned(),
                model_id: model.id().to_owned(),
                preset,
            });
        }
        Ok((provider, model))
    }

    /// 查询指定模型的输入模态；provider 或 model 不存在时返回 None。
    pub fn input_modalities(&self, provider_id: &str, model_id: &str) -> Option<&[Modality]> {
        self.providers
            .iter()
            .find(|provider| provider.id() == provider_id)
            .and_then(|provider| provider.get_model_by_id(model_id))
            .map(Model::input_modalities)
    }

    pub fn validate_input_modality(
        &self,
        provider_id: &str,
        model_id: &str,
        mime: &str,
    ) -> Result<(), ValidateInputModalityError> {
        let provider = self
            .providers
            .iter()
            .find(|provider| provider.id() == provider_id)
            .ok_or_else(|| ValidateInputModalityError::UnknownProvider {
                provider_id: provider_id.to_owned(),
            })?;
        let model = provider.get_model_by_id(model_id).ok_or_else(|| {
            ValidateInputModalityError::UnknownModel {
                provider_id: provider_id.to_owned(),
                model_id: model_id.to_owned(),
            }
        })?;
        let supported = Modality::from_media_mime(mime)
            .is_some_and(|modality| model.input_modalities().contains(&modality));
        if !supported {
            return Err(ValidateInputModalityError::UnsupportedMedia {
                model_id: model.id().to_owned(),
                mime: mime.to_owned(),
            });
        }
        Ok(())
    }
}

pub fn create_provider_store() -> ProviderStore {
    ProviderStore::new(vec![
        Provider::new(include_str!("./provider_store/data/commandcode.json")),
        Provider::new(include_str!("./provider_store/data/opencode_go.json")),
        Provider::new(include_str!("./provider_store/data/deepseek.json")),
        Provider::new(include_str!(
            "./provider_store/data/kimi_for_coding_cn.json"
        )),
        Provider::new(include_str!(
            "./provider_store/data/minimax_token_plan_cn.json"
        )),
    ])
}

#[derive(Clone, Debug, Error)]
pub enum ValidateInputModalityError {
    #[error("unknown provider {provider_id}")]
    UnknownProvider { provider_id: String },
    #[error("unknown model {model_id} of provider {provider_id}")]
    UnknownModel {
        provider_id: String,
        model_id: String,
    },
    #[error("model {model_id} does not support media with MIME {mime:?}")]
    UnsupportedMedia { model_id: String, mime: String },
}

#[derive(Error, Debug)]
pub enum ValidateQuadError {
    #[error("unknown provider {provider_id}")]
    UnknownProvider { provider_id: String },
    #[error("unknown model {model_id} of provider {provider_id}")]
    UnknownModel {
        provider_id: String,
        model_id: String,
    },
    #[error("unsupported format {format:?} of model {model_id} of provider {provider_id}")]
    UnsupportedFormat {
        provider_id: String,
        model_id: String,
        format: Format,
    },
    #[error("unsupported preset {preset:?} of model {model_id} of provider {provider_id}")]
    UnsupportedPreset {
        provider_id: String,
        model_id: String,
        preset: Preset,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_go_metadata_is_registered() {
        let store = create_provider_store();
        let (provider, model) = store
            .validate_quad(
                "opencode_go",
                "deepseek-v4.1-flash",
                Format::OpenAIChatCompletions,
                Preset::High,
            )
            .unwrap();

        assert_eq!(model.name(), "DeepSeek V4.1 Flash 1017");
        assert_eq!(
            model.presets(),
            &[Preset::Off, Preset::Low, Preset::High, Preset::Max]
        );
        assert_eq!(
            provider.get_endpoint(Format::OpenAIChatCompletions),
            Some("https://opencode.ai/inference/go/openai/v1/chat/completions")
        );
        assert!(matches!(
            store.validate_quad(
                "opencode_go",
                "deepseek-v4.1-flash",
                Format::OpenAIChatCompletions,
                Preset::Medium,
            ),
            Err(ValidateQuadError::UnsupportedPreset { .. })
        ));
    }

    #[test]
    fn direct_provider_metadata_is_registered() {
        let store = create_provider_store();
        for (provider_id, model_id, preset, endpoint) in [
            (
                "deepseek",
                "deepseek-flash",
                Preset::Off,
                "https://api.deepseek.com/chat/completions",
            ),
            (
                "kimi_for_coding_cn",
                "k3.1-pro",
                Preset::High,
                "https://api.kimi.com/coding/v1/chat/completions",
            ),
            (
                "minimax_token_plan_cn",
                "MiniMax-M4",
                Preset::Medium,
                "https://api.minimax.cn/v1/chat/completions",
            ),
        ] {
            let (provider, _) = store
                .validate_quad(provider_id, model_id, Format::OpenAIChatCompletions, preset)
                .unwrap();
            assert_eq!(
                provider.get_endpoint(Format::OpenAIChatCompletions),
                Some(endpoint)
            );
        }
    }
}
