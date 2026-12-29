use super::*;
use chrono::{Datelike, Local, Months, NaiveDate};

impl Frame<'_, '_> {
    pub(super) fn calendar(&mut self, n: &Node, key: &str, binding: &str) -> AnyElement {
        let p = self.p;
        let lang = self.lang;
        let open = self.ui.expanded.contains(key);
        let selected = n.string(0).parse::<NaiveDate>().ok();
        let min = n.string(2).parse::<NaiveDate>().ok();
        let max = n.string(3).parse::<NaiveDate>().ok();
        if (!n.string(2).is_empty() && min.is_none())
            || (!n.string(3).is_empty() && max.is_none())
            || matches!((min,max), (Some(lo),Some(hi)) if lo>hi)
        {
            return label(
                lang.pick("Invalid date range", "日期范围无效"),
                13.,
                p.danger,
            )
            .into_any_element();
        }
        let title = if n.string(0).is_empty() {
            lang.pick("Choose date", "选择日期").to_owned()
        } else {
            n.text(0)
        };
        let mut outer = col().gap(px(6.));
        if !n.string(1).is_empty() {
            outer = outer.child(label(n.text(1), 13., p.ink).font_weight(FontWeight::MEDIUM));
        }
        let id = key.to_owned();
        outer = outer.child(
            self.clickable(
                row()
                    .gap_2()
                    .rounded(px(9.))
                    .border_1()
                    .border_color(p.border)
                    .py(px(8.))
                    .px(px(10.))
                    .child(icon("calendar", 16., p.muted))
                    .child(label(title.clone(), 13., p.ink)),
                key,
                &title,
                move |this, _, cx| {
                    this.selection.remove(&id);
                    this.toggle(&id, cx);
                },
            )
            .aria_expanded(open),
        );
        if !open {
            return self.popup(key, outer, None, Some(292.));
        }
        let month = self
            .ui
            .selection
            .get(key)
            .and_then(|s| s.parse().ok())
            .or(selected)
            .unwrap_or_else(|| Local::now().date_naive())
            .clamp(min.unwrap_or(NaiveDate::MIN), max.unwrap_or(NaiveDate::MAX))
            .with_day(1)
            .unwrap();
        let mut nav = row().justify_between().gap_1();
        for (back, target) in [
            (true, month.checked_sub_months(Months::new(1))),
            (false, month.checked_add_months(Months::new(1))),
        ] {
            if !back {
                let format = lang.pick("%B %Y", "%Y年%-m月");
                nav = nav.child(
                    label(month.format(format).to_string(), 13., p.ink)
                        .font_weight(FontWeight::MEDIUM),
                );
            }
            if let Some(target) = target
                && !(back && min.is_some_and(|x| month <= x))
                && !(!back && max.is_some_and(|x| target > x))
            {
                let name = if back {
                    "chevron-left"
                } else {
                    "chevron-right"
                };
                let id = key.to_owned();
                nav = nav.child(self.clickable(
                    div().rounded_md().p_1().child(icon(name, 16., p.ink)),
                    &format!("{key}.{name}"),
                    name,
                    move |this, _, cx| {
                        this.selection.insert(id.clone(), target.to_string());
                        cx.notify();
                    },
                ));
            }
        }
        let mut days = div().grid().grid_cols(7).gap(px(2.));
        for day in lang
            .pick("M T W T F S S", "一 二 三 四 五 六 日")
            .split_whitespace()
        {
            days = days.child(label(day, 12., p.muted).text_center());
        }
        for _ in 0..month.weekday().num_days_from_monday() {
            days = days.child(div());
        }
        for d in 1..=31 {
            let Some(day) = month.with_day(d) else {
                break;
            };
            let active = Some(day) == selected;
            let btn = label(d.to_string(), 12., if active { p.canvas } else { p.ink })
                .h(px(27.))
                .line_height(px(27.))
                .rounded_md()
                .text_center()
                .bg(if active { p.ink } else { p.surface });
            if min.is_some_and(|x| day < x) || max.is_some_and(|x| day > x) {
                days = days.child(btn.opacity(0.35));
                continue;
            }
            let (id, binding) = (key.to_owned(), binding.to_owned());
            days = days.child(self.clickable(
                btn,
                &format!("{key}.{d}"),
                &day.to_string(),
                move |this, _, cx| {
                    this.expanded.remove(&id);
                    this.change(&binding, Value::String(day.to_string()), cx);
                },
            ));
        }
        let panel = col()
            .p_2()
            .gap_2()
            .border_1()
            .border_color(p.border)
            .bg(p.canvas)
            .rounded_lg()
            .child(nav)
            .child(days)
            .into_any_element();
        self.popup(key, outer, Some(panel), Some(292.))
    }
}
