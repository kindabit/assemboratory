//! 内置工具

// child_agent 与 search 只被同级的工具模块共用，不对外暴露
mod child_agent;
mod search;

pub(super) mod command_child_agent;
pub(super) mod edit_line;
pub(super) mod glob;
pub(super) mod grep;
pub(super) mod list_agent_presets;
pub(super) mod list_closed_neighbourhood;
pub(super) mod question;
pub(super) mod read_media;
pub(super) mod read_text;
pub(super) mod replace;
pub(super) mod shell;
pub(super) mod spawn_child_agent;
pub(super) mod web_fetch;
pub(super) mod write;
