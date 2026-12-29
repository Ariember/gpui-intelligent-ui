use crate::{
    Arg, Component, Document, Effect, Error, Node, Program, Query, Result, State, Value,
    eval::{Evaluator, Replies, check_state, check_value},
    functions::{display, numeric},
    lang::{Expr, Expression},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// A program with its first evaluated frame. Can be prepared on a background
/// executor and moved to the GPUI thread without parsing or evaluating again.
#[derive(Debug)]
pub struct Prepared {
    pub(crate) runtime: Runtime,
    pub(crate) document: Document,
}

impl Prepared {
    pub fn parse(source: &str) -> Result<Self> {
        Runtime::parse(source)?.prepare()
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn into_runtime(self) -> Runtime {
        self.runtime
    }
}

/// The state of one answer. The host owns its persistence and all external I/O.
#[derive(Debug, Clone)]
pub struct Runtime {
    program: Arc<Program>,
    state: State,
    defaults: Arc<State>,
    default_warnings: Arc<[String]>,
    edited: BTreeSet<String>,
    replies: Arc<Replies>,
}

impl Runtime {
    pub fn parse(source: &str) -> Result<Self> {
        Self::new(Program::parse(source)?)
    }

    pub fn new(program: Program) -> Result<Self> {
        let (defaults, warnings) = Evaluator::new(&program, &State::new(), &vec![]).defaults()?;
        check_state(&defaults)?;
        Ok(Self {
            program: Arc::new(program),
            state: defaults.clone(),
            defaults: Arc::new(defaults),
            default_warnings: warnings.into(),
            edited: BTreeSet::new(),
            replies: Arc::default(),
        })
    }

    /// Replace a preview of the same message. User edits survive later declarations.
    /// Use a fresh Runtime for a different message.
    pub fn update_program(&mut self, program: Program) -> Result<()> {
        let mut next = Self::new(program)?;
        for key in &self.edited {
            if let Some(v) = self.state.get(key) {
                next.state.insert(key.clone(), v.clone());
                next.edited.insert(key.clone());
            }
        }
        check_state(&next.state)?;
        next.replies = std::mem::take(&mut self.replies);
        *self = next;
        Ok(())
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    #[cfg(feature = "native")]
    pub(crate) fn retain_active(&mut self, document: &Document) {
        if !self.replies.is_empty() {
            Arc::make_mut(&mut self.replies)
                .retain(|(q, _)| document.queries.iter().any(|(active, _)| active == q));
        }
    }

    /// Restore a host snapshot, keeping defaults for fields absent from it.
    pub fn restore(&mut self, snapshot: State) -> Result<()> {
        let mut next = self.clone();
        next.state = (*next.defaults).clone();
        next.edited.clear();
        for (key, value) in snapshot {
            let key = Self::state_key(&key)?;
            next.state.insert(key.to_owned(), value);
            next.edited.insert(key.to_owned());
        }
        check_state(&next.state)?;
        *self = next;
        Ok(())
    }

    pub(crate) fn state_key(key: &str) -> Result<&str> {
        let key = key.strip_prefix('$').unwrap_or(key);
        if key.is_empty()
            || !key
                .bytes()
                .enumerate()
                .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()))
        {
            return Err(Error::Invalid("invalid state key"));
        }
        Ok(key)
    }

    pub fn set(&mut self, key: &str, value: Value) -> Result<()> {
        let key = Self::state_key(key)?;
        let old = self.state.insert(key.to_owned(), value);
        if let Err(err) = check_state(&self.state) {
            if let Some(old) = old {
                self.state.insert(key.to_owned(), old);
            } else {
                self.state.remove(key);
            }
            return Err(err);
        }
        self.edited.insert(key.to_owned());
        Ok(())
    }

    pub fn reset(&mut self, key: &str) {
        let key = key.strip_prefix('$').unwrap_or(key);
        self.edited.remove(key);
        if let Some(v) = self.defaults.get(key) {
            self.state.insert(key.to_owned(), v.clone());
        } else {
            self.state.remove(key);
        }
    }

    pub fn reset_all(&mut self) {
        self.state = (*self.defaults).clone();
        self.edited.clear();
    }

    pub fn render(&self) -> Result<Document> {
        let mut eval = Evaluator::new(&self.program, &self.state, &self.replies);
        eval.warnings.extend_from_slice(&self.default_warnings);
        eval.render()
    }

    /// Freeze the runtime together with a matching first render.
    pub fn prepare(self) -> Result<Prepared> {
        let document = self.render()?;
        Ok(Prepared {
            runtime: self,
            document,
        })
    }

    /// Evaluate a named data declaration against live inputs, without a GPUI window.
    pub fn value(&self, name: &str) -> Result<Value> {
        if let Some(key) = name.strip_prefix('$') {
            return Ok(self.state.get(key).cloned().unwrap_or_default());
        }
        Evaluator::new(&self.program, &self.state, &self.replies).declaration(name)
    }

    /// Reply only to a currently requested tool and argument set. Error messages
    /// are displayed verbatim, so the host should supply safe user-facing text.
    pub fn resolve(
        &mut self,
        query: &Query,
        reply: std::result::Result<Value, String>,
    ) -> Result<()> {
        let current = self.render()?.queries;
        if !current.iter().any(|(q, _)| q == query) {
            return Err(Error::StaleQuery);
        }
        if let Ok(data) = &reply {
            check_value(data)?;
        }
        let replies = Arc::make_mut(&mut self.replies);
        replies.retain(|(q, _)| q != query && current.iter().any(|(active, _)| q == active));
        replies.push((query.clone(), reply));
        Ok(())
    }

    /// Make one active query pending again, keeping unrelated replies intact.
    pub fn invalidate(&mut self, query: &Query) -> Result<()> {
        if !self.render()?.queries.iter().any(|(q, _)| q == query) {
            return Err(Error::StaleQuery);
        }
        Arc::make_mut(&mut self.replies).retain(|(q, _)| q != query);
        Ok(())
    }

    /// Execute the steps in order against a private draft. Invalid steps and
    /// failed form validation cannot leak effects or partially commit a click.
    pub fn activate(&mut self, node: &Node, form: Option<&Node>) -> Result<Vec<Effect>> {
        use Component::*;
        if self.program.partial {
            return Err(Error::Invalid("actions require a complete program"));
        }
        if node.kind == Link {
            return Ok(vec![open_url(node.string(1))?]);
        }
        if node.kind == Code {
            return Ok(vec![Effect::CopyToClipboard { text: node.text(0) }]);
        }
        if node.kind == Button && node.bool(6) {
            return Err(Error::Invalid("button is disabled"));
        }
        if !matches!(node.kind, Button | IconButton | Pressable) {
            return Err(Error::Invalid("component has no action"));
        }
        let Arg::Action(action) = node.arg(1) else {
            if node.kind == Button && matches!(node.arg(1), Arg::Data(Value::Null)) {
                return Ok(vec![Effect::ToAssistant {
                    message: node.text(0),
                    context: Value::Null,
                    form: form_state(form, &self.state)?,
                }]);
            }
            return Err(Error::Invalid("expected an action"));
        };
        let mut state = self.state.clone();
        let mut edited = self.edited.clone();
        let mut effects = vec![];
        for step in &action.0 {
            let mut eval = Evaluator::new(&self.program, &state, &self.replies);
            eval.locals = step.locals.clone();
            match (step.name.as_str(), step.args.as_slice()) {
                ("@Set", [target, value]) => {
                    let key = target_key(target)?;
                    let value = eval.action_data(value)?;
                    state.insert(key.to_owned(), value);
                    check_state(&state)?;
                    edited.insert(key.to_owned());
                }
                ("@Reset", targets) if !targets.is_empty() => {
                    for target in targets {
                        let key = target_key(target)?;
                        if let Some(v) = self.defaults.get(key) {
                            state.insert(key.to_owned(), v.clone());
                        } else {
                            state.remove(key);
                        }
                        edited.remove(key);
                    }
                }
                ("@ToAssistant", [message, rest @ ..]) if rest.len() <= 1 => {
                    let message = string_arg(eval.action_data(message)?)?;
                    let context = rest
                        .first()
                        .map(|e| eval.action_data(e))
                        .transpose()?
                        .unwrap_or_default();
                    effects.push(Effect::ToAssistant {
                        message,
                        context,
                        form: form_state(form, &state)?,
                    });
                }
                ("@OpenUrl", [url]) => {
                    effects.push(open_url(&string_arg(eval.action_data(url)?)?)?)
                }
                ("@CopyToClipboard", [text]) => effects.push(Effect::CopyToClipboard {
                    text: string_arg(eval.action_data(text)?)?,
                }),
                _ => return Err(Error::Invalid("invalid action arguments")),
            }
        }
        check_state(&state)?;
        self.state = state;
        self.edited = edited;
        Ok(effects)
    }
}

fn string_arg(value: Value) -> Result<String> {
    if let Value::String(s) = value {
        Ok(s)
    } else {
        Err(Error::Invalid("action requires text"))
    }
}

fn target_key(expr: &Expr) -> Result<&str> {
    if let Expression::State(key) = &**expr {
        Ok(key)
    } else {
        Err(Error::Invalid("expected a $variable target"))
    }
}

pub(crate) fn open_url(text: &str) -> Result<Effect> {
    let url = url::Url::parse(text).map_err(|_| Error::UnsafeUrl)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || text.chars().any(char::is_control)
    {
        return Err(Error::UnsafeUrl);
    }
    Ok(Effect::OpenUrl { url: url.into() })
}

fn form_state(form: Option<&Node>, state: &State) -> Result<State> {
    let mut values = State::new();
    let mut errors = BTreeMap::new();
    if let Some(form) = form {
        if form.kind != Component::Form {
            return Err(Error::Invalid("expected a Form"));
        }
        form.visit(&mut |field| {
            let Some(key) = field.binding.as_ref() else {
                return;
            };
            let value = state.get(key).unwrap_or(&Value::Null);
            if let Some(message) = validate(field, value) {
                errors.insert(key.clone(), message.to_owned());
            }
            values.insert(key.clone(), value.clone());
        });
    }
    if !errors.is_empty() {
        return Err(Error::Validation(errors));
    }
    Ok(values)
}

fn validate(field: &Node, value: &Value) -> Option<&'static str> {
    use Component::*;
    let index = match field.kind {
        Input | TextArea | Select | DatePicker | RadioGroup => 4,
        Checkbox => 3,
        _ => return None,
    };
    let rules = field.value(index);
    let text = display(value);
    if text.trim().is_empty() || value == false {
        return (rules["required"] == true).then_some("This field is required");
    }
    let n = numeric(value);
    if (rules["numeric"] == true || (field.kind == Input && field.string(2) == "number"))
        && n.is_none()
    {
        return Some("Enter a number");
    }
    if let Some(n) = n {
        if rules["min"].as_f64().is_some_and(|min| n < min) {
            return Some("Below minimum");
        }
        if rules["max"].as_f64().is_some_and(|max| n > max) {
            return Some("Above maximum");
        }
    }
    let len = text.chars().count() as u64;
    if rules["minLength"].as_u64().is_some_and(|min| len < min) {
        return Some("Too short");
    }
    if rules["maxLength"].as_u64().is_some_and(|max| len > max) {
        return Some("Too long");
    }
    if rules["email"] == true
        && (text.chars().any(char::is_whitespace)
            || !text.split_once('@').is_some_and(|(user, host)| {
                !user.is_empty()
                    && !host.contains('@')
                    && host.contains('.')
                    && !host.starts_with('.')
                    && !host.ends_with('.')
            }))
    {
        return Some("Enter a valid email address");
    }
    if rules["url"] == true && open_url(&text).is_err() {
        return Some("Enter a valid HTTP(S) link");
    }
    if field.kind == DatePicker
        && (chrono::NaiveDate::parse_from_str(&text, "%Y-%m-%d").is_err()
            || field
                .value(2)
                .as_str()
                .is_some_and(|min| text.as_str() < min)
            || field
                .value(3)
                .as_str()
                .is_some_and(|max| text.as_str() > max))
    {
        return Some("Choose a date in range");
    }
    if let Some(pattern) = rules["pattern"].as_str() {
        let Ok(rx) = regex::RegexBuilder::new(pattern)
            .size_limit(256 * 1024)
            .build()
        else {
            return Some("Invalid validation pattern");
        };
        if !rx.is_match(&text) {
            return Some("Invalid format");
        }
    }
    None
}
