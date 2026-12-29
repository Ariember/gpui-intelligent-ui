use super::*;

fn currency(code: &str) -> String {
    let code = code.trim().to_ascii_uppercase();
    match code.as_str() {
        "USD" | "$" | "DOLLAR" | "DOLLARS" => "$",
        "EUR" | "€" | "EURO" | "EUROS" => "€",
        "GBP" | "£" | "POUND" | "POUNDS" => "£",
        "JPY" | "¥" | "YEN" => "¥",
        "CNY" | "RMB" => "CN¥",
        "INR" | "₹" | "RUPEE" | "RUPEES" => "₹",
        "KRW" | "₩" | "WON" => "₩",
        "CAD" => "CA$",
        "AUD" => "A$",
        _ if code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic()) => {
            return format!("{code}\u{a0}");
        }
        _ => "$",
    }
    .to_owned()
}

pub(crate) fn formatted(
    n: f64,
    kind: &str,
    digits: Option<f64>,
    code: Option<&str>,
) -> Option<String> {
    let mut magnitude = n.abs();
    let mut unit = "";
    let money = kind == "currency" || (kind == "compact" && code.is_some());
    let prefix = if money {
        currency(code.unwrap_or("USD"))
    } else {
        String::new()
    };
    let precision = match kind {
        "compact" => {
            for (scale, suffix) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")] {
                if magnitude >= scale {
                    magnitude /= scale;
                    unit = suffix;
                    break;
                }
            }
            1
        }
        "percent" => {
            unit = "%";
            1
        }
        "currency" if matches!(prefix.as_str(), "¥" | "₩") => 0,
        "number" | "currency" => 2,
        _ => return None,
    };
    let d = digits
        .map(|d| d.clamp(0., 10.) as usize)
        .unwrap_or(precision);
    let scale = 10_f64.powi(d as i32);
    if (magnitude * scale).is_finite() {
        magnitude = (magnitude * scale).round() / scale;
    }
    let s = format!("{magnitude:.d$}");
    let (whole, fraction) = s.split_once('.').unwrap_or((&s, ""));
    let fraction = if kind == "currency" {
        fraction
    } else {
        fraction.trim_end_matches('0')
    };
    let mut out = if n < 0. && magnitude > 0. {
        "-".to_string()
    } else {
        String::new()
    };
    out.push_str(&prefix);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out.push_str(unit);
    Some(out)
}

pub(super) fn call(name: &str, a: Args) -> Option<Value> {
    let s = match name {
        "Format" => formatted(a.num(0)?, a.str(1).unwrap_or("number"), a.num(2), a.str(3))?,
        "Default" => {
            return Some(
                if a.get(0).is_null() || a.get(0) == "" {
                    a.get(1)
                } else {
                    a.get(0)
                }
                .clone(),
            );
        }
        "Join" => {
            let (sep, field) = (a.str(1).unwrap_or(", "), a.str(2).unwrap_or(""));
            let mut out = String::new();
            let mut first = true;
            for item in a.array(0)? {
                let value = read(item, field);
                if value.is_null() {
                    continue;
                }
                if !first {
                    out.push_str(sep);
                }
                first = false;
                out.push_str(&display(value));
                if out.len() > MAX_STRING {
                    return None;
                }
            }
            out
        }
        "Plural" => {
            let n = a.num(0)?;
            let mut word = a.str(1)?.to_owned();
            if n.abs() != 1. {
                if let Some(plural) = a.str(2) {
                    word = plural.to_string();
                } else {
                    word.push('s');
                }
            }
            format!("{} {word}", formatted(n, "number", None, None)?)
        }
        "Pad" => {
            if !a.get(0).is_number() && !a.get(0).is_string() {
                return None;
            }
            let word = display(a.get(0));
            let size = a.num(1)?.clamp(0., 1000.) as usize;
            let by = a.str(2).filter(|c| !c.is_empty()).unwrap_or("0");
            let pad = by
                .chars()
                .cycle()
                .take(size.saturating_sub(word.chars().count()))
                .collect::<String>();
            pad + &word
        }
        "Upper" => a.str(0)?.to_uppercase(),
        "Lower" => a.str(0)?.to_lowercase(),
        "Trim" => a.str(0)?.trim().to_owned(),
        "Capitalize" => {
            let mut out = String::new();
            let mut first = true;
            for ch in a.str(0)?.chars() {
                if first {
                    out.extend(ch.to_uppercase());
                } else {
                    out.push(ch);
                }
                first = ch.is_whitespace() || "-(/\"".contains(ch);
            }
            out
        }
        "Split" => {
            let parts = a
                .str(0)?
                .split(a.str(1).unwrap_or(","))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .take(MAX_ITEMS + 1)
                .map(Value::from)
                .collect::<Vec<_>>();
            return (parts.len() <= MAX_ITEMS).then_some(Value::Array(parts));
        }
        "Replace" => {
            let (s, find, rep) = (a.str(0)?, a.str(1)?, a.str(2)?);
            if find.is_empty() {
                return Some(Value::from(s));
            }
            if s.len()
                + s.matches(find)
                    .count()
                    .saturating_mul(rep.len().saturating_sub(find.len()))
                > MAX_STRING
            {
                return None;
            }
            s.replace(find, rep)
        }
        "Duration" => {
            let seconds = a.num(0)?;
            let sign = if seconds < 0. { "-" } else { "" };
            let total = seconds.abs().round() as u64;
            let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
            let result = match a.str(1).unwrap_or("short") {
                "clock" if h > 0 => format!("{h}:{m:02}:{s:02}"),
                "clock" => format!("{m}:{s:02}"),
                "short" if h > 0 && m > 0 => format!("{h}h {m}m"),
                "short" if h > 0 => format!("{h}h"),
                "short" if m > 0 && s > 0 => format!("{m}m {s:02}s"),
                "short" if m > 0 => format!("{m}m"),
                "short" => format!("{s}s"),
                _ => return None,
            };
            format!("{sign}{result}")
        }
        _ => return None,
    };
    (s.len() <= MAX_STRING).then_some(Value::String(s))
}
