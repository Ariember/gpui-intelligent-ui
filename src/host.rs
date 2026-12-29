//! Boundaries shared by windowed and headless hosts.
use crate::{
    Arg, Component as C, Error, Node, Result, Runtime, State, Value,
    eval::{Evaluator, check_value},
    functions::display,
    lang::{Expr, Expression as E},
    runtime::form_state,
};
use std::{
    collections::HashSet,
    sync::atomic::{AtomicU64, Ordering},
};

/// Opt-ins for extra host gestures. No capability runs an operation in the library.
/// Resources are opaque IDs resolved locally by the host, independent of URL images.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub tool_submit: bool,
    pub resources: bool,
    pub lightbox: bool,
    pub file_links: bool,
}

/// A process-local snapshot identity. Keep the value with an asynchronous request.
/// Even two independently mounted answers with identical state have different revisions.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct Revision(u64);

impl Revision {
    pub(crate) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum PatchError {
    #[error("the answer has changed or belongs to another message")]
    Stale,
    #[error("the field has an active input method composition")]
    Composing,
    #[error(transparent)]
    Invalid(#[from] Error),
}

/// A request for the host to review. Never interpreted as assistant text.
/// Intentionally does not derive Debug: fields and context may be private.
#[derive(Clone, PartialEq, serde::Serialize)]
pub struct ToolSubmission {
    pub action_id: String,
    pub fields: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<Value>,
}

impl Runtime {
    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// Construct a structured request only for an explicit gesture on a complete form.
    /// The host still needs to authorize the action and check its own schema.
    pub fn submission(
        &self,
        node: &Node,
        form: &Node,
        capabilities: Capabilities,
    ) -> Result<ToolSubmission> {
        if !capabilities.tool_submit
            || self.program.partial
            || node.kind != C::Button
            || node.bool(6)
        {
            return Err(Error::Invalid("tool submission is disabled"));
        }
        let Arg::Action(action) = node.arg(1) else {
            return Err(Error::Invalid("expected @Submit"));
        };
        let [step] = action.0.as_slice() else {
            return Err(Error::Invalid("@Submit must be the only action"));
        };
        if step.name != "@Submit" || !(1..=2).contains(&step.args.len()) {
            return Err(Error::Invalid("expected @Submit(action_id, context?)"));
        }
        let fields = form_state(Some(form), self.state())?;
        let mut eval = Evaluator::new(&self.program, self.state(), &self.replies);
        eval.locals = step.locals.clone();
        let Value::String(action_id) = eval.action_data(&step.args[0])? else {
            return Err(Error::Invalid("expected a text action ID"));
        };
        crate::answer::check_tool(&action_id)?;
        let context = step
            .args
            .get(1)
            .map(|arg| eval.action_data(arg))
            .transpose()?;
        if let Some(value) = &context {
            check_value(value)?;
        }
        Ok(ToolSubmission {
            action_id,
            fields,
            context,
        })
    }

    /// A bounded outline of literal labels. Never reads state, defaults, query replies,
    /// field values, action arguments, evaluated text or conditional branches.
    pub fn summary(&self) -> String {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut work: Vec<&Expr> = self.program.definitions.get("root").into_iter().collect();
        while let Some(expr) = work.pop() {
            if out.len() == 32 {
                break;
            }
            match &**expr {
                E::Ref(key) if seen.insert(key) => work.extend(self.program.definitions.get(key)),
                E::List(items) => work.extend(items.iter().rev()),
                E::Call(name, args) => {
                    let index = match name.as_str() {
                        "Col" | "Row" | "Card" | "Grid" | "Box" | "Carousel" | "Form" | "List"
                        | "Pressable" => {
                            work.extend(args.first());
                            continue;
                        }
                        "Disabled" => {
                            work.extend(args.get(1));
                            continue;
                        }
                        "Title" | "Text" | "Caption" | "Label" | "ListItem" | "Metric"
                        | "Progress" | "Callout" | "Button" | "FileLink" => 0,
                        "Input" | "TextArea" | "Checkbox" | "Switch" | "DatePicker" => 1,
                        "RadioGroup" | "CheckboxGroup" | "Select" => 2,
                        "Slider" => 4,
                        _ => continue,
                    };
                    if let Some(E::Data(Value::String(label))) = args.get(index).map(AsRef::as_ref)
                    {
                        let text: String = label
                            .trim()
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(160)
                            .collect();
                        if !text.is_empty() {
                            out.push(text);
                        }
                    }
                }
                _ => {}
            }
        }
        out.join("\n")
    }
}

/// Nested forms have their own scope. Disabled controls are omitted like inactive
/// conditional branches. Only actual child positions can contribute fields.
pub(crate) fn visit_fields(node: &Node, visitor: &mut impl FnMut(&Node)) {
    visitor(node);
    let index = match node.kind {
        C::Disabled if !node.bool(0) => 1,
        C::Col
        | C::Row
        | C::Box
        | C::Grid
        | C::Card
        | C::Form
        | C::List
        | C::Carousel
        | C::Pressable => 0,
        C::ListItem => 3,
        _ => return,
    };
    for child in node.nodes(index) {
        if child.kind != C::Form {
            visit_fields(child, visitor);
        }
    }
}

pub(crate) fn check_resource_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 128
        || id.starts_with('.')
        || id.contains("..")
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    {
        return Err(Error::Invalid("expected an opaque resource ID"));
    }
    Ok(())
}

pub(crate) fn check_node(node: &Node) -> Result<()> {
    match node.kind {
        C::Gallery | C::ImageCompare => {
            let items = node
                .value(0)
                .as_array()
                .ok_or(Error::Invalid("expected image items"))?;
            if node.kind == C::ImageCompare && items.len() != 2 {
                return Err(Error::Invalid("ImageCompare requires two items"));
            }
            if items.len() > 32 {
                return Err(Error::Limit("gallery images"));
            }
            for item in items {
                check_resource_id(item["id"].as_str().unwrap_or(""))?;
            }
        }
        C::FileLink => {
            check_resource_id(node.string(1))?;
            if !node.value(2).is_null()
                && !node
                    .value(2)
                    .as_u64()
                    .is_some_and(|v| (1..=u32::MAX as u64).contains(&v))
            {
                return Err(Error::Invalid("invalid file line"));
            }
        }
        C::Metric if node.value(3).as_array().is_some_and(|v| v.len() > 512) => {
            return Err(Error::Limit("metric trend points"));
        }
        C::Timeline | C::Steps | C::KeyValue
            if node.value(0).as_array().is_some_and(|v| v.len() > 256) =>
        {
            return Err(Error::Limit("detail items"));
        }
        C::Table => {
            let options = node.value(2);
            if !options["selectable"].is_null()
                && !matches!(
                    options["selectable"].as_str(),
                    Some("none" | "single" | "multi")
                )
            {
                return Err(Error::Invalid("invalid table selection mode"));
            }
            if node.binding.is_some() && options["selectable"] == "none"
                || node.binding.is_none()
                    && matches!(options["selectable"].as_str(), Some("single" | "multi"))
            {
                return Err(Error::Invalid(
                    "table selection requires a matching $binding",
                ));
            }
            if node.binding.is_some() || !options["rowIds"].is_null() || !options["idKey"].is_null()
            {
                selection_ids(node)?;
            }
        }
        C::Chart if node.binding.is_some() => {
            selection_ids(node)?;
        }
        C::Tabs | C::Switch | C::CheckboxGroup if node.binding.is_none() => {
            return Err(Error::Invalid("expected a $binding"));
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn selection_ids(field: &Node) -> Result<Vec<String>> {
    let chart = field.kind == C::Chart;
    let options = field.value(if chart { 7 } else { 2 });
    let key = options["idKey"].as_str().unwrap_or_else(|| {
        if chart && !field.string(2).is_empty() {
            field.string(2)
        } else {
            "id"
        }
    });
    let rows = field.value(1).as_array();
    let len = rows.map_or_else(|| field.arg(1).list().len(), Vec::len);
    if !chart
        && !options["rowIds"].is_null()
        && options["rowIds"]
            .as_array()
            .is_none_or(|ids| ids.len() != len)
    {
        return Err(Error::Invalid("rowIds must contain exactly one ID per row"));
    }
    let mut ids = Vec::with_capacity(len);
    let mut seen = HashSet::with_capacity(len);
    for i in 0..len {
        let value = if !chart && options["rowIds"].is_array() {
            &options["rowIds"][i]
        } else {
            &field.value(1)[i][key]
        };
        if !(value.is_string() || value.is_number()) {
            return Err(Error::Invalid("a stable row or point ID is required"));
        }
        let id = display(value);
        if id.trim().is_empty() || id.len() > 256 || !seen.insert(id.clone()) {
            return Err(Error::Invalid("invalid or duplicate row or point ID"));
        }
        ids.push(id);
    }
    Ok(ids)
}

fn valid_selection(value: &Value, multi: bool, ids: impl Iterator<Item = impl AsRef<str>>) -> bool {
    let ids = ids.collect::<Vec<_>>();
    let allowed = ids.iter().map(AsRef::as_ref).collect::<HashSet<_>>();
    if multi {
        let mut seen = HashSet::new();
        value.as_array().is_some_and(|items| {
            items.iter().all(|v| {
                v.as_str()
                    .is_some_and(|id| allowed.contains(id) && seen.insert(id))
            })
        })
    } else {
        value
            .as_str()
            .is_some_and(|id| id.is_empty() || allowed.contains(id))
    }
}

pub(crate) fn type_error(field: &Node, value: &Value) -> Option<&'static str> {
    if value.is_null() {
        return None;
    }
    let valid = match field.kind {
        C::Input if field.string(2) == "number" => value.is_number(),
        C::Input | C::TextArea | C::DatePicker | C::Map => value.is_string(),
        C::Checkbox | C::Switch => value.is_boolean(),
        C::Timer => value.as_u64().is_some(),
        C::Slider => {
            let (min, max, step) = (
                field.number(1, 0.),
                field.number(2, 100.),
                field.number(3, 1.),
            );
            value.as_f64().is_some_and(|v| {
                let ticks = (v - min) / step;
                min < max
                    && step > 0.
                    && v >= min
                    && v <= max
                    && (ticks - ticks.round()).abs() < 1e-6
            })
        }
        C::Select | C::RadioGroup | C::SegmentedControl | C::Tabs | C::CheckboxGroup => {
            let options = field
                .value(1)
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| item.as_str().or_else(|| item["value"].as_str()));
            valid_selection(value, field.kind == C::CheckboxGroup, options)
        }
        C::Table | C::Chart => {
            let multi = field.kind == C::Table && field.value(2)["selectable"] == "multi";
            selection_ids(field).is_ok_and(|ids| valid_selection(value, multi, ids.into_iter()))
        }
        _ => true,
    };
    (!valid).then_some("Invalid field value")
}
