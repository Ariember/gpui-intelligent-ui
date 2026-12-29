//! Small composable readouts. All geometry is in logical GPUI units.
use super::{paint::Paint, *};
use gpui::{canvas, relative};

impl Frame<'_, '_> {
    pub(super) fn details(&mut self, n: &Node, key: &str) -> AnyElement {
        match n.kind {
            C::Metric => self.metric(n),
            C::Progress => self.progress(n),
            C::Steps | C::Timeline => self.timeline(n),
            C::KeyValue => self.key_value(n),
            C::Callout => {
                let tone = self.p.color(n.string(2)).unwrap_or(self.p.info);
                let symbol = match n.string(2) {
                    "danger" => "circle-alert",
                    "warning" => "triangle-alert",
                    "success" => "circle-check",
                    _ => "info",
                };
                let text = col()
                    .flex_1()
                    .gap_1()
                    .when(!n.string(0).is_empty(), |v| {
                        v.child(label(n.text(0), 14., tone).font_weight(FontWeight::SEMIBOLD))
                    })
                    .child(label(n.text(1), 13., self.p.ink));
                row()
                    .items_start()
                    .gap(px(10.))
                    .p(px(13.))
                    .rounded(px(10.))
                    .bg(tone.opacity(0.09))
                    .child(div().pt(px(2.)).child(icon(symbol, 16., tone)))
                    .child(text)
                    .into_any_element()
            }
            C::Gallery | C::ImageCompare | C::FileLink => self.resources(n, key),
            _ => unreachable!(),
        }
    }

    fn metric(&self, n: &Node) -> AnyElement {
        let p = self.p;
        let change = n.text(2);
        let tone = p.color(n.string(4)).unwrap_or_else(|| {
            if change.starts_with(['-', '−']) {
                p.danger
            } else if change.starts_with('+') {
                p.success
            } else {
                p.info
            }
        });
        let value = if n.value(1).is_null() {
            "—".into()
        } else {
            n.text(1)
        };
        let mut base = col()
            .gap(px(6.))
            .p(px(14.))
            .rounded(px(12.))
            .bg(p.canvas)
            .border_1()
            .border_color(p.border)
            .child(label(n.text(0), 12., p.muted).font_weight(FontWeight::MEDIUM))
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        label(value, 24., p.ink)
                            .font_weight(FontWeight::SEMIBOLD)
                            .font_features(gpui::FontFeatures(Arc::new(vec![("tnum".into(), 1)]))),
                    )
                    .when(!change.is_empty(), |el| {
                        el.child(
                            label(change, 12., tone)
                                .font_weight(FontWeight::MEDIUM)
                                .px(px(7.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(tone.opacity(0.1)),
                        )
                    }),
            );
        if let Some(data) = n.value(3).as_array() {
            let values: Vec<_> = data.iter().map(Value::as_f64).collect();
            let range = values.iter().flatten().copied().fold(None, |bounds, v| {
                Some(bounds.map_or((v, v), |(min, max): (f64, f64)| (min.min(v), max.max(v))))
            });
            if let Some((min, max)) = range {
                base = base.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            let mut pen = Paint { window, cx, bounds };
                            let mut segment = Vec::new();
                            let mut last = None;
                            let w = (pen.width() - 8.).max(1.);
                            let h = pen.height() - 10.;
                            for (i, value) in values.iter().enumerate() {
                                if let Some(v) = value {
                                    let x = 4.
                                        + w * i as f32
                                            / values.len().saturating_sub(1).max(1) as f32;
                                    let y = 5.
                                        + h * if min == max {
                                            0.5
                                        } else {
                                            ((max - v) / (max - min)) as f32
                                        };
                                    segment.push((x, y));
                                    last = Some((x, y));
                                } else {
                                    draw_spark(&mut pen, &segment, tone);
                                    segment.clear();
                                }
                            }
                            draw_spark(&mut pen, &segment, tone);
                            if let Some((x, y)) = last {
                                pen.dot(x, y, 3., tone);
                            }
                        },
                    )
                    .h(px(38.))
                    .w_full(),
                );
            } else {
                base = base.child(label(
                    self.lang.pick("No trend data", "暂无趋势数据"),
                    12.,
                    p.muted,
                ));
            }
        }
        base.into_any_element()
    }

    fn progress(&self, n: &Node) -> AnyElement {
        let p = self.p;
        let (Some(used), Some(max)) =
            (n.value(1).as_f64(), n.value(2).as_f64().filter(|v| *v > 0.))
        else {
            return label(
                self.lang.pick(
                    "A positive capacity is required",
                    "请提供有效用量和正数上限",
                ),
                13.,
                p.danger,
            )
            .into_any_element();
        };
        let tone = p
            .color(n.string(4))
            .unwrap_or(if used > max { p.danger } else { p.info });
        let measure = format!("{} / {} {}", n.text(1), n.text(2), n.string(3));
        col()
            .gap(px(8.))
            .child(
                row()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(label(n.text(0), 13., p.ink).font_weight(FontWeight::MEDIUM))
                    .child(label(measure, 13., tone).font_weight(FontWeight::SEMIBOLD)),
            )
            .child(
                div()
                    .w_full()
                    .h(px(7.))
                    .rounded_full()
                    .bg(p.ink.opacity(0.09))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(tone)
                            .w(relative((used / max).clamp(0., 1.) as f32)),
                    ),
            )
            .into_any_element()
    }

    fn timeline(&self, n: &Node) -> AnyElement {
        let p = self.p;
        let items = n.value(0).as_array().map(Vec::as_slice).unwrap_or_default();
        if items.is_empty() {
            return label(self.lang.pick("No entries", "暂无记录"), 13., p.muted)
                .into_any_element();
        }
        let mut base = col();
        for (i, item) in items.iter().enumerate() {
            let (tone, symbol) = match item["status"].as_str() {
                Some("done" | "success") => (p.success, "check"),
                Some("active") => (p.info, "circle-dot"),
                Some("failed" | "danger") => (p.danger, "x"),
                Some("warning") => (p.warning, "triangle-alert"),
                _ => (p.muted, ""),
            };
            let mut mark = row()
                .justify_center()
                .size(px(23.))
                .rounded_full()
                .bg(tone.opacity(0.12));
            mark = if !symbol.is_empty() {
                mark.child(icon(symbol, 14., tone))
            } else if n.kind == C::Steps {
                mark.child(label((i + 1).to_string(), 12., tone))
            } else {
                mark.child(div().size(px(7.)).rounded_full().bg(tone))
            };
            let last = i + 1 == items.len();
            let line = col()
                .items_center()
                .flex_shrink_0()
                .gap_1()
                .child(mark)
                .when(!last, |v| {
                    v.child(div().w(px(1.)).flex_1().mb_1().bg(p.border))
                });
            let header = row()
                .flex_wrap()
                .gap_2()
                .justify_between()
                .min_h(px(23.))
                .child(label(display(&item["label"]), 14., p.ink).font_weight(FontWeight::SEMIBOLD))
                .when_some(item["time"].as_str(), |v, time| {
                    v.child(label(time.to_owned(), 12., p.muted))
                });
            let body = col()
                .flex_1()
                .gap_1()
                .child(header)
                .when(!last, |v| v.pb(px(17.)))
                .when_some(item["detail"].as_str(), |v, text| {
                    v.child(label(text.to_owned(), 13., p.muted))
                });
            base = base.child(row().items_stretch().gap_3().child(line).child(body));
        }
        base.into_any_element()
    }

    fn key_value(&self, n: &Node) -> AnyElement {
        let p = self.p;
        let items = n.value(0).as_array().map(Vec::as_slice).unwrap_or_default();
        if items.is_empty() {
            return label(self.lang.pick("No values", "暂无数据"), 13., p.muted).into_any_element();
        }
        let mut base = col();
        for (i, item) in items.iter().enumerate() {
            let text = if item["value"].is_null() {
                "—".to_owned()
            } else {
                display(&item["value"])
            };
            let color = item["tone"]
                .as_str()
                .and_then(|s| p.color(s))
                .unwrap_or(p.ink);
            base = base.child(
                row()
                    .gap_x_3()
                    .gap_y_1()
                    .py(px(8.))
                    .flex_wrap()
                    .justify_between()
                    .when(i > 0, |v| v.border_t_1().border_color(p.border))
                    .child(label(display(&item["label"]), 13., p.muted))
                    .child(
                        label(text, 13., color)
                            .font_weight(FontWeight::MEDIUM)
                            .when(item["mono"] == true, |v| v.font_family("Consolas")),
                    ),
            );
        }
        base.into_any_element()
    }
}

fn draw_spark(pen: &mut Paint<'_>, segment: &[(f32, f32)], color: Hsla) {
    let Some(&(x, y)) = segment.first() else {
        return;
    };
    if segment.len() == 1 {
        pen.dot(x, y, 2., color);
        return;
    }
    let mut area = segment.to_vec();
    area.extend([(segment.last().unwrap().0, pen.height()), (x, pen.height())]);
    pen.poly(&area, color.opacity(0.08), 0., true);
    pen.poly(segment, color, 1.9, false);
}
