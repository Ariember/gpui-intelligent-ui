//! Public boundaries for a chat host. No files or credentials are managed here.
use crate::{Error, Result, Runtime, State, eval::check_state};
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
        self.build(crate::FENCED_PROMPT)
    }
    pub fn standalone(&self) -> String {
        self.build(crate::SYSTEM_PROMPT)
    }

    fn build(&self, base: &str) -> String {
        if self == &Self::default() {
            return base.into();
        }
        let mut text = base.replace(
            "Do not emit HTML, scripts or external media.",
            "Do not emit HTML or scripts. Use only the additional capabilities listed below. Never invent URLs or tool names.",
        );
        if self.map {
            text = text.replace("route draws straight segments in marker order", "route requests a path from the host in marker order, with a labeled straight-line preview when unavailable");
        }
        text.push_str("\n## Enabled capabilities\n");
        for (included, signature) in [
            (
                self.image,
                r#"Image(src: string, alt: string, aspectRatio?: number, radius?: Radius, fit?: "cover" | "contain") — Only a URL supplied by a user or an authorized tool."#,
            ),
            (
                self.search_image,
                r#"SearchImage(query: string, aspectRatio?: number, radius?: Radius, fit?: "cover" | "contain") — Use a short, specific search term."#,
            ),
            (
                self.youtube,
                r#"YouTube(video: string, title?: string) — Use a known video ID or supplied URL."#,
            ),
        ] {
            if included {
                text.push_str(signature);
                text.push('\n');
            }
        }
        if !self.tools.is_empty() {
            text.push_str("Query(tool: string, params: object, initialData?: any, refreshSeconds?: number) — Use only these read-only tools. Omit refreshSeconds unless periodic updates are requested.\n");
            for tool in &self.tools {
                text.push_str(&format!("- {} {}\n", tool.name, tool.description));
            }
        }
        text
    }
}
