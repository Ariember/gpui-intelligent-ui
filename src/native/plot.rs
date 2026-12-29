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
        let dx = mouse.x.as_f32() - x;
        let dy = mouse.y.as_f32() - y;
        let polar = (dy.atan2(dx) + FRAC_PI_2).rem_euclid(TAU) - FRAC_PI_2;
        let inside = (inner..=r).contains(&dx.hypot(dy));
        let mut info = None;
        let mut start = -FRAC_PI_2;
        for (i, name, v) in self.slices() {
            let angle = (v / total) as f32 * TAU;
            let over = inside && (start..start + angle).contains(&polar);
            if over {
                info = Some((name, v));
            }
            let r = if over { r + 3. } else { r };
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
            pen.poly(&points, self.p.chart[i % 6], 0., true);
            start += angle;
        }
        if inner > 20. {
            let sum = compact(total);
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
            let amount = format!("{}   {:.1}%", compact(value), 100. * value / total);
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
        if lo == hi { (0., 1.) } else { limits(lo, hi) }
    }

    fn axes(&self, pen: &mut Paint<'_>) {
        let p = self.p;
        let (left, top) = (49f32, 12f32);
        let (w, h) = (pen.width() - left - 12., pen.height() - top - 27.);
        if w < 8. || h < 8. {
            return;
        }
        let (min, max) = self.y_range();
        if !min.is_finite() || !max.is_finite() || max <= min {
            return;
        }
        let y = |v: f64| top + h * (1. - ((v - min) / (max - min)) as f32);
        for i in 0..=4 {
            let value = min + (max - min) * i as f64 / 4.;
            let yy = y(value);
            pen.rect(left, yy, w, 1., 0., p.border.opacity(0.8));
            pen.text(
                &compact(value),
                (left - 8., yy),
                11.,
                p.faint,
                1.,
                FontWeight::NORMAL,
            );
        }
        let count = self.categories.len();
        let band = w / count as f32;
        let scatter = self.kind == "scatter";
        let bar = self.kind == "bar";
        let x_range = limits(
            self.x.iter().copied().reduce(f64::min).unwrap_or(0.),
            self.x.iter().copied().reduce(f64::max).unwrap_or(1.),
        );
        let x = |i: usize| {
            if scatter {
                left + w * ((self.x[i] - x_range.0) / (x_range.1 - x_range.0)) as f32
            } else if bar || count == 1 {
                left + band * (i as f32 + 0.5)
            } else {
                left + w * i as f32 / (count - 1) as f32
            }
        };
        let labels = (w / 66.).floor().max(2.) as usize;
        if scatter {
            for i in 0..=labels {
                let t = i as f64 / labels as f64;
                let v = x_range.0 + (x_range.1 - x_range.0) * t;
                pen.text(
                    &compact(v),
                    (left + w * t as f32, top + h + 16.),
                    11.,
                    p.muted,
                    t as f32,
                    FontWeight::NORMAL,
                );
            }
        } else {
            let step = count.div_ceil(labels).max(1);
            for i in (0..count).step_by(step) {
                let anchor = if bar {
                    0.5
                } else if i == 0 {
                    0.
                } else if i + 1 == count {
                    1.
                } else {
                    0.5
                };
                let s = shorten(
                    &self.categories[i],
                    (w / labels.min(count) as f32 / 6.5).max(3.) as usize,
                );
                pen.text(
                    &s,
                    (x(i), top + h + 16.),
                    11.,
                    p.muted,
                    anchor,
                    FontWeight::NORMAL,
                );
            }
        }
        let mut pos = vec![0.; count];
        let mut neg = pos.clone();
        for (j, series) in self.series.iter().enumerate() {
            let c = p.chart[series.slot % 6];
            let mut path = Vec::new();
            let mut floor = Vec::new();
            for (i, item) in series.values.iter().enumerate() {
                let Some(value) = *item else {
                    continue;
                };
                let stack = if value >= 0. {
                    &mut pos[i]
                } else {
                    &mut neg[i]
                };
                let start = if self.stacked { *stack } else { 0. };
                *stack += value;
                let (xx, yy) = (x(i), y(value + start));
                if !xx.is_finite() || !yy.is_finite() {
                    continue;
                }
                if bar {
                    let group = (band * 0.72).min(92.);
                    let columns = if self.stacked { 1 } else { self.series.len() };
                    let col = if self.stacked { 0 } else { j };
                    let width = group / columns as f32;
                    let low = y(start);
                    pen.rect(
                        xx - group / 2. + width * col as f32,
                        yy.min(low),
                        (width - 1.).max(0.6),
                        (low - yy).abs(),
                        3.,
                        c,
                    );
                } else if scatter {
                    pen.dot(xx, yy, 4.5, c.opacity(0.85));
                } else {
                    path.push((xx, yy));
                    floor.push((xx, y(start)));
                }
            }
            if self.kind == "area" {
                let mut fill = path.clone();
                fill.extend(floor.into_iter().rev());
                pen.poly(
                    &fill,
                    c.opacity(if self.stacked { 0.45 } else { 0.17 }),
                    0.,
                    true,
                );
            }
            pen.poly(&path, c, 2.3, false);
            if count <= 16 {
                for (x, y) in path {
                    pen.dot(x, y, 3., c);
                }
            }
        }
        let mouse = pen.window.mouse_position() - pen.bounds.origin;
        if !(left..=left + w).contains(&mouse.x.as_f32())
            || !(top..=top + h).contains(&mouse.y.as_f32())
        {
            return;
        }
        let distance = |i: usize| {
            let dx = (x(i) - mouse.x.as_f32()).abs();
            if scatter {
                self.series
                    .iter()
                    .filter_map(|s| s.values[i])
                    .map(|v| dx.hypot(y(v) - mouse.y.as_f32()))
                    .fold(f32::INFINITY, f32::min)
            } else {
                dx
            }
        };
        let nearest = (0..count)
            .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
            .unwrap_or(0);
        let xx = x(nearest);
        if !xx.is_finite() {
            return;
        }
        pen.rect(xx, top, 1., h, 0., p.muted.opacity(0.6));
        let box_w = 166f32.min(w + left - 4.);
        let box_h = 30. + self.series.len().min(6) as f32 * 18.;
        let bx = if xx + box_w + 8. < pen.width() {
            xx + 8.
        } else {
            (xx - box_w - 8.).max(2.)
        };
        pen.rect(bx, top, box_w, box_h, 8., p.ink.opacity(0.94));
        pen.text(
            &shorten(&self.categories[nearest], 20),
            (bx + 10., top + 14.),
            12.,
            p.canvas,
            0.,
            FontWeight::SEMIBOLD,
        );
        for (j, s) in self.series.iter().take(6).enumerate() {
            let y = top + 33. + j as f32 * 18.;
            pen.dot(bx + 12., y, 3., p.chart[s.slot % 6]);
            pen.text(
                &shorten(&s.name, 12),
                (bx + 21., y),
                11.,
                p.canvas,
                0.,
                FontWeight::NORMAL,
            );
            pen.text(
                &s.values[nearest].map(compact).unwrap_or_else(|| "—".into()),
                (bx + box_w - 9., y),
                11.,
                p.canvas,
                1.,
                FontWeight::SEMIBOLD,
            );
        }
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
                    compact(value)
                };
                legend = legend.child(entry(i, format!("{title}  {amount}"), true));
            }
        } else {
            let id = |s: &Series| format!("{key}.hide.{}", s.name);
            let visible = |s: &Series| !self.ui.expanded.contains(&id(s));
            let count = chart.series.iter().filter(|s| visible(s)).count();
            for series in &chart.series {
                let show = visible(series) || count == 0;
                let tag = entry(series.slot, series.name.clone(), show);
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
        }
        let plot = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let mut pen = Paint { bounds, window, cx };
                if round {
                    chart.round(&mut pen);
                } else {
                    chart.axes(&mut pen);
                }
            },
        )
        .size_full();
        col()
            .gap_2()
            .w_full()
            .child(
                div()
                    .id(SharedString::from(key.to_owned()))
                    .relative()
                    .overflow_hidden()
                    .w_full()
                    .h(px(height))
                    .on_mouse_move(|_, window, _| window.refresh())
                    .on_hover(|_, window, _| window.refresh())
                    .child(plot),
            )
            .child(legend)
            .into_any_element()
    }
}
