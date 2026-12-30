//! OpenUI built-ins and the Intelligent UI function library.
//! Behavioral reference: <https://github.com/thesysdev/openui/tree/main/packages/libraries/intelligent-ui/src/lib/functions>
mod data;
mod dates;
mod lists;
mod numbers;
mod text;
#[cfg(feature = "native")]
pub(crate) use text::formatted;

use serde_json::Value;
use std::cmp::Ordering;

pub(crate) const MAX_ITEMS: usize = 10_000;
pub(crate) const MAX_STRING: usize = 512 * 1024;

pub(crate) fn number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 {
        Value::from(n as i64)
    } else {
        Value::from(n)
    }
}

pub(crate) fn display(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_f64() => n.as_f64().unwrap().to_string(),
        _ => v.to_string(),
    }
}

pub(crate) fn numeric(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| {
        v.as_str()?
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
    })
}

pub(crate) fn coerce(v: &Value) -> f64 {
    numeric(v).unwrap_or_else(|| if v == true { 1.0 } else { 0.0 })
}

pub(crate) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::String(_)) | (Value::String(_), Value::Number(_)) => {
            display(a) == display(b)
        }
        (Value::Number(_), Value::Number(_)) => a.as_f64() == b.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, a)| y.get(k).is_some_and(|b| same(a, b)))
        }
        _ => a == b,
    }
}

fn read<'a>(v: &'a Value, field: &str) -> &'a Value {
    if field.is_empty() {
        v
    } else {
        let mut row = v;
        for key in field.split('.') {
            row = match row {
                Value::Object(_) => &row[key],
                Value::Array(items) => {
                    let Some(item) = key.parse::<usize>().ok().and_then(|i| items.get(i)) else {
                        return &Value::Null;
                    };
                    item
                }
                _ => return &Value::Null,
            };
        }
        row
    }
}

fn compare(a: &Value, b: &Value) -> Ordering {
    if let (Some(a), Some(b)) = (numeric(a), numeric(b)) {
        a.total_cmp(&b)
    } else if let (Some(a), Some(b)) = (dates::date(a), dates::date(b)) {
        a.cmp(&b)
    } else {
        display(a).cmp(&display(b))
    }
}

#[derive(Clone, Copy)]
struct Args<'a>(&'a [Value]);
impl<'a> Args<'a> {
    fn get(self, i: usize) -> &'a Value {
        self.0.get(i).unwrap_or(&Value::Null)
    }
    fn num(self, i: usize) -> Option<f64> {
        self.get(i).as_f64()
    }
    fn str(self, i: usize) -> Option<&'a str> {
        self.get(i).as_str()
    }
    fn array(self, i: usize) -> Option<&'a [Value]> {
        self.get(i).as_array().map(Vec::as_slice)
    }
    fn numbers(self, i: usize) -> Option<Vec<f64>> {
        self.array(i)?.iter().map(Value::as_f64).collect()
    }
}

pub(crate) fn call(name: &str, args: &[Value]) -> crate::Result<Option<Value>> {
    let a = Args(args);
    let result = match name {
        "Count" | "First" | "Last" | "Sort" | "Filter" | "Append" | "Prepend" | "Concat"
        | "Remove" | "RemoveAt" | "Update" | "Toggle" | "Includes" | "Find" | "IndexOf"
        | "Take" | "Slice" | "Unique" | "Reverse" | "Range" | "Pick" | "Shuffle" | "Flatten"
        | "Chunk" => lists::call(name, a),
        "Sum" | "Avg" | "Min" | "Max" | "Round" | "Abs" | "Floor" | "Ceil" | "Pow" | "Sqrt"
        | "Random" | "Clamp" | "Percent" | "Lerp" | "Allocate" | "Payment" | "Convert"
        | "MixColor" | "Change" => numbers::call(name, a),
        "Format" | "Join" | "Plural" | "Pad" | "Upper" | "Lower" | "Trim" | "Capitalize"
        | "Split" | "Replace" | "Duration" | "Default" => text::call(name, a),
        "Now" | "Today" | "FormatDate" | "AddDays" | "AddMonths" | "DaysBetween"
        | "MonthsBetween" | "StartOf" => dates::call(name, a),
        "GroupBy" | "Pivot" | "Top" | "Between" | "Bucket" | "Cumulative" | "MovingAvg"
        | "Histogram" | "Stats" => data::call(name, a),
        _ => return Err(crate::Error::Unknown(format!("@{name}"))),
    };
    Ok(result)
}
