//! Evaluated documents contain typed nodes and data. JSON from tools cannot
//! impersonate a component or an action.
use crate::{Error, Result, State, Value, functions::display, lang::Expr};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

macro_rules! component_types {
    ($($kind:ident),+ $(,)?) => {
        #[derive(Debug,Copy,Clone,PartialEq,Eq,Hash)]
        pub enum Component { $($kind),+ }

        impl Component {
            pub const ALL: &'static [Self] = &[$(Self::$kind),+];

            pub fn name(self) -> &'static str {
                match self { $(Self::$kind => stringify!($kind)),+ }
            }

            pub(crate) fn from_name(name:&str) -> Result<Self> {
                match name {
                    $(stringify!($kind) => Ok(Self::$kind),)+
                    _ => Err(Error::Unknown(name.to_owned())),
                }
            }
        }
    };
}

component_types! {
    Col, Row, Box, Grid, Card, Carousel, Popover, Divider, Spacer, Title, Text, Caption,
    Label, Badge, Link, List, ListItem, Markdown, Quote, Code, Math, Button, IconButton,
    Pressable, Input, TextArea, Select, SegmentedControl, Slider, Checkbox, RadioGroup,
    DatePicker, Timer, Form, Image, Icon, Table, Chart, YouTube, Flashcard, Celebration,
    Svg, Circle, Ellipse, Rect, Line, Path, Polyline, Polygon, SvgText, G, HtmlView,
    SearchImage, Map, MapMarker, Metric, Progress, Tabs, Switch, CheckboxGroup, Steps,
    Timeline, Callout, KeyValue, Disabled, Gallery, ImageCompare, FileLink,
}

impl Component {
    pub(crate) fn binding_index(self) -> Option<usize> {
        use Component::*;
        match self {
            Input | TextArea | Select | SegmentedControl | Slider | Checkbox | RadioGroup
            | DatePicker | Timer | Tabs | Switch | CheckboxGroup => Some(0),
            Map => Some(2),
            Table => Some(3),
            Chart => Some(8),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Step {
    pub name: String,
    pub args: Vec<Expr>,
    pub locals: State,
}

/// Executable only by a user gesture passed to Runtime::activate.
#[derive(Debug, Clone)]
pub struct Action(pub(crate) Vec<Step>);

impl Action {
    /// Tool submissions are separate from conversational actions.
    pub fn is_submission(&self) -> bool {
        self.0.iter().any(|step| step.name == "@Submit")
    }

    /// State keys explicitly assigned or reset by this action, even when
    /// their stored values happen to be unchanged.
    pub fn targets(&self) -> impl Iterator<Item = &str> {
        self.0.iter().flat_map(|step| {
            let count = match step.name.as_str() {
                "@Set" => 1,
                "@Reset" => step.args.len(),
                _ => 0,
            };
            step.args.iter().take(count).filter_map(|arg| match &**arg {
                crate::lang::Expression::State(key) => Some(key.as_str()),
                _ => None,
            })
        })
    }
}

/// A positional argument. Pure arrays are JSON, mixed arrays retain their nodes.
#[derive(Debug, Clone)]
pub enum Arg {
    Data(Value),
    List(Vec<Arg>),
    Node(Arc<Node>),
    Action(Action),
}

impl Arg {
    pub fn data(&self) -> &Value {
        match self {
            Self::Data(v) => v,
            _ => &Value::Null,
        }
    }

    pub fn node(&self) -> Option<&Node> {
        if let Self::Node(n) = self {
            Some(n)
        } else {
            None
        }
    }

    pub fn list(&self) -> &[Arg] {
        if let Self::List(a) = self { a } else { &[] }
    }

    pub(crate) fn into_data(self) -> Result<Value> {
        match self {
            Self::Data(v) => Ok(v),
            _ => Err(Error::Invalid("expected data, got a component or action")),
        }
    }

    pub(crate) fn array(items: Vec<Self>) -> Self {
        if items.iter().all(|v| matches!(v, Self::Data(_))) {
            Self::Data(Value::Array(
                items
                    .into_iter()
                    .map(|v| match v {
                        Self::Data(d) => d,
                        _ => unreachable!(),
                    })
                    .collect(),
            ))
        } else {
            Self::List(items)
        }
    }

    pub(crate) fn visit(&self, visitor: &mut impl FnMut(&Node)) {
        match self {
            Self::Node(n) => n.visit(visitor),
            Self::List(items) => {
                for item in items {
                    item.visit(visitor);
                }
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone)]
pub struct Node {
    pub kind: Component,
    pub args: Vec<Arg>,
    /// Mutable state key without the leading dollar sign.
    pub binding: Option<String>,
}

impl Node {
    pub fn arg(&self, index: usize) -> &Arg {
        self.args.get(index).unwrap_or(&Arg::Data(Value::Null))
    }
    pub fn value(&self, index: usize) -> &Value {
        self.arg(index).data()
    }
    pub fn text(&self, index: usize) -> String {
        display(self.value(index))
    }
    pub fn string(&self, index: usize) -> &str {
        self.value(index).as_str().unwrap_or("")
    }
    pub fn bool(&self, index: usize) -> bool {
        self.value(index).as_bool().unwrap_or(false)
    }
    pub fn number(&self, index: usize, default: f64) -> f64 {
        self.value(index).as_f64().unwrap_or(default)
    }
    /// Flatten nested child lists such as `[fixed, @Each(...)]` in source order.
    /// Do not descend into a node's own children; groups retain their scope.
    pub fn nodes(&self, index: usize) -> impl Iterator<Item = &Node> {
        let mut stack = vec![self.arg(index)];
        std::iter::from_fn(move || {
            while let Some(arg) = stack.pop() {
                match arg {
                    Arg::Node(node) => return Some(node.as_ref()),
                    Arg::List(items) => stack.extend(items.iter().rev()),
                    _ => {}
                }
            }
            None
        })
    }
    pub fn visit(&self, visitor: &mut impl FnMut(&Node)) {
        visitor(self);
        for arg in &self.args {
            arg.visit(visitor);
        }
    }
}

/// Persist state in the host, scoped to the message. These are explicit requests,
/// never network operations or clipboard writes performed while evaluating.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Effect {
    ToAssistant {
        message: String,
        context: Value,
        form: State,
    },
    OpenUrl {
        url: String,
    },
    CopyToClipboard {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Query {
    pub tool: String,
    pub args: Value,
    pub refresh_seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum QueryStatus {
    Pending,
    Ready,
    /// A sanitized, user-facing description from the host.
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct Document {
    pub root: Arc<Node>,
    pub queries: Vec<(Query, QueryStatus)>,
    /// Function names whose arguments were rejected and yielded null.
    pub warnings: Vec<String>,
    pub partial: bool,
}
