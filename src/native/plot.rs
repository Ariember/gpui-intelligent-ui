mod axes;
mod data;
use super::{paint::Paint, *};
use gpui::canvas;
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Debug)]
struct Series {
    slot: usize,
    name: String,
    values: Vec<Option<f64>>,
}

struct Chart {
    kind: String,
    categories: Vec<String>,
    x: Vec<f64>,
    series: Vec<Series>,
    ids: Vec<String>,
    selected: Option<usize>,
    highlight: Option<usize>,
    radii: Vec<f32>,
    unit: String,
    baseline: Option<f64>,
    target: Option<f64>,
    stacked: bool,
    percent: bool,
    p: Palette,
}

fn compact(x: f64) -> String {
    if x.abs() >= 1e15 || (x != 0. && x.abs() < 1e-5) {
        return format!("{x:.1e}");
    }
    for (scale, unit) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "k")] {
        if x.abs() >= scale {
            let amount = format!("{:.1}", x / scale);
            return format!("{}{unit}", amount.trim_end_matches(".0"));
        }
    }
    let decimals = if x.abs() > 0. && x.abs() < 0.01 { 5 } else { 2 };
    let s = format!("{x:.decimals$}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn shorten(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        text.to_owned()
    } else {
        text.chars()
            .take(width.saturating_sub(1))
            .chain(['…'])
            .collect()
    }
}

fn limits(min: f64, max: f64) -> (f64, f64) {
    if min == max {
        let pad = (min.abs() * 0.05).max(0.5);
        return (min - pad, max + pad);
    }
    let step = 10f64.powf(((max - min) / 4.).log10().floor());
    if !step.is_finite() || step == 0. {
        return (min, max);
    }
    let stride = match (max - min) / (step * 4.) {
        v if v <= 1. => step,
        v if v <= 2. => step * 2.,
        v if v <= 5. => step * 5.,
        _ => step * 10.,
    };
    (
        (min / stride).floor() * stride,
        (max / stride).ceil() * stride,
    )
}

impl Chart {
    fn amount(&self, value: f64) -> String {
        format!("{}{}", compact(value), self.unit)
    }

    fn marked(&self, i: usize) -> bool {
        self.selected == Some(i) || self.highlight == Some(i)
    }

    fn slice_at(&self, width: f32, height: f32, x: f32, y: f32) -> Option<usize> {
        let r = width.min(height) * 0.5 - 4.;
        let inner = if self.kind == "donut" { r * 0.64 } else { 0. };
        let (dx, dy) = (x - width * 0.5, y - height * 0.5);
        if !(inner..=r).contains(&dx.hypot(dy)) {
            return None;
        }
        let value = ((dy.atan2(dx) + FRAC_PI_2).rem_euclid(TAU) / TAU) as f64 * self.total();
        let mut sum = 0.;
        self.slices().find_map(|(i, _, v)| {
            sum += v;
            (value < sum).then_some(i)
        })
    }
    fn is_round(&self) -> bool {
        matches!(self.kind.as_str(), "pie" | "donut")
    }
    fn total(&self) -> f64 {
        self.series[0]
            .values
            .iter()
            .flatten()
            .map(|v| v.max(0.))
            .sum()
    }
    fn slices(&self) -> impl Iterator<Item = (usize, &str, f64)> {
        self.categories
            .iter()
            .enumerate()
            .filter_map(move |(i, label)| {
                self.series[0].values[i]
                    .filter(|&v| v > 0.)
                    .map(|v| (i, label.as_str(), v))
            })
    }

    fn round(&self, pen: &mut Paint<'_>) {
        let total = self.total();
        if total <= 0. {
            return;
        }
        let (x, y) = (pen.width() / 2., pen.height() / 2.);
        let r = x.min(y) - 4.;
        if r < 1. {
            return;
        }
        let inner = if self.kind == "donut" { r * 0.64 } else { 0. };
        let mouse = pen.window.mouse_position() - pen.bounds.origin;
        let dy = mouse.y.as_f32() - y;
        let hover = self.slice_at(
            pen.width(),
            pen.height(),
            mouse.x.as_f32(),
            mouse.y.as_f32(),
        );
        let mut info = None;
        let mut start = -FRAC_PI_2;
        for (i, name, v) in self.slices() {
            let angle = (v / total) as f32 * TAU;
            let over = hover == Some(i);
            if over {
                info = Some((name, v));
            }
            let r = if over || self.marked(i) { r + 3. } else { r };
            let gap = (angle * 0.1).min(0.013);
            let count = ((angle * 24.).ceil() as usize).clamp(3, 160);
            let arc = |j: usize, r: f32| {
                let a = start + gap / 2. + (angle - gap) * j as f32 / count as f32;
                (x + a.cos() * r, y + a.sin() * r)
            };
            let mut points = (0..=count).map(|i| arc(i, r)).collect::<Vec<_>>();
            if inner > 0. {
                points.extend((0..=count).rev().map(|i| arc(i, inner)));
            } else {
                points.push((x, y));
            }
            let color = self.p.chart[i % 6];
            pen.poly(
                &points,
                if self.selected.is_some() && !self.marked(i) {
                    color.opacity(0.48)
                } else {
                    color
                },
                0.,
                true,
            );
            start += angle;
        }
        if inner > 20. {
            let sum = self.amount(total);
            pen.text(
                &sum,
                (x, y),
                18f32.min(inner * 1.8 / sum.len().max(1) as f32),
                self.p.ink,
                0.5,
                FontWeight::SEMIBOLD,
            );
        }
        if let Some((name, value)) = info {
            let w = pen.width().min(168.);
            let left = (mouse.x.as_f32() - w / 2.).clamp(0., pen.width() - w);
            let top = if dy < 0. {
                mouse.y.as_f32() + 8.
            } else {
                mouse.y.as_f32() - 56.
            };
            pen.rect(left, top, w, 46., 8., self.p.ink.opacity(0.94));
            pen.text(
                &shorten(name, 16),
                (left + 10., top + 14.),
                12.,
                self.p.canvas,
                0.,
                FontWeight::NORMAL,
            );
            let amount = format!("{}   {:.1}%", self.amount(value), 100. * value / total);
            pen.text(
                &amount,
                (left + 10., top + 32.),
                12.,
                self.p.canvas,
                0.,
                FontWeight::SEMIBOLD,
            );
        }
    }

    fn y_range(&self) -> (f64, f64) {
        let (mut lo, mut hi) = (0f64, 0f64);
        for i in 0..self.categories.len() {
            let (mut pos, mut neg) = (0., 0.);
            for s in &self.series {
                let value = s.values[i].unwrap_or(0.);
                if self.stacked {
                    pos += value.max(0.);
                    neg += value.min(0.);
                } else {
                    lo = lo.min(value);
                    hi = hi.max(value);
                }
            }
            lo = lo.min(neg);
            hi = hi.max(pos);
        }
        for v in [self.baseline, self.target].into_iter().flatten() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        if lo == hi { (0., 1.) } else { limits(lo, hi) }
    }
}

impl Frame<'_, '_> {
    pub(super) fn chart(&mut self, n: &Node, key: &str) -> AnyElement {
        let p = self.p;
        let Some(mut chart) = Chart::parse(n, p) else {
            let empty = n.value(1).as_array().is_some_and(Vec::is_empty);
            let msg = if empty {
                self.lang.pick("No data", "暂无数据")
            } else {
                self.lang.pick("Unsupported chart data", "图表数据无效")
            };
            return label(msg, 13., p.muted)
                .bg(p.surface)
                .rounded_lg()
                .text_center()
                .py_6()
                .into_any_element();
        };
        let round = chart.is_round();
        let height = if round {
            182.
        } else {
            n.number(6, 222.).clamp(120., 760.) as f32
        };
        let mut legend = row().flex_wrap().gap_x(px(15.)).gap_y(px(5.));
        let entry = |i: usize, name: String, shown: bool| {
            row()
                .gap(px(6.))
                .child(
                    div()
                        .size(px(9.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(p.chart[i % 6]),
                )
                .child(
                    label(name, 12., p.muted)
                        .when(shown, |e| e.debug_selector(|| format!("{key}.shown.{i}"))),
                )
        };
        if round {
            let total = chart.total();
            if total <= 0. {
                return label(
                    self.lang.pick("No positive values", "没有正数数据"),
                    13.,
                    p.muted,
                )
                .into_any_element();
            }
            for (i, title, value) in chart.slices().take(80) {
                let amount = if chart.percent {
                    format!("{:.1}%", 100. * value / total)
                } else {
                    chart.amount(value)
                };
                let tag = entry(i, format!("{title}  {amount}"), true);
                if let Some(binding) = &n.binding {
                    let id = chart.ids[i].clone();
                    let binding = binding.clone();
                    legend = legend.child(
                        self.clickable(
                            tag,
                            &format!("{key}.slice.{i}"),
                            title,
                            move |ui, _, cx| {
                                ui.select_value(&binding, &id, false, cx);
                            },
                        )
                        .aria_selected(chart.selected == Some(i)),
                    );
                } else {
                    legend = legend.child(tag);
                }
            }
        } else {
            let id = |s: &Series| format!("{key}.hide.{}", s.name);
            let visible = |s: &Series| !self.ui.expanded.contains(&id(s));
            let count = chart.series.iter().filter(|s| visible(s)).count();
            for series in &chart.series {
                let show = visible(series) || count == 0;
                let name = if chart.unit.is_empty() {
                    series.name.clone()
                } else {
                    format!("{} ({})", series.name, chart.unit)
                };
                let tag = entry(series.slot, name, show);
                if chart.series.len() < 2 {
                    legend = legend.child(tag);
                    continue;
                }
                let hidden = id(series);
                let toggle = self
                    .clickable(
                        tag.opacity(if show { 1. } else { 0.45 }),
                        &format!("{key}.series.{}", series.slot),
                        &series.name,
                        move |ui, _, cx| {
                            if !show || count != 1 {
                                ui.toggle(&hidden, cx);
                            }
                        },
                    )
                    .aria_selected(show);
                legend = legend.child(toggle);
            }
            if count > 0 {
                chart.series.retain(visible);
            } else {
                for s in &chart.series {
                    self.ui.expanded.remove(&id(s));
                }
            }
            for (name, value, ink) in [
                (self.lang.pick("Baseline", "基线"), chart.baseline, p.muted),
                (self.lang.pick("Target", "目标"), chart.target, p.warning),
            ] {
                if let Some(v) = value {
                    legend = legend.child(
                        row()
                            .gap_1()
                            .child(div().w(px(14.)).h(px(2.)).bg(ink))
                            .child(label(format!("{name} {}", chart.amount(v)), 12., ink)),
                    );
                }
            }
        }
        if let Some(i) = chart.selected {
            legend = legend.child(
                label(chart.categories[i].clone(), 12., p.info)
                    .font_weight(FontWeight::SEMIBOLD)
                    .px_2()
                    .py_1()
                    .bg(p.info.opacity(0.1))
                    .rounded_md()
                    .debug_selector(|| format!("{key}.selected.{i}")),
            );
        }
        let chart = Rc::new(chart);
        let paint_chart = chart.clone();
        let region = Rc::new(std::cell::Cell::new(None));
        let measured = region.clone();
        let plot = canvas(
            move |bounds, _, _| measured.set(Some(bounds)),
            move |bounds, _, window, cx| {
                let mut pen = Paint { bounds, window, cx };
                if round {
                    paint_chart.round(&mut pen);
                } else {
                    paint_chart.axes(&mut pen);
                }
            },
        )
        .size_full();
        let mut surface = div()
            .id(SharedString::from(key.to_owned()))
            .debug_selector(|| format!("{key}.plot"))
            .relative()
            .overflow_hidden()
            .w_full()
            .h(px(height))
            .on_mouse_move(|_, window, _| window.refresh())
            .on_hover(|_, window, _| window.refresh())
            .child(plot);
        if let Some(binding) = &n.binding
            && !self.locked()
        {
            let rev = self.ui.revision();
            let field = binding.clone();
            let mouse = chart.clone();
            let keyboard = binding.clone();
            surface = surface
                .tab_index(0)
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(self.lang.pick("Select data point", "选择数据点"))
                .focus_visible(|s| s.bg(p.info.opacity(0.08)))
                .on_click(
                    self.cx
                        .listener(move |ui, event: &gpui::ClickEvent, _, cx| {
                            cx.stop_propagation();
                            if ui.locked() || ui.revision() != rev {
                                return;
                            }
                            let index = if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                                mouse.adjacent(false)
                            } else {
                                let Some(bounds) = region.get() else { return };
                                let point = event.position() - bounds.origin;
                                mouse.hit(
                                    bounds.size.width.as_f32(),
                                    bounds.size.height.as_f32(),
                                    point.x.as_f32(),
                                    point.y.as_f32(),
                                )
                            };
                            if let Some(i) = index {
                                ui.select_value(&field, &mouse.ids[i], false, cx);
                            }
                        }),
                )
                .on_key_down(
                    self.cx
                        .listener(move |ui, event: &gpui::KeyDownEvent, _, cx| {
                            if ui.locked() || ui.revision() != rev {
                                return;
                            }
                            let back = match event.keystroke.key.as_str() {
                                "left" | "up" => true,
                                "right" | "down" => false,
                                _ => return,
                            };
                            cx.stop_propagation();
                            if let Some(i) = chart.adjacent(back) {
                                ui.select_value(&keyboard, &chart.ids[i], false, cx);
                            }
                        }),
                );
        }
        col()
            .gap_2()
            .w_full()
            .child(surface)
            .child(legend)
            .into_any_element()
    }
}

impl Chart {
    fn adjacent(&self, back: bool) -> Option<usize> {
        let len = self.ids.len();
        let start = self.selected.unwrap_or(if back { 0 } else { len - 1 });
        (1..=len)
            .map(|step| {
                if back {
                    (start + len - step) % len
                } else {
                    (start + step) % len
                }
            })
            .find(|&i| self.has_point(i))
    }
}
