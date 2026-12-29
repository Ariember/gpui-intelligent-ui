//! Chart inference follows the upstream library's distinction between labels
//! (years, codes, identifiers) and quantities formatted for people.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

fn number(value: &Value) -> Option<f64> {
    static MONEY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)^[-+−]?[$€£¥₹]?\s?(?:[0-9]{1,3}(?:,[0-9]{3})+|[0-9]{1,2}(?:,[0-9]{2})+,[0-9]{3}|[0-9]+)(?:\.[0-9]+)?\s?[kmb%]?$"
    ).expect("chart quantity syntax")
    });
    let n = if let Some(x) = value.as_f64() {
        x
    } else {
        let s = value.as_str()?.trim();
        if let Ok(x) = s.parse::<f64>() {
            x
        } else {
            if !MONEY.is_match(s) {
                return None;
            }
            let factor = match s.as_bytes().last()?.to_ascii_lowercase() {
                b'k' => 1e3,
                b'm' => 1e6,
                b'b' => 1e9,
                _ => 1.,
            };
            s.replace('−', "-")
                .chars()
                .filter(|c| c.is_ascii_digit() || "+-.".contains(*c))
                .collect::<String>()
                .parse::<f64>()
                .ok()?
                * factor
        }
    };
    (n.is_finite() && n.abs() <= 1e30).then_some(n)
}

#[derive(Default)]
struct Column {
    number: bool,
    measure: bool,
    text: bool,
    code: bool,
    non_year: bool,
}

impl Column {
    fn observe(&mut self, value: &Value) {
        self.number |= value.is_number();
        if value.is_null() {
            return;
        }
        let s = value.as_str().unwrap_or("").trim();
        if value.is_string() && (matches!(s, "" | "—" | "–" | "-") || s.eq_ignore_ascii_case("n/a"))
        {
            return;
        }
        if number(value).is_none() {
            self.text = true;
            return;
        }
        self.measure = true;
        let digits = s.bytes().all(|c| c.is_ascii_digit());
        self.code |= s.starts_with('0') && s.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
            || digits && s.len() >= 7;
        self.non_year |= !digits || s.len() != 4 || !(s.starts_with("19") || s.starts_with("20"));
    }
    fn numeric(&self) -> bool {
        self.measure && !self.text
    }
    fn label(&self) -> bool {
        self.code || !self.non_year
    }
}

impl Chart {
    pub(super) fn parse(n: &Node, p: Palette) -> Option<Self> {
        let opts = n.value(7);
        let kind = match n.string(0) {
            "column" => "bar",
            "bar" if opts["orientation"] == "horizontal" => "horizontalBar",
            other => other,
        };
        if !matches!(
            kind,
            "bar" | "horizontalBar" | "area" | "pie" | "donut" | "line" | "scatter"
        ) {
            return None;
        }
        let mut rows: Vec<_> = n
            .value(1)
            .as_array()?
            .iter()
            .filter(|v| v.is_object())
            .collect();
        let first = rows.first()?.as_object()?;
        let mut keys = Vec::new();
        let mut columns: HashMap<&str, Column> = HashMap::new();
        for r in &rows {
            for (k, v) in r.as_object()? {
                let col = columns.entry(k.as_str()).or_insert_with(|| {
                    keys.push(k.as_str());
                    Column::default()
                });
                col.observe(v);
            }
        }
        let text = || {
            first
                .iter()
                .filter(|(_, v)| v.is_string())
                .map(|(k, _)| k.as_str())
        };
        let category = n
            .value(2)
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| text().find(|&k| !columns[k].numeric()))
            .or_else(|| text().next())
            .or_else(|| keys.first().copied())?;
        let id_key =
            opts["idKey"]
                .as_str()
                .unwrap_or(if n.binding.is_some() && n.string(2).is_empty() {
                    "id"
                } else {
                    category
                });
        let size_key = opts["sizeKey"].as_str();
        let mut names: Vec<_> = n
            .value(3)
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if names.is_empty() {
            keys.retain(|k| *k != category && *k != id_key && Some(*k) != size_key);
            names.extend(keys.iter().copied().filter(|&k| columns[k].number));
            names.extend(keys.iter().copied().filter(|&k| {
                let col = &columns[k];
                !col.number && col.numeric() && !col.label()
            }));
            if names.is_empty() {
                names.extend(keys.into_iter().filter(|k| columns[k].numeric()));
            }
        }
        if names.is_empty() || names.len() > 48 || rows.len() * names.len() > 60_000 {
            return None;
        }
        if kind == "scatter" {
            rows.retain(|r| {
                number(&r[category]).is_some() && names.iter().any(|&key| number(&r[key]).is_some())
            });
            if rows.is_empty() {
                return None;
            }
        }
        let categories = rows.iter().map(|r| display(&r[category])).collect();
        let ids = rows.iter().map(|r| display(&r[id_key])).collect::<Vec<_>>();
        let sizes = rows
            .iter()
            .map(|r| size_key.and_then(|k| number(&r[k])).unwrap_or(0.).max(0.))
            .collect::<Vec<_>>();
        let max_size = sizes.iter().copied().fold(0., f64::max);
        let radii = sizes
            .iter()
            .map(|x| {
                if max_size > 0. {
                    3. + 10. * (x / max_size).sqrt() as f32
                } else {
                    4.5
                }
            })
            .collect();
        let x = rows
            .iter()
            .enumerate()
            .map(|(i, r)| number(&r[category]).unwrap_or(i as f64))
            .collect();
        let series = names
            .into_iter()
            .enumerate()
            .map(|(slot, name)| Series {
                slot,
                name: name.to_owned(),
                values: rows.iter().map(|r| number(&r[name])).collect(),
            })
            .collect::<Vec<_>>();
        if !series.iter().any(|s| s.values.iter().any(Option::is_some)) {
            return None;
        }
        Some(Self {
            kind: kind.to_owned(),
            selected: n
                .value(8)
                .as_str()
                .and_then(|id| ids.iter().position(|s| s == id)),
            highlight: (!opts["highlight"].is_null())
                .then(|| display(&opts["highlight"]))
                .and_then(|id| ids.iter().position(|s| *s == id)),
            unit: opts["unit"].as_str().unwrap_or("").to_owned(),
            baseline: number(&opts["baseline"]),
            target: number(&opts["target"]),
            ids,
            radii,
            categories,
            x,
            series,
            stacked: n.bool(5) && matches!(kind, "bar" | "horizontalBar" | "area"),
            percent: n.string(4) == "percent",
            p,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn chart(source: &str) -> Chart {
        let doc = Runtime::parse(source).unwrap().render().unwrap();
        Chart::parse(&doc.root, Palette::light()).unwrap()
    }
    #[test]
    fn numeric_columns_accept_display_units_without_plotting_ids() {
        for (v, n) in [
            ("1,200", 1200.),
            ("−¥4.5k", -4500.),
            ("65%", 65.),
            ("1e2", 100.),
            ("₹1,00,000", 100000.),
            (".6", 0.6),
        ] {
            assert_eq!(number(&json!(v)), Some(n));
        }
        for v in ["NaN", "things", "3,2", "—", "1e9999"] {
            assert_eq!(number(&json!(v)), None);
        }
        let c = chart(
            r#"root=Chart("bar",[{price:"$9.50",id:"0034",year:"2026",label:"Fruit",qty:1},{price:"—",id:"0015",year:"2027",label:"Rice",qty:3}])"#,
        );
        assert_eq!(c.categories, ["Fruit", "Rice"]);
        assert_eq!(
            c.series.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["qty", "price"]
        );
        assert_eq!(c.series[1].values, [Some(9.5), None]);
    }
    #[test]
    fn scatter_skips_non_numeric_coordinate_pairs() {
        let c = chart(
            r#"root=Chart("scatter",[{x:"3.2",y:"10k"},{x:"abc",y:12},{x:3,y:null}],"x",["y"])"#,
        );
        assert_eq!(c.x, [3.2]);
        assert_eq!(c.series[0].values, [Some(10000.)]);
    }
}
