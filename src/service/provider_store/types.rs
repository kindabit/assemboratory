use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum ProviderTag {
    CommandCode,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum ManufacturerTag {
    Deepseek,
    ZAi,
    InclusionAi,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum ModelTag {
    DeepseekFlash,
    GlmFlash,
    LingFlash,
}

/// 推理请求的整体格式，如 OpenAI Chat Completions 、 OpenAI Responses 和 Anthropic Messages
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Format {
    OpenAIChatCompletions,
}

impl Format {
    pub fn to_string(&self) -> String {
        match self {
            Format::OpenAIChatCompletions => "OpenAIChatCompletions".to_string(),
        }
    }

    pub fn from_string(s: &str) -> Option<Self> {
        match s {
            "OpenAIChatCompletions" => Some(Self::OpenAIChatCompletions),
            _ => None,
        }
    }
}

/// 和具体厂商、具体推理服务提供商无关的模型推理预设
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Preset {
    Off,
    Low,
    Medium,
    High,
    Max,
}

impl Preset {
    pub fn to_string(&self) -> String {
        match self {
            Preset::Off => "Off".to_string(),
            Preset::Low => "Low".to_string(),
            Preset::Medium => "Medium".to_string(),
            Preset::High => "High".to_string(),
            Preset::Max => "Max".to_string(),
        }
    }

    pub fn from_string(s: &str) -> Option<Self> {
        match s {
            "Off" => Some(Self::Off),
            "Low" => Some(Self::Low),
            "Medium" => Some(Self::Medium),
            "High" => Some(Self::High),
            "Max" => Some(Self::Max),
            _ => None,
        }
    }
}

/// 模型能够接受的输入模态和模型的输出模态
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Modality {
    Text,
    Image,
    Video,
    Audio,
}

impl Modality {
    /// Text 表示提示词能力，不表示接受文本文件作为媒体附件。
    pub fn from_media_mime(mime: &str) -> Option<Self> {
        if mime.starts_with("image/") {
            Some(Self::Image)
        } else if mime.starts_with("video/") {
            Some(Self::Video)
        } else if mime.starts_with("audio/") {
            Some(Self::Audio)
        } else {
            None
        }
    }
}

impl Modality {
    pub fn to_string(&self) -> String {
        match self {
            Modality::Text => "Text".to_string(),
            Modality::Image => "Image".to_string(),
            Modality::Video => "Video".to_string(),
            Modality::Audio => "Audio".to_string(),
        }
    }

    pub fn from_string(s: &str) -> Option<Self> {
        match s {
            "Text" => Some(Self::Text),
            "Image" => Some(Self::Image),
            "Video" => Some(Self::Video),
            "Audio" => Some(Self::Audio),
            _ => None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Model {
    id: String,
    name: String,

    /// 调用方能够使用哪些格式去调用这个模型
    formats: Vec<Format>,

    /// 调用方能够使用哪些推理预设
    presets: Vec<Preset>,
    input_modalities: Vec<Modality>,
    output_modalities: Vec<Modality>,
    context_limit: i32,
    manufacturer_tag: ManufacturerTag,
    model_tag: ModelTag,
}

impl Model {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn formats(&self) -> &[Format] {
        &self.formats
    }

    pub fn presets(&self) -> &[Preset] {
        &self.presets
    }

    pub fn input_modalities(&self) -> &[Modality] {
        &self.input_modalities
    }

    pub fn output_modalities(&self) -> &[Modality] {
        &self.output_modalities
    }

    pub fn context_limit(&self) -> i32 {
        self.context_limit
    }

    pub fn manufacturer_tag(&self) -> ManufacturerTag {
        self.manufacturer_tag
    }

    pub fn model_tag(&self) -> ModelTag {
        self.model_tag
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Endpoints(HashMap<Format, String>);

impl Endpoints {
    pub fn get_endpoint(&self, format: Format) -> Option<&str> {
        self.0.get(&format).map(String::as_str)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Provider {
    id: String,
    name: String,
    models: Vec<Model>,
    endpoints: Endpoints,
    provider_tag: ProviderTag,
}

impl Provider {
    pub fn new(json: &str) -> Self {
        serde_json::from_str(json).expect("fail to parse provider metadata")
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn models(&self) -> &[Model] {
        &self.models
    }

    pub fn get_model_by_id(&self, model_id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id() == model_id)
    }

    pub fn validate_model_id(&self, model_id: &str) -> bool {
        self.get_model_by_id(model_id).is_some()
    }

    pub fn validate_preset(&self, model_id: &str, preset: Preset) -> bool {
        if let Some(model) = self.get_model_by_id(model_id) {
            model.presets().iter().find(|p| **p == preset).is_some()
        } else {
            false
        }
    }

    pub fn validate_format(&self, model_id: &str, format: Format) -> bool {
        if let Some(model) = self.get_model_by_id(model_id) {
            model.formats().iter().find(|f| **f == format).is_some()
        } else {
            false
        }
    }

    pub fn get_endpoint(&self, format: Format) -> Option<&str> {
        self.endpoints.get_endpoint(format)
    }

    pub fn provider_tag(&self) -> ProviderTag {
        self.provider_tag
    }
}
