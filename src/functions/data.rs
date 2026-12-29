use super::*;
use chrono::{Days, Months};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};

fn aggregate(rows: &[&Value], field: &str, mode: &str) -> Option<Value> {
    if mode == "count" {
        return Some(Value::from(rows.len()));
    }
    let values = rows
        .iter()
        .filter_map(|r| numeric(read(r, field)))
        .collect::<Vec<_>>();
    let result = match mode {
        "sum" => values.iter().sum(),
        "avg" => values.iter().sum::<f64>() / values.len().max(1) as f64,
        "min" => values.into_iter().reduce(f64::min).unwrap_or(0.),
        "max" => values.into_iter().reduce(f64::max).unwrap_or(0.),
        _ => return None,
    };
    Some(number(result))
}

fn groups<'a>(rows: impl Iterator<Item = &'a Value>, key: &str) -> Vec<(Value, Vec<&'a Value>)> {
    let mut by_key = HashMap::new();
    let mut groups = Vec::new();
    for row in rows {
        let k = read(row, key);
        let key = match k {
            Value::Null => Value::from("Unknown"),
            Value::String(s) if s.is_empty() => Value::from("Unknown"),
            Value::Number(_) => k.clone(),
            _ => Value::String(display(k)),
        };
        let index = *by_key.entry(key.to_string()).or_insert_with(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        groups[index].1.push(row);
    }
    groups
}

fn grouped(a: Args, name: &str, rows: &[Value]) -> Option<Vec<Value>> {
    let key = a.str(1)?;
    let f = if name == "GroupBy" { 2 } else { 3 };
    let field = a.str(f).unwrap_or("");
    let mode = a
        .str(f + 1)
        .unwrap_or(if field.is_empty() { "count" } else { "sum" });
    if name == "Bucket" {
        return bucket(rows, key, a.str(2)?, field, mode);
    }
    let grouped = groups(rows.iter(), key);
    let mut out = Vec::new();
    let mut base = serde_json::Map::new();
    if name == "Pivot" {
        let cols = groups(rows.iter(), a.str(2)?);
        let mut bytes = 0;
        for (col, _) in cols {
            let k = display(&col);
            bytes += k.len() + 32;
            if bytes * grouped.len() > 4 * MAX_STRING {
                return None;
            }
            base.insert(k, Value::from(0));
        }
    }
    for (k, members) in grouped {
        let mut row = json!({"key":k});
        if name == "GroupBy" {
            row["value"] = aggregate(&members, field, mode)?;
        } else {
            row.as_object_mut()?.extend(base.clone());
            for (col, cell) in groups(members.into_iter(), a.str(2)?) {
                row[display(&col)] = aggregate(&cell, field, mode)?;
            }
        }
        out.push(row);
    }
    Some(out)
}

fn bucket(rows: &[Value], key: &str, unit: &str, field: &str, mode: &str) -> Option<Vec<Value>> {
    let mut by_date = BTreeMap::new();
    for row in rows {
        if let Some(day) = dates::date(read(row, key)) {
            by_date
                .entry(dates::start(day, unit)?)
                .or_insert_with(Vec::new)
                .push(row);
        }
    }
    let Some(&mut_day) = by_date.keys().next() else {
        return Some(vec![]);
    };
    let mut day = mut_day;
    let end = *by_date.keys().next_back()?;
    let mut out = Vec::new();
    for _ in 0..MAX_ITEMS {
        if let Some(members) = by_date.get(&day) {
            let date = if unit == "month" {
                day.format("%Y-%m").to_string()
            } else {
                day.to_string()
            };
            out.push(json!({"key":date,"value":aggregate(members,field,mode)?}));
        } else if matches!(mode, "sum" | "count") {
            let date = if unit == "month" {
                day.format("%Y-%m").to_string()
            } else {
                day.to_string()
            };
            out.push(json!({"key":date,"value":0}));
        }
        if day == end {
            return Some(out);
        }
        day = match unit {
            "month" => day.checked_add_months(Months::new(1))?,
            "week" => day.checked_add_days(Days::new(7))?,
            "day" => day.succ_opt()?,
            _ => return None,
        };
    }
    None
}

fn histogram(a: Args) -> Option<Vec<Value>> {
    let values = a.numbers(0)?;
    let n = a.num(1)? as usize;
    if !(1..=500).contains(&n) {
        return None;
    }
    let lo = a
        .num(2)
        .or_else(|| values.iter().copied().reduce(f64::min))
        .unwrap_or(0.);
    let mut hi = a
        .num(3)
        .or_else(|| values.iter().copied().reduce(f64::max))
        .unwrap_or(1.);
    if hi <= lo {
        hi = lo + 1.;
    }
    let width = (hi - lo) / n as f64;
    if width <= 0. || !width.is_finite() {
        return None;
    }
    let d = (1. - width.log10().floor()).clamp(0., 15.) as usize;
    let mut counts = vec![0; n];
    for x in values {
        if x >= lo && x <= hi {
            counts[(((x - lo) / width) as usize).min(n - 1)] += 1;
        }
    }
    Some(
        counts
            .into_iter()
            .enumerate()
            .map(|(i, count)| {
                let key = format!("{:.d$}", lo + i as f64 * width);
                let key = if key.contains('.') {
                    key.trim_end_matches('0').trim_end_matches('.')
                } else {
                    &key
                };
                json!({"key":key,"value":count})
            })
            .collect(),
    )
}

fn stats(mut items: Vec<f64>) -> Value {
    items.sort_by(f64::total_cmp);
    let n = items.len();
    let mean = items.iter().sum::<f64>() / n.max(1) as f64;
    let median = if n == 0 {
        0.
    } else {
        (items[(n - 1) / 2] + items[n / 2]) / 2.
    };
    let variance = items.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n.max(1) as f64;
    json!({"count":n,"min":number(*items.first().unwrap_or(&0.)),
        "max":number(*items.last().unwrap_or(&0.)),"mean":number(mean),
        "median":number(median),"stdev":number(variance.sqrt())})
}

pub(super) fn call(name: &str, a: Args) -> Option<Value> {
    let rows = a.array(0)?;
    let out = match name {
        "Stats" => return Some(stats(a.numbers(0)?)),
        "Histogram" => histogram(a)?,
        "GroupBy" | "Pivot" | "Bucket" => grouped(a, name, rows)?,
        "Top" => {
            let field = a.str(1)?;
            let asc = a.str(3) == Some("asc");
            let mut rows = rows.to_vec();
            rows.sort_by(
                |x, y| match (numeric(read(x, field)), numeric(read(y, field))) {
                    (Some(x), Some(y)) => {
                        if asc {
                            x.total_cmp(&y)
                        } else {
                            y.total_cmp(&x)
                        }
                    }
                    (None, None) => Ordering::Equal,
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                },
            );
            rows.truncate(a.num(2)? as usize);
            rows
        }
        "Between" => {
            let (field, lo, hi) = (a.str(1)?, a.get(2), a.get(3));
            rows.iter()
                .filter(|row| {
                    let val = read(row, field);
                    !val.is_null()
                        && (lo.is_null() || !compare(val, lo).is_lt())
                        && (hi.is_null() || !compare(val, hi).is_gt())
                })
                .cloned()
                .collect()
        }
        "Cumulative" | "MovingAvg" => {
            let field = a.str(1)?;
            let window = if name == "MovingAvg" {
                a.num(2)? as usize
            } else {
                usize::MAX
            };
            if window == 0 || field.len().saturating_mul(rows.len()) > 4 * MAX_STRING {
                return None;
            }
            let read_num = |row: &Value| numeric(read(row, field)).unwrap_or(0.);
            let mut sum = 0.;
            let mut out = Vec::new();
            for (i, row) in rows.iter().enumerate() {
                sum += read_num(row);
                if i >= window {
                    sum -= read_num(&rows[i - window]);
                }
                let v = number(if name == "MovingAvg" {
                    sum / window.min(i + 1) as f64
                } else {
                    sum
                });
                if field.is_empty() {
                    out.push(v);
                } else {
                    let mut row = row.as_object()?.clone();
                    row.insert(field.to_owned(), v);
                    out.push(Value::Object(row));
                }
            }
            out
        }
        _ => return None,
    };
    Some(Value::Array(out))
}
