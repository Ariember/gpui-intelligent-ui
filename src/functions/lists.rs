use super::*;
use std::collections::HashSet;

fn index(i: f64, len: usize) -> usize {
    let i = i as isize;
    if i < 0 {
        len.saturating_add_signed(i)
    } else {
        (i as usize).min(len)
    }
}

fn range(a: Args, len: usize) -> Option<std::ops::Range<usize>> {
    let start = index(a.num(1)?, len);
    let end = index(a.num(2).unwrap_or(len as f64), len);
    Some(start.min(end)..end)
}

fn identity(value: &Value) -> Value {
    match value {
        Value::Array(a) => Value::Array(a.iter().map(identity).collect()),
        Value::Object(m) => {
            let mut sorted = m.iter().collect::<Vec<_>>();
            sorted.sort_by_key(|(k, _)| *k);
            Value::Object(
                sorted
                    .into_iter()
                    .map(|(k, v)| (k.clone(), identity(v)))
                    .collect(),
            )
        }
        Value::Number(_) => Value::String(display(value)),
        _ => value.clone(),
    }
}

pub(super) fn call(name: &str, a: Args) -> Option<Value> {
    let item = a.get(1);
    match name {
        "Range" => {
            let (start, end, step) = (a.num(0)?, a.num(1)?, a.num(2).unwrap_or(1.));
            if step == 0. {
                return None;
            }
            let count = ((end - start) / step).ceil().max(0.) as usize;
            if count > MAX_ITEMS {
                return None;
            }
            let fractional = start.fract() != 0. || step.fract() != 0.;
            return Some(Value::Array(
                (0..count)
                    .map(|i| {
                        let x = start + i as f64 * step;
                        number(if fractional {
                            format!("{x:.11e}").parse().unwrap_or(x)
                        } else {
                            x
                        })
                    })
                    .collect(),
            ));
        }
        "Includes" if a.str(0).is_some() => {
            return Some(Value::Bool(
                !item.is_null() && a.str(0)?.contains(&display(item)),
            ));
        }
        "Slice" if a.str(0).is_some() => {
            let s = a.str(0)?;
            let r = range(a, s.chars().count())?;
            return Some(Value::String(
                s.chars().skip(r.start).take(r.len()).collect(),
            ));
        }
        "Count" => return Some(Value::from(a.array(0).map_or(0, <[Value]>::len))),
        _ => {}
    }
    let list = a.array(0)?;
    let mut out = match name {
        "First" => return Some(list.first().cloned().unwrap_or_default()),
        "Last" => return Some(list.last().cloned().unwrap_or_default()),
        "Includes" => return Some(Value::Bool(list.iter().any(|v| same(v, item)))),
        "IndexOf" => {
            return Some(Value::from(
                list.iter()
                    .position(|v| same(v, item))
                    .map_or(-1, |i| i as i64),
            ));
        }
        "Find" => {
            let field = a.str(1)?;
            return Some(
                list.iter()
                    .find(|v| same(read(v, field), a.get(2)))
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        "Pick" => return Some(fastrand::choice(list).cloned().unwrap_or_default()),
        "Remove" => {
            let field = a.str(1)?;
            list.iter()
                .filter(|v| !same(read(v, field), a.get(2)))
                .cloned()
                .collect()
        }
        "Filter" => {
            let field = a.str(1)?;
            let op = a.str(2)?;
            if !matches!(op, "==" | "!=" | ">" | "<" | ">=" | "<=" | "contains") {
                return None;
            }
            let target = a.get(3);
            list.iter()
                .filter(|row| {
                    let v = read(row, field);
                    match op {
                        "==" => same(v, target),
                        "!=" => !same(v, target),
                        ">" => coerce(v) > coerce(target),
                        "<" => coerce(v) < coerce(target),
                        ">=" => coerce(v) >= coerce(target),
                        "<=" => coerce(v) <= coerce(target),
                        "contains" => display(v).contains(&display(target)),
                        _ => false,
                    }
                })
                .cloned()
                .collect()
        }
        "Take" => {
            let n = a.num(1)?.trunc();
            let i = index(n, list.len());
            if n < 0. {
                list[i..].to_vec()
            } else {
                list[..i].to_vec()
            }
        }
        "Slice" => list[range(a, list.len())?].to_vec(),
        "Unique" => {
            let mut seen = HashSet::new();
            list.iter()
                .filter(|v| seen.insert(identity(v).to_string()))
                .cloned()
                .collect()
        }
        "Chunk" => {
            let n = a.num(1)? as usize;
            if n == 0 {
                return None;
            }
            list.chunks(n)
                .map(|chunk| Value::Array(chunk.to_vec()))
                .collect()
        }
        "Flatten" => {
            let mut flat = Vec::new();
            for v in list {
                if let Value::Array(arr) = v {
                    flat.extend_from_slice(arr);
                } else {
                    flat.push(v.clone());
                }
                if flat.len() > MAX_ITEMS {
                    return None;
                }
            }
            flat
        }
        _ => list.to_vec(),
    };
    match name {
        "Append" => out.push(item.clone()),
        "Prepend" => out.insert(0, item.clone()),
        "Concat" => out.extend_from_slice(a.array(1)?),
        "RemoveAt" => {
            let n = a.num(1)? as isize;
            let i = if n < 0 { out.len() as isize + n } else { n };
            if (0..out.len() as isize).contains(&i) {
                out.remove(i as usize);
            }
        }
        "Update" => {
            let (field, key, replace) = (a.str(1)?, a.str(3)?, a.get(4));
            let mut bytes = 0;
            let size = replace.to_string().len() + key.len();
            for v in &mut out {
                if v.is_object() && same(read(v, field), a.get(2)) {
                    bytes += size;
                    if bytes > 4 * MAX_STRING {
                        return None;
                    }
                    v[key] = replace.clone();
                }
            }
        }
        "Toggle" => {
            out.retain(|v| !same(v, item));
            if out.len() == list.len() {
                out.push(item.clone());
            }
        }
        "Reverse" => out.reverse(),
        "Shuffle" => fastrand::shuffle(&mut out),
        "Sort" => {
            let field = a.str(1).unwrap_or("");
            let desc = match a.str(2) {
                None | Some("asc") => false,
                Some("desc") => true,
                _ => return None,
            };
            out.sort_by(|x, y| {
                let (x, y) = (read(x, field), read(y, field));
                // Pairwise numeric or text comparison can be non-transitive
                // for mixed columns ("10" < "1a" < "2" < "10").
                let order = match (numeric(x), numeric(y)) {
                    (Some(a), Some(b)) => a.total_cmp(&b),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => display(x).cmp(&display(y)),
                };
                if desc { order.reverse() } else { order }
            });
        }
        _ => {}
    }
    (out.len() <= MAX_ITEMS).then_some(Value::Array(out))
}
