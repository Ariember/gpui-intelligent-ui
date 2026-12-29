//! OpenUI Lang programs and reactive, native GPUI views.
#![cfg_attr(feature = "native", doc = include_str!("../README.md"))]
#![forbid(unsafe_code)]

mod answer;
mod eval;
mod functions;
mod host;
mod lang;
mod model;
pub use answer::{HostPrompt, PromptOptions, SavedAnswer, ToolDescription};
pub use host::{Capabilities, PatchError, Revision, ToolSubmission};
#[cfg(feature = "native")]
mod native;
#[cfg(feature = "network")]
mod network;
#[cfg(feature = "network")]
pub use network::Network;
mod runtime;
#[cfg(feature = "native")]
pub use native::{
    AnswerBlock, BlockEvent, HostEvent, ImageAsset, ImageRequest, IntelligentUi, Language, MapData,
    MapRequest, Palette, Services, StreetNetwork, SubmissionId, SubmissionState, Switch, UiEvent,
    ViewOptions,
};

pub use lang::{Program, Stream, is_openui_fence};
pub use model::{Action, Arg, Component, Document, Effect, Node, Query, QueryStatus};
pub use runtime::{Prepared, Runtime};
pub use serde_json::Value;

/// Start point for a new standalone viewer with the bundled Lucide assets.
/// An existing GPUI host should keep using its own application and window.
#[cfg(feature = "gallery")]
pub fn standalone_application() -> gpui::Application {
    gpui_platform::application().with_assets(gpui_kit_assets::AllAssets)
}

/// For a dedicated model call returning a single raw program.
pub const SYSTEM_PROMPT: &str = concat!(
    "Respond with a single valid OpenUI Lang program. Output only the program, without Markdown fences or explanations.\n\n",
    include_str!("prompt.txt")
);

/// For embedding interactive answers alongside an existing Markdown chat format.
pub const FENCED_PROMPT: &str = concat!(
    "When an interactive answer would help, put one complete OpenUI Lang program inside a Markdown code block with the language tag openui. ",
    "Apply the following rules inside that block only. Keep normal prose and unrelated code outside it.\n\n",
    include_str!("prompt.txt")
);

pub type State = serde_json::Map<String, Value>;
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("OpenUI {line}:{column}: {message}")]
    Syntax {
        line: usize,
        column: usize,
        message: String,
    },
    #[error("missing root declaration")]
    MissingRoot,
    #[error("unresolved reference: {0}")]
    Unresolved(String),
    #[error("cyclic reference: {0}")]
    Cycle(String),
    #[error("unknown OpenUI call: {0}")]
    Unknown(String),
    #[error("OpenUI limit exceeded: {0}")]
    Limit(&'static str),
    #[error("invalid OpenUI value: {0}")]
    Invalid(&'static str),
    #[error("only absolute HTTP(S) links without credentials are supported")]
    UnsafeUrl,
    #[error("form validation failed")]
    Validation(std::collections::BTreeMap<String, String>),
    #[error("query is no longer active")]
    StaleQuery,
}

/// Call a pure data function, including the leading @ if preferred. As in
/// OpenUI, invalid argument values yield JSON null. Unknown names are errors.
pub fn evaluate_function(name: &str, args: &[Value]) -> Result<Value> {
    eval::check_arguments(args)?;
    let value = functions::call(name.strip_prefix('@').unwrap_or(name), args)?.unwrap_or_default();
    eval::check_value(&value)?;
    Ok(value)
}
