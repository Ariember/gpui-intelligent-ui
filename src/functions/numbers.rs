use super::*;

fn each(v: &Value, name: &str, factor: f64) -> Value {
    if let Some(arr) = v.as_array() {
        return Value::Array(arr.iter().map(|v| each(v, name, factor)).collect());
    }
    let x = coerce(v);
    number(match name {
        "Round" => (x * factor + 0.5).floor() / factor,
        "Abs" => x.abs(),
        "Floor" => x.floor(),
        _ => x.ceil(),
    })
}

pub(super) fn call(name: &str, a: Args) -> Option<Value> {
    match name {
        "Round" | "Floor" | "Ceil" | "Abs" => {
            return Some(each(a.get(0), name, 10_f64.powf(coerce(a.get(1)))));
        }
        "Sum" | "Avg" | "Min" | "Max" => {
            let items = a.array(0).unwrap_or(&[]);
            let iter = items.iter().map(coerce);
            return Some(number(match name {
                "Min" => iter.reduce(f64::min).unwrap_or(0.),
                "Max" => iter.reduce(f64::max).unwrap_or(0.),
                "Avg" => iter.sum::<f64>() / items.len().max(1) as f64,
                _ => iter.sum(),
            }));
        }
        "MixColor" => {
            let (x, y, t) = (hex(a.str(0)?)?, hex(a.str(1)?)?, a.num(2)?.clamp(0., 1.));
            let mut color = String::from("#");
            for (left, right) in x.into_iter().zip(y) {
                let value = (left + (right - left) * t).round() as u8;
                color.push_str(&format!("{value:02x}"));
            }
            return Some(Value::String(color));
        }
        _ => {}
    }
    let x = a.num(0)?;
    match name {
        "Sqrt" => return Some(number(x.sqrt())),
        "Allocate" => return allocate(x, a.numbers(1)?, a.num(2).unwrap_or(2.)),
        "Convert" => return Some(number(convert(x, a.str(1)?, a.str(2)?)?)),
        _ => {}
    }
    let y = a.num(1)?;
    let value = match name {
        "Pow" => x.powf(y),
        "Random" => {
            let (lo, hi) = (x.min(y), x.max(y));
            if a.get(2) == true {
                let (lo, hi) = (lo.ceil(), hi.floor());
                if lo > hi {
                    return None;
                }
                lo + (fastrand::f64() * (hi - lo + 1.)).floor()
            } else {
                lo + fastrand::f64() * (hi - lo)
            }
        }
        "Clamp" => x.clamp(y.min(a.num(2)?), y.max(a.num(2)?)),
        "Percent" => {
            if y == 0. {
                0.
            } else {
                x / y * 100.
            }
        }
        "Change" => {
            if y == 0. {
                return Some(Value::Null);
            } else {
                (x - y) / y.abs() * 100.
            }
        }
        "Lerp" => x + (y - x) * a.num(2)?,
        "Payment" => {
            let r = match a.str(3) {
                Some("decimal") => y,
                Some("percent") | None => y / 100.,
                _ => return None,
            };
            let periods = a.num(2)?;
            if periods <= 0. || r <= -1. {
                return None;
            }
            if r == 0. {
                x / periods
            } else {
                x * r / (-(-periods * r.ln_1p()).exp_m1())
            }
        }
        _ => return None,
    };
    value.is_finite().then(|| number(value))
}

fn hex(s: &str) -> Option<[f64; 3]> {
    let s = s.trim();
    let s = s.strip_prefix('#').unwrap_or(s);
    if !matches!(s.len(), 3 | 6) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut channels = [0.; 3];
    let width = s.len() / 3;
    for (i, c) in channels.iter_mut().enumerate() {
        let byte = u8::from_str_radix(&s[i * width..(i + 1) * width], 16).ok()?;
        *c = f64::from(if width == 1 { byte * 17 } else { byte });
    }
    Some(channels)
}

fn allocate(total: f64, weights: Vec<f64>, decimals: f64) -> Option<Value> {
    let sum = weights.iter().sum::<f64>();
    if weights.is_empty() || !sum.is_finite() || weights.iter().any(|v| *v < 0.) {
        return None;
    }
    if sum == 0. {
        return Some(Value::Array(vec![Value::from(0); weights.len()]));
    }
    let scale = 10_f64.powi(decimals.round().clamp(0., 6.) as i32);
    let units = (total.abs() * scale).round();
    if units > 9_007_199_254_740_991. {
        return None;
    }
    let exact = weights
        .iter()
        .map(|w| units * (w / sum))
        .collect::<Vec<_>>();
    let mut parts = exact.iter().map(|x| x.floor()).collect::<Vec<_>>();
    let remaining = (units - parts.iter().sum::<f64>()) as usize;
    let mut order = (0..parts.len()).collect::<Vec<_>>();
    order.sort_by(|&a, &b| exact[b].fract().total_cmp(&exact[a].fract()));
    for i in order.into_iter().take(remaining) {
        parts[i] += 1.;
    }
    Some(Value::Array(
        parts
            .into_iter()
            .map(|v| number(v * total.signum() / scale))
            .collect(),
    ))
}

fn unit(name: &str) -> Option<(u8, f64)> {
    Some(match name {
        "mm" => (0, 0.001),
        "cm" => (0, 0.01),
        "m" => (0, 1.),
        "km" => (0, 1000.),
        "in" => (0, 0.0254),
        "ft" => (0, 0.3048),
        "yd" => (0, 0.9144),
        "mi" => (0, 1609.344),
        "mg" => (1, 1e-6),
        "g" => (1, 0.001),
        "kg" => (1, 1.),
        "oz" => (1, 0.028349523125),
        "lb" => (1, 0.45359237),
        "st" => (1, 6.35029318),
        "ml" => (2, 0.001),
        "l" => (2, 1.),
        "tsp" => (2, 0.00492892159375),
        "tbsp" => (2, 0.0147867647812),
        "floz" => (2, 0.0295735295625),
        "cup" => (2, 0.2365882365),
        "pt" => (2, 0.473176473),
        "qt" => (2, 0.946352946),
        "gal" => (2, 3.785411784),
        "m/s" => (3, 1.),
        "km/h" => (3, 1. / 3.6),
        "mph" => (3, 0.44704),
        "kn" => (3, 0.514444),
        "m2" => (4, 1.),
        "km2" => (4, 1e6),
        "ft2" => (4, 0.09290304),
        "ha" => (4, 10000.),
        "acre" => (4, 4046.8564224),
        _ => return None,
    })
}

fn convert(value: f64, from: &str, to: &str) -> Option<f64> {
    let (from, to) = (
        from.trim().to_ascii_lowercase(),
        to.trim().to_ascii_lowercase(),
    );
    let c = match from.as_str() {
        "f" => (value - 32.) * 5. / 9.,
        "c" => value,
        "k" => value - 273.15,
        _ => {
            let ((a, f), (b, t)) = (unit(&from)?, unit(&to)?);
            return (a == b).then_some(value * f / t);
        }
    };
    match to.as_str() {
        "c" => Some(c),
        "f" => Some(c * 9. / 5. + 32.),
        "k" => Some(c + 273.15),
        _ => None,
    }
}
