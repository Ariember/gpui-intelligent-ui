use crate::{
    Action, Arg, Component, Document, Error, Node, Program, Query, QueryStatus, Result, State,
    Value,
    functions::{self, MAX_ITEMS, MAX_STRING, coerce, display, number, same},
    lang::{Expr, Expression as E, Op},
    model::Step,
};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

pub(crate) type Replies = Vec<(Query, std::result::Result<Value, String>)>;
const MAX_STEPS: usize = 400_000;
const MAX_EXPANSION: usize = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 4096;

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn binary(op: Op, a: Value, b: Value) -> Value {
    use Op::*;
    match op {
        Add if a.is_string() || b.is_string() => Value::String(display(&a) + &display(&b)),
        Add => number(coerce(&a) + coerce(&b)),
        Sub => number(coerce(&a) - coerce(&b)),
        Mul => number(coerce(&a) * coerce(&b)),
        Div | Rem if coerce(&b) == 0. => number(0.),
        Div => number(coerce(&a) / coerce(&b)),
        Rem => number(coerce(&a) % coerce(&b)),
        Eq => Value::Bool(same(&a, &b)),
        Ne => Value::Bool(!same(&a, &b)),
        Gt => Value::Bool(coerce(&a) > coerce(&b)),
        Ge => Value::Bool(coerce(&a) >= coerce(&b)),
        Lt => Value::Bool(coerce(&a) < coerce(&b)),
        Le => Value::Bool(coerce(&a) <= coerce(&b)),
        And | Or | Not => unreachable!(),
    }
}

fn access(object: Arg, key: Value, dot: bool) -> Arg {
    let key_string = display(&key);
    let index = key_string.parse::<usize>().ok();
    let value = match object {
        Arg::List(items) => {
            if dot && key_string == "length" {
                Value::from(items.len())
            } else if let Some(i) = index
                && let Some(v) = items.get(i)
            {
                return v.clone();
            } else {
                Value::Null
            }
        }
        Arg::Data(Value::Array(items)) => {
            if dot && key_string == "length" {
                Value::from(items.len())
            } else if dot {
                Value::Array(items.into_iter().map(|v| v[&key_string].clone()).collect())
            } else {
                index
                    .and_then(|i| items.get(i).cloned())
                    .unwrap_or_default()
            }
        }
        Arg::Data(Value::Object(mut map)) => map.remove(&key_string).unwrap_or_default(),
        Arg::Data(Value::String(s)) if key_string == "length" => Value::from(s.chars().count()),
        Arg::Data(Value::String(s)) => index
            .and_then(|i| s.chars().nth(i))
            .map(|c| Value::String(c.to_string()))
            .unwrap_or_default(),
        _ => Value::Null,
    };
    Arg::Data(value)
}

// Bound both work and materialized data. A short source can otherwise double an
// array or subtree at each reference while staying under the token limit.
fn data_cost(value: &Value, depth: usize) -> Result<usize> {
    if depth > MAX_DEPTH {
        return Err(Error::Limit("value depth"));
    }
    let mut cost = 32;
    match value {
        Value::Array(items) => {
            if items.len() > MAX_ITEMS {
                return Err(Error::Limit("array items"));
            }
            for v in items {
                cost += data_cost(v, depth + 1)?;
            }
        }
        Value::Object(entries) => {
            if entries.len() > MAX_ITEMS {
                return Err(Error::Limit("object entries"));
            }
            for (k, v) in entries {
                cost += k.len() + data_cost(v, depth + 1)?;
            }
        }
        Value::String(text) => {
            if text.len() > MAX_STRING {
                return Err(Error::Limit("string bytes"));
            }
            cost += text.len();
        }
        _ => {}
    }
    Ok(cost)
}

pub(crate) fn check_value(v: &Value) -> Result<()> {
    if data_cost(v, 0)? > MAX_EXPANSION / 8 {
        return Err(Error::Limit("data bytes"));
    }
    Ok(())
}

pub(crate) fn check_state(state: &State) -> Result<()> {
    if state.len() > MAX_ITEMS {
        return Err(Error::Limit("state entries"));
    }
    let mut budget = MAX_EXPANSION / 8;
    for (key, value) in state {
        budget = budget
            .checked_sub(key.len() + data_cost(value, 1)?)
            .ok_or(Error::Limit("state bytes"))?;
    }
    Ok(())
}

pub(crate) fn check_arguments(args: &[Value]) -> Result<()> {
    if args.len() > MAX_ITEMS {
        return Err(Error::Limit("arguments"));
    }
    let mut budget = MAX_EXPANSION / 8;
    for value in args {
        budget = budget
            .checked_sub(data_cost(value, 0)?)
            .ok_or(Error::Limit("argument bytes"))?;
    }
    Ok(())
}

fn arg_cost(item: &Arg, depth: usize, nodes: &mut usize) -> Result<usize> {
    if depth > MAX_DEPTH {
        return Err(Error::Limit("tree depth"));
    }
    let items = match item {
        Arg::Node(n) => {
            *nodes += 1;
            if *nodes > MAX_NODES {
                return Err(Error::Limit("rendered nodes"));
            }
            &n.args
        }
        Arg::List(items) => items,
        Arg::Action(plan) => {
            let mut bytes = 0;
            for step in &plan.0 {
                for v in step.locals.values() {
                    bytes += data_cost(v, 0)?;
                }
            }
            return Ok(bytes + 32);
        }
        Arg::Data(v) => return data_cost(v, 0),
    };
    let mut cost = 32;
    for arg in items {
        cost += arg_cost(arg, depth + 1, nodes)?;
    }
    Ok(cost)
}

pub(crate) struct Evaluator<'a> {
    program: &'a Program,
    state: &'a State,
    replies: &'a Replies,
    pub locals: State,
    active: HashSet<String>,
    cache: BTreeMap<String, Arg>,
    pub warnings: Vec<String>,
    queries: Vec<(Query, QueryStatus)>,
    depth: usize,
    steps: usize,
    remaining: usize,
}

impl<'a> Evaluator<'a> {
    pub fn new(program: &'a Program, state: &'a State, replies: &'a Replies) -> Self {
        Self {
            program,
            state,
            replies,
            locals: State::new(),
            active: HashSet::new(),
            cache: BTreeMap::new(),
            warnings: vec![],
            queries: vec![],
            depth: 0,
            steps: MAX_STEPS,
            remaining: MAX_EXPANSION,
        }
    }

    pub fn defaults(mut self) -> Result<(State, Vec<String>)> {
        let mut defaults = State::new();
        for name in self.program.defaults.keys() {
            let value = self.reference(name, true)?.into_data()?;
            defaults.insert(name.clone(), value);
        }
        Ok((defaults, self.warnings))
    }

    pub fn render(mut self) -> Result<Document> {
        let root = match self.reference("root", false)? {
            Arg::Node(n) => n,
            Arg::Data(Value::Null) if self.program.partial => Arc::new(Node {
                kind: Component::Col,
                args: vec![],
                binding: None,
            }),
            _ => return Err(Error::Invalid("root must resolve to a component")),
        };
        Ok(Document {
            root,
            queries: self.queries,
            warnings: self.warnings,
            partial: self.program.partial,
        })
    }

    pub fn declaration(&mut self, name: &str) -> Result<Value> {
        self.reference(name, false)?.into_data()
    }

    fn reference(&mut self, name: &str, state: bool) -> Result<Arg> {
        let key = if state {
            format!("${name}")
        } else {
            name.to_owned()
        };
        if let Some(arg) = self.cache.get(&key) {
            return Ok(arg.clone());
        }
        let expression = if state {
            self.program.defaults.get(name)
        } else {
            self.program.definitions.get(name)
        };
        let Some(expr) = expression else {
            if self.program.partial || state {
                return Ok(Arg::Data(Value::Null));
            }
            return Err(Error::Unresolved(name.to_owned()));
        };
        if !self.active.insert(key.clone()) {
            return Err(Error::Cycle(key));
        }
        // Loop locals belong to the inline template, not to named declarations.
        let locals = std::mem::take(&mut self.locals);
        let arg = self.eval(expr)?;
        self.locals = locals;
        self.active.remove(&key);
        self.cache.insert(key, arg.clone());
        Ok(arg)
    }

    pub fn data(&mut self, expr: &Expr) -> Result<Value> {
        self.eval(expr)?.into_data()
    }

    /// Invalid function input may yield a diagnostic null in a display, but
    /// must never silently change state or reach an external action.
    pub fn action_data(&mut self, expr: &Expr) -> Result<Value> {
        let value = self.data(expr)?;
        if self.warnings.is_empty() {
            Ok(value)
        } else {
            Err(Error::Invalid("invalid function arguments in action"))
        }
    }

    fn eval(&mut self, expr: &Expr) -> Result<Arg> {
        self.steps = self
            .steps
            .checked_sub(1)
            .ok_or(Error::Limit("evaluation steps"))?;
        if self.depth >= MAX_DEPTH {
            return Err(Error::Limit("evaluation depth"));
        }
        self.depth += 1;
        let value = self.inner(expr)?;
        self.depth -= 1;
        let charge = arg_cost(&value, 0, &mut 0)?;
        self.remaining = self
            .remaining
            .checked_sub(charge)
            .ok_or(Error::Limit("expanded data"))?;
        Ok(value)
    }

    fn inner(&mut self, expr: &Expr) -> Result<Arg> {
        let data = match &**expr {
            E::Data(v) => v.clone(),
            E::State(name) => match self.state.get(name) {
                Some(v) => v.clone(),
                None => return self.reference(name, true),
            },
            E::Ref(name) => match self.locals.get(name) {
                Some(v) => v.clone(),
                None => return self.reference(name, false),
            },
            E::List(items) => return Ok(Arg::array(self.args(items)?)),
            E::Object(items) => {
                let mut map = State::new();
                for (k, v) in items {
                    map.insert(k.clone(), self.data(v)?);
                }
                Value::Object(map)
            }
            E::Call(name, args) => return self.call(name, args),
            E::Access(object, key, dot) => {
                return Ok(access(self.eval(object)?, self.data(key)?, *dot));
            }
            E::If(cond, yes, no) => {
                let cond = truthy(&self.data(cond)?);
                return self.eval(if cond { yes } else { no });
            }
            E::Unary(op, v) => {
                let v = self.data(v)?;
                match op {
                    Op::Not => Value::Bool(!truthy(&v)),
                    Op::Sub => number(-coerce(&v)),
                    _ => number(coerce(&v)),
                }
            }
            E::Binary(op, left, right) => {
                let left = self.data(left)?;
                match op {
                    Op::And if !truthy(&left) => left,
                    Op::Or if truthy(&left) => left,
                    Op::And | Op::Or => return self.eval(right),
                    _ => binary(*op, left, self.data(right)?),
                }
            }
        };
        Ok(Arg::Data(data))
    }

    fn args(&mut self, items: &[Expr]) -> Result<Vec<Arg>> {
        if items.len() > MAX_ITEMS {
            return Err(Error::Limit("arguments"));
        }
        items.iter().map(|e| self.eval(e)).collect()
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> Result<Arg> {
        match name {
            "@Each" => self.each(args),
            "@Set" | "@Reset" | "@ToAssistant" | "@OpenUrl" | "@CopyToClipboard" | "@Submit" => {
                Ok(Arg::Action(Action(vec![Step {
                    name: name.to_owned(),
                    args: args.to_vec(),
                    locals: self.locals.clone(),
                }])))
            }
            "Action" => {
                let [steps] = args else {
                    return Err(Error::Invalid("Action requires a list of steps"));
                };
                let mut plan = Vec::new();
                let list = self.eval(steps)?;
                if let Arg::List(steps) = list {
                    for step in steps {
                        match step {
                            Arg::Action(a) => plan.extend(a.0),
                            Arg::Data(Value::Null) => {}
                            _ => return Err(Error::Invalid("invalid action step")),
                        }
                    }
                } else if !self.program.partial {
                    return Err(Error::Invalid("empty or invalid action list"));
                }
                if plan.len() > 64 {
                    return Err(Error::Limit("action steps"));
                }
                if !self.program.partial
                    && plan.len() > 1
                    && plan.iter().any(|s| s.name == "@Submit")
                {
                    return Err(Error::Invalid("@Submit must be the only action"));
                }
                Ok(Arg::Action(Action(plan)))
            }
            "Query" => self.query(args),
            _ if name.starts_with('@') => {
                let data = args
                    .iter()
                    .map(|expr| self.data(expr))
                    .collect::<Result<Vec<_>>>()?;
                match functions::call(&name[1..], &data)? {
                    Some(v) => Ok(Arg::Data(v)),
                    None => Ok(self.invalid(name)),
                }
            }
            _ => {
                let kind = Component::from_name(name)?;
                let binding = kind
                    .binding_index()
                    .and_then(|i| args.get(i))
                    .and_then(|expr| match &**expr {
                        E::State(key) => Some(key.clone()),
                        _ => None,
                    });
                let args = self.args(args)?;
                let node = Node {
                    kind,
                    binding,
                    args,
                };
                if !self.program.partial {
                    crate::host::check_node(&node)?;
                }
                Ok(Arg::Node(Arc::new(node)))
            }
        }
    }

    fn invalid(&mut self, name: &str) -> Arg {
        if !self.warnings.iter().any(|w| w == name) {
            self.warnings.push(name.to_owned());
        }
        Arg::Data(Value::Null)
    }

    fn each(&mut self, args: &[Expr]) -> Result<Arg> {
        let [source, key, template] = args else {
            return Ok(self.invalid("@Each"));
        };
        let Value::Array(items) = self.data(source)? else {
            return Ok(self.invalid("@Each"));
        };
        let Value::String(key) = self.data(key)? else {
            return Ok(self.invalid("@Each"));
        };
        if key.len() > 128 {
            return Err(Error::Limit("loop variable name"));
        }
        let mut out = Vec::with_capacity(items.len());
        let old = self.locals.remove(&key);
        for item in items {
            self.locals.insert(key.clone(), item);
            out.push(self.eval(template)?);
        }
        self.locals.remove(&key);
        if let Some(old) = old {
            self.locals.insert(key, old);
        }
        Ok(Arg::array(out))
    }

    fn query(&mut self, args: &[Expr]) -> Result<Arg> {
        let [tool, params, rest @ ..] = args else {
            return Err(Error::Invalid("Query requires a name and parameters"));
        };
        let Value::String(tool) = self.data(tool)? else {
            return Err(Error::Invalid("Query tool must be text"));
        };
        let args = self.data(params)?;
        if !args.is_object() || tool.len() > 128 || tool.trim().is_empty() {
            return Err(Error::Invalid("invalid query name or parameters"));
        }
        if rest.len() > 2 {
            return Err(Error::Invalid("Query takes at most four arguments"));
        }
        let refresh_seconds = match rest.get(1).map(|e| self.data(e)).transpose()? {
            None | Some(Value::Null) => None,
            Some(v) if v.as_f64() == Some(0.) => None,
            Some(v) => {
                let secs = v
                    .as_f64()
                    .filter(|v| v.fract() == 0. && (1.0..=31_536_000.0).contains(v))
                    .ok_or(Error::Invalid("invalid query refresh interval"))?;
                Some(secs as u64)
            }
        };
        let request = Query {
            tool,
            args,
            refresh_seconds,
        };
        let reply = self
            .replies
            .iter()
            .find(|(q, _)| q == &request)
            .map(|(_, v)| v);
        let status = match reply {
            None => QueryStatus::Pending,
            Some(Ok(_)) => QueryStatus::Ready,
            Some(Err(message)) => QueryStatus::Failed(message.clone()),
        };
        if !self.queries.iter().any(|(q, _)| q == &request) {
            if self.queries.len() >= 32 {
                return Err(Error::Limit("queries"));
            }
            self.queries.push((request, status));
        }
        if let Some(Ok(value)) = reply {
            return Ok(Arg::Data(value.clone()));
        }
        if let Some(default) = rest.first() {
            self.eval(default)
        } else {
            Ok(Arg::Data(Value::Null))
        }
    }
}
