use super::*;
use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate, SecondsFormat, Utc};

fn instant(value: &Value) -> Option<DateTime<Local>> {
    if let Some(n) = value.as_f64() {
        return Some(DateTime::<Utc>::from_timestamp_millis(n as i64)?.with_timezone(&Local));
    }
    let s = value.as_str()?.trim();
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.with_timezone(&Local))
        .or_else(|| {
            s.parse::<chrono::NaiveDateTime>()
                .ok()?
                .and_local_timezone(Local)
                .single()
        })
}

pub(super) fn date(v: &Value) -> Option<NaiveDate> {
    if let Some(s) = v.as_str()
        && s.trim().len() == 10
    {
        return NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok();
    }
    Some(instant(v)?.date_naive())
}

pub(super) fn start(day: NaiveDate, unit: &str) -> Option<NaiveDate> {
    match unit {
        "year" => day.with_ordinal(1),
        "month" => day.with_day(1),
        "week" => day.checked_sub_days(Days::new(day.weekday().num_days_from_monday().into())),
        "day" => Some(day),
        _ => None,
    }
}

pub(super) fn call(name: &str, a: Args) -> Option<Value> {
    match name {
        "Now" => {
            return Some(Value::String(
                Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
            ));
        }
        "Today" => return Some(Value::String(Local::now().date_naive().to_string())),
        _ => {}
    }
    let day = date(a.get(0))?;
    let result = match name {
        "FormatDate" => {
            let style = a.str(1).unwrap_or("date");
            if matches!(style, "time" | "datetime") {
                let at = instant(a.get(0))?;
                let fmt = if style == "time" {
                    "%-I:%M %p"
                } else {
                    "%b %-d, %-I:%M %p"
                };
                return Some(Value::String(at.format(fmt).to_string()));
            }
            let fmt = match style {
                "date" => "%b %-d, %Y",
                "short" => "%b %-d",
                "long" => "%A, %B %-d, %Y",
                "weekday" => "%a",
                "month" => "%b %Y",
                "iso" => "%Y-%m-%d",
                _ => return None,
            };
            return Some(Value::String(day.format(fmt).to_string()));
        }
        "DaysBetween" => return Some(Value::from((date(a.get(1))? - day).num_days())),
        "MonthsBetween" => {
            let to = date(a.get(1))?;
            let mut n = (to.year() - day.year()) * 12 + (to.month() as i32 - day.month() as i32);
            if n > 0 && to.day() < day.day() {
                n -= 1;
            }
            if n < 0 && to.day() > day.day() {
                n += 1;
            }
            return Some(Value::from(n));
        }
        "StartOf" => start(day, a.str(1)?)?,
        "AddDays" => {
            let n = a.num(1)? as i64;
            day.checked_add_signed(chrono::TimeDelta::try_days(n)?)?
        }
        "AddMonths" => {
            let n = a.num(1)? as i32;
            let months = Months::new(n.unsigned_abs());
            if n < 0 {
                day.checked_sub_months(months)?
            } else {
                day.checked_add_months(months)?
            }
        }
        _ => return None,
    };
    Some(Value::String(result.to_string()))
}
