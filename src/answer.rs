//! Public boundaries for a chat host. No files or credentials are managed here.
use crate::{Capabilities, Component, Error, Result, Runtime, State, Value, eval::check_state};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedAnswer {
    version: u8,
    scope: String,
    fields: State,
}

const MAX_SNAPSHOT: usize = 2 * 1024 * 1024;

fn allowed(state: &State, keys: &[&str]) -> Result<State> {
    let mut out = State::new();
    for &field in keys {
        let key = Runtime::state_key(field)?;
        if let Some(value) = state.get(key) {
            out.insert(key.into(), value.clone());
        }
    }
    check_state(&out)?;
    Ok(out)
}

impl SavedAnswer {
    /// Use a stable scope containing the conversation, message, revision and block.
    /// Only the requested fields are serialized. Store the resulting JSON in the host.
    pub fn capture(scope: &str, runtime: &Runtime, keys: &[&str]) -> Result<String> {
        if scope.trim().is_empty() || scope.len() > 1024 {
            return Err(Error::Invalid("invalid answer scope"));
        }
        let snapshot = Self {
            version: 1,
            scope: scope.to_string(),
            fields: allowed(runtime.state(), keys)?,
        };
        let json =
            serde_json::to_string(&snapshot).map_err(|_| Error::Invalid("answer snapshot"))?;
        if json.len() > MAX_SNAPSHOT {
            return Err(Error::Limit("answer snapshot"));
        }
        Ok(json)
    }

    /// The current allowlist also applies when reading previously saved data.
    pub fn decode(json: &str, scope: &str, keys: &[&str]) -> Result<State> {
        if json.len() > MAX_SNAPSHOT {
            return Err(Error::Limit("answer snapshot"));
        }
        let saved: Self =
            serde_json::from_str(json).map_err(|_| Error::Invalid("answer snapshot"))?;
        if saved.version != 1
            || scope.trim().is_empty()
            || scope.len() > 1024
            || saved.scope != scope
        {
            return Err(Error::Invalid("answer version or scope mismatch"));
        }
        allowed(&saved.fields, keys)
    }
}

/// Tool names and schemas provided by the host. Never include secrets in descriptions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolDescription {
    name: String,
    description: String,
}

/// Only advertise services enabled for this conversation. The default is entirely offline.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PromptOptions {
    pub image: bool,
    pub search_image: bool,
    pub map: bool,
    pub youtube: bool,
    pub tools: Vec<ToolDescription>,
}

pub(crate) fn check_tool(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 128
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-/".contains(&b))
    {
        return Err(Error::Invalid("invalid tool name"));
    }
    Ok(())
}

impl PromptOptions {
    pub fn tool(mut self, name: &str, description: &str) -> Result<Self> {
        check_tool(name)?;
        if self.tools.len() >= 32
            || self.tools.iter().any(|tool| tool.name == name)
            || description.trim().is_empty()
            || description.len() > 4096
            || description.contains(['\r', '\n'])
        {
            return Err(Error::Invalid("invalid or duplicate tool description"));
        }
        self.tools.push(ToolDescription {
            name: name.into(),
            description: description.into(),
        });
        Ok(self)
    }

    pub fn fenced(&self) -> String {
        self.for_host(Capabilities::default()).fenced()
    }
    pub fn standalone(&self) -> String {
        self.for_host(Capabilities::default()).standalone()
    }
    pub fn compact(&self) -> String {
        self.for_host(Capabilities::default()).compact()
    }
    pub fn manifest(&self) -> Value {
        self.for_host(Capabilities::default()).manifest()
    }

    /// Describe optional gestures using the same flags passed to the view.
    /// These declarations never grant permission to execute requests.
    pub fn for_host(&self, capabilities: Capabilities) -> HostPrompt<'_> {
        HostPrompt {
            options: self,
            capabilities,
        }
    }
}

/// Per-conversation prompt projection. Only enabled extensions are advertised.
#[derive(Clone, Copy, Debug)]
pub struct HostPrompt<'a> {
    options: &'a PromptOptions,
    capabilities: Capabilities,
}

impl HostPrompt<'_> {
    pub fn fenced(&self) -> String {
        self.build(crate::FENCED_PROMPT)
    }
    pub fn standalone(&self) -> String {
        self.build(crate::SYSTEM_PROMPT)
    }
    /// Short OpenUI instructions for injection into a Markdown conversation.
    pub fn compact(&self) -> String {
        self.build(include_str!("compact.txt"))
    }

    /// Stable call names for a host or prompt builder. No user state is included.
    pub fn manifest(&self) -> Value {
        let opts = self.options;
        let caps = self.capabilities;
        let components = Component::ALL
            .iter()
            .filter_map(|&kind| {
                let enabled = match kind {
                    Component::HtmlView => false,
                    Component::Image => opts.image,
                    Component::SearchImage => opts.search_image,
                    Component::Map | Component::MapMarker => opts.map,
                    Component::YouTube => opts.youtube,
                    Component::Gallery | Component::ImageCompare => caps.resources,
                    Component::FileLink => caps.file_links,
                    _ => true,
                };
                enabled.then(|| kind.name())
            })
            .collect::<Vec<_>>();
        let functions = include_str!("prompt.txt")
            .lines()
            .filter(|line| line.starts_with('@'))
            .filter_map(|line| line.split_once('(').map(|(name, _)| name))
            .collect::<Vec<_>>();
        let mut actions = vec![
            "@Set",
            "@Reset",
            "@ToAssistant",
            "@OpenUrl",
            "@CopyToClipboard",
        ];
        if caps.tool_submit {
            actions.push("@Submit");
        }
        let mut manifest = serde_json::json!({
            "language": "OpenUI Lang", "version":"1.0", "fence":"openui",
            "components": components, "functions": functions, "actions": actions
        });
        if !opts.tools.is_empty() {
            manifest["Query"] = serde_json::json!(&opts.tools);
        }
        if caps.resources && caps.lightbox {
            manifest["lightbox"] = Value::Bool(true);
        }
        manifest
    }

    fn build(&self, base: &str) -> String {
        let opts = self.options;
        let caps = self.capabilities;
        if opts == &PromptOptions::default()
            && !caps.resources
            && !caps.file_links
            && !caps.tool_submit
        {
            return base.into();
        }
        let mut text = base.replace(
            "Do not emit HTML, scripts or external media.",
            "Do not emit HTML or scripts. Use only the additional capabilities listed below. Never invent URLs or tool names.",
        );
        text.push_str("\n## Enabled capabilities\n");
        for (included, signature) in [
            (
                opts.image,
                r#"Image(src: string, alt: string, aspectRatio?: number, radius?: Radius, fit?: "cover" | "contain") — Only a URL supplied by a user or an authorized tool."#,
            ),
            (
                opts.search_image,
                r#"SearchImage(query: string, aspectRatio?: number, radius?: Radius, fit?: "cover" | "contain") — Use a short, specific search term."#,
            ),
            (
                opts.youtube,
                r#"YouTube(video: string, title?: string) — Use a known video ID or supplied URL."#,
            ),
            (
                opts.map,
                "Map(markers: MapMarker[], route?: boolean, selected?: $binding<string>, height?: number) — route requests a path from the host in marker order. The selected value is the marker label.\nMapMarker(label: string, lat: number, lng: number, category?: string, icon?: string)",
            ),
            (
                caps.resources,
                "Gallery(items: {id, caption?}[], height?: number) — Up to 32 items with host-provided opaque IDs only. Never use paths or URLs.\nImageCompare(items: {id, caption?}[], height?: number) — Exactly two such items in before/after order.",
            ),
            (
                caps.resources && caps.lightbox,
                "Clicking an available host image requests a lightbox.",
            ),
            (
                caps.file_links,
                "FileLink(label: string, resourceId: string, line?: number) — Request navigation to a host-provided opaque ID, optionally at a positive line number. Never use a path.",
            ),
            (
                caps.tool_submit,
                "Button(label, @Submit(action_id, context?)) — Inside Form only. Use an explicit host-provided action ID. This must be the only step. Submit validated bound fields to the host, never via @ToAssistant. Omit sensitive context.",
            ),
        ] {
            if included {
                text.push_str(signature);
                text.push('\n');
            }
        }
        if !opts.tools.is_empty() {
            text.push_str("Query(tool: string, params: object, initialData?: any, refreshSeconds?: number) — Use only these read-only tools. Omit refreshSeconds unless periodic updates are requested.\n");
            for tool in &opts.tools {
                text.push_str(&format!("- {} {}\n", tool.name, tool.description));
            }
        }
        text
    }
}
