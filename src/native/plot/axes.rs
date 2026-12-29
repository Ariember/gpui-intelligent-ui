use super::*;

/// Shared by paint, hover and click. Coordinates are local logical pixels.
struct Axes {
    left: f32,
    top: f32,
    w: f32,
    h: f32,
    range: (f64, f64),
    x_range: (f64, f64),
    positions: Vec<f32>,
    band: f32,
    horizontal: bool,
}

impl Axes {
    fn new(chart: &Chart, width: f32, height: f32) -> Option<Self> {
        let horizontal = chart.kind == "horizontalBar";
        let left = if horizontal {
            (width * 0.23).clamp(40., 112.)
        } else {
            49.
        };
        let top = if chart.kind == "scatter" { 16. } else { 12. };
        let w = width - left - 16.;
        let h = height - top - 28.;
        let range = chart.y_range();
        if w < 8. || h < 8. || range.1 <= range.0 || !(range.1 - range.0).is_finite() {
            return None;
        }
        let x_range = limits(
            chart.x.iter().copied().reduce(f64::min)?,
            chart.x.iter().copied().reduce(f64::max)?,
        );
        let count = chart.categories.len();
        let band = if horizontal { h } else { w } / count as f32;
        let positions = (0..count)
            .map(|i| {
                if horizontal {
                    top + band * (i as f32 + 0.5)
                } else if chart.kind == "scatter" {
                    left + w * ((chart.x[i] - x_range.0) / (x_range.1 - x_range.0)) as f32
                } else if chart.kind == "bar" || count == 1 {
                    left + band * (i as f32 + 0.5)
                } else {
                    left + w * i as f32 / (count - 1) as f32
                }
            })
            .collect();
        Some(Self {
            left,
            top,
            w,
            h,
            range,
            x_range,
            positions,
            band,
            horizontal,
        })
    }

    fn value(&self, v: f64) -> f32 {
        let ratio = ((v - self.range.0) / (self.range.1 - self.range.0)) as f32;
        if self.horizontal {
            self.left + self.w * ratio
        } else {
            self.top + self.h * (1. - ratio)
        }
    }

    fn nearest(&self, chart: &Chart, x: f32, y: f32) -> Option<usize> {
        if !(self.left..=self.left + self.w).contains(&x)
            || !(self.top..=self.top + self.h).contains(&y)
        {
            return None;
        }
        let distance = |i: usize| {
            let dx = (self.positions[i] - x).abs();
            if self.horizontal {
                (self.positions[i] - y).abs()
            } else if chart.kind == "scatter" {
                chart
                    .series
                    .iter()
                    .filter_map(|s| s.values[i])
                    .map(|v| dx.hypot(self.value(v) - y))
                    .fold(f32::INFINITY, f32::min)
            } else {
                dx
            }
        };
        (0..self.positions.len()).min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
    }

    fn grid(&self, chart: &Chart, pen: &mut Paint<'_>) {
        let p = chart.p;
        let (left, top, w, h) = (self.left, self.top, self.w, self.h);
        let ticks = if self.horizontal && w < 290. { 2 } else { 4 };
        for i in 0..=ticks {
            let t = i as f64 / ticks as f64;
            let v = self.range.0 + (self.range.1 - self.range.0) * t;
            let pos = self.value(v);
            if self.horizontal {
                pen.rect(pos, top, 1., h, 0., p.border.opacity(0.8));
                pen.text(
                    &compact(v),
                    (pos, top + h + 15.),
                    11.,
                    p.muted,
                    t as f32,
                    FontWeight::NORMAL,
                );
            } else {
                pen.rect(left, pos, w, 1., 0., p.border.opacity(0.8));
                pen.text(
                    &compact(v),
                    (left - 8., pos),
                    11.,
                    p.muted,
                    1.,
                    FontWeight::NORMAL,
                );
            }
        }
        let count = self.positions.len();
        let labels = (if self.horizontal { h / 21. } else { w / 68. })
            .floor()
            .max(2.) as usize;
        if chart.kind == "scatter" {
            for i in 0..=labels {
                let t = i as f64 / labels as f64;
                let v = self.x_range.0 + (self.x_range.1 - self.x_range.0) * t;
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
            for i in (0..count).step_by(count.div_ceil(labels).max(1)) {
                let pos = self.positions[i];
                let (point, anchor, space) = if self.horizontal {
                    ((left - 8., pos), 1., left - 12.)
                } else {
                    let anchor = if chart.kind == "bar" || count == 1 {
                        0.5
                    } else if i == 0 {
                        0.
                    } else if i + 1 == count {
                        1.
                    } else {
                        0.5
                    };
                    ((pos, top + h + 16.), anchor, w / labels.min(count) as f32)
                };
                let text = shorten(&chart.categories[i], (space / 7.).max(3.) as usize);
                let (ink, weight) = if chart.marked(i) {
                    (p.info, FontWeight::SEMIBOLD)
                } else {
                    (p.muted, FontWeight::NORMAL)
                };
                pen.text(&text, point, 11., ink, anchor, weight);
            }
        }
    }

    fn guides(&self, chart: &Chart, pen: &mut Paint<'_>) {
        for (guide, color, dashed) in [
            (chart.baseline, chart.p.muted, false),
            (chart.target, chart.p.warning, true),
        ] {
            let Some(v) = guide else { continue };
            let pos = self.value(v);
            let length = if self.horizontal { self.h } else { self.w };
            let mut offset = 0.;
            while offset < length {
                let segment = if dashed {
                    (length - offset).min(6.)
                } else {
                    length
                };
                if self.horizontal {
                    pen.rect(pos, self.top + offset, 1.5, segment, 0., color);
                } else {
                    pen.rect(self.left + offset, pos, segment, 1.5, 0., color);
                }
                offset += segment + 4.;
            }
        }
    }
}

impl Chart {
    pub(super) fn hit(&self, width: f32, height: f32, x: f32, y: f32) -> Option<usize> {
        if self.is_round() {
            return self.slice_at(width, height, x, y);
        }
        Axes::new(self, width, height)?
            .nearest(self, x, y)
            .filter(|&i| self.has_point(i))
    }

    pub(super) fn has_point(&self, i: usize) -> bool {
        if self.is_round() {
            self.series[0].values[i].is_some_and(|x| x > 0.)
        } else {
            self.series.iter().any(|s| s.values[i].is_some())
        }
    }

    pub(super) fn axes(&self, pen: &mut Paint<'_>) {
        let Some(a) = Axes::new(self, pen.width(), pen.height()) else {
            return;
        };
        let p = self.p;
        let count = self.categories.len();
        a.grid(self, pen);
        let mut positive = vec![0.; count];
        let mut negative = vec![0.; count];
        for (j, s) in self.series.iter().enumerate() {
            let c = p.chart[s.slot % 6];
            let mut path = Vec::new();
            let mut floor = Vec::new();
            for (i, item) in s.values.iter().enumerate() {
                let Some(value) = *item else {
                    self.draw_run(pen, &path, &floor, c);
                    path.clear();
                    floor.clear();
                    continue;
                };
                let base = if value >= 0. {
                    &mut positive[i]
                } else {
                    &mut negative[i]
                };
                let start = if self.stacked { *base } else { 0. };
                *base += value;
                let (x, y) = (a.positions[i], a.value(start + value));
                if !x.is_finite() || !y.is_finite() {
                    continue;
                }
                let marked = self.marked(i);
                if self.kind == "bar" || a.horizontal {
                    let group = (a.band * 0.68).min(76.);
                    let cols = if self.stacked { 1 } else { self.series.len() };
                    let slot = if self.stacked { 0 } else { j };
                    let stride = group / cols as f32;
                    let edge = x - group / 2. + stride * slot as f32;
                    let low = a.value(start);
                    let size = (stride - 1.).max(0.6);
                    let length = (low - y).abs();
                    let color = if self.highlight == Some(i) && self.series.len() == 1 {
                        p.purple
                    } else if self.selected.is_some() && !marked {
                        c.opacity(0.42)
                    } else {
                        c
                    };
                    let radius = if self.stacked { 0. } else { 3. };
                    if a.horizontal {
                        pen.rect(y.min(low), edge, length, size, radius, color);
                    } else {
                        pen.rect(edge, y.min(low), size, length, radius, color);
                    }
                } else if self.kind == "scatter" {
                    let radius = self.radii[i];
                    if marked {
                        pen.dot(x, y, radius + 3., p.ink);
                        pen.dot(x, y, radius + 1.5, p.canvas);
                    }
                    pen.dot(x, y, radius, c.opacity(if marked { 1. } else { 0.78 }));
                } else {
                    path.push((x, y));
                    floor.push((x, a.value(start)));
                }
            }
            self.draw_run(pen, &path, &floor, c);
            if matches!(self.kind.as_str(), "line" | "area") {
                for i in [self.selected, self.highlight].into_iter().flatten() {
                    if let Some(v) = s.values[i] {
                        let y = a.value(if self.stacked {
                            if v >= 0. { positive[i] } else { negative[i] }
                        } else {
                            v
                        });
                        let x = a.positions[i];
                        pen.dot(x, y, 6., p.canvas);
                        pen.dot(
                            x,
                            y,
                            4.3,
                            if self.highlight == Some(i) {
                                p.purple
                            } else {
                                c
                            },
                        );
                    }
                }
            }
        }
        a.guides(self, pen);
        let mouse = pen.window.mouse_position() - pen.bounds.origin;
        let Some(i) = a.nearest(self, mouse.x.as_f32(), mouse.y.as_f32()) else {
            return;
        };
        let pos = a.positions[i];
        if a.horizontal {
            pen.rect(a.left, pos, a.w, 1., 0., p.muted.opacity(0.45));
        } else {
            pen.rect(pos, a.top, 1., a.h, 0., p.muted.opacity(0.45));
        }
        self.tooltip(pen, i, mouse.x.as_f32(), mouse.y.as_f32());
    }

    // A missing observation ends both the outline and the filled polygon.
    fn draw_run(
        &self,
        pen: &mut Paint<'_>,
        path: &[(f32, f32)],
        floor: &[(f32, f32)],
        color: Hsla,
    ) {
        if path.is_empty() {
            return;
        }
        if self.kind == "area" && path.len() > 1 {
            let points = path
                .iter()
                .chain(floor.iter().rev())
                .copied()
                .collect::<Vec<_>>();
            pen.poly(
                &points,
                color.opacity(if self.stacked { 0.4 } else { 0.14 }),
                0.,
                true,
            );
        }
        pen.poly(path, color, 2.2, false);
        if self.categories.len() <= 16 || path.len() == 1 {
            for &(x, y) in path {
                pen.dot(x, y, 3., color);
            }
        }
    }

    fn tooltip(&self, pen: &mut Paint<'_>, i: usize, mx: f32, my: f32) {
        let p = self.p;
        let w = 192f32.min(pen.width() - 4.);
        let h = 28. + self.series.len().min(6) as f32 * 18.;
        let x = if mx + w + 10. < pen.width() {
            mx + 8.
        } else {
            (mx - w - 8.).max(2.)
        };
        let top = (my - h * 0.5).clamp(2., (pen.height() - h - 2.).max(2.));
        pen.rect(x, top, w, h, 8., p.ink.opacity(0.95));
        pen.text(
            &shorten(&self.categories[i], 20),
            (x + 10., top + 14.),
            12.,
            p.canvas,
            0.,
            FontWeight::SEMIBOLD,
        );
        for (j, s) in self.series.iter().take(6).enumerate() {
            let y = top + 33. + j as f32 * 18.;
            pen.dot(x + 12., y, 3., p.chart[s.slot % 6]);
            pen.text(
                &shorten(&s.name, 10),
                (x + 21., y),
                11.,
                p.canvas,
                0.,
                FontWeight::NORMAL,
            );
            let text = s.values[i]
                .map(|v| self.amount(v))
                .unwrap_or_else(|| "—".into());
            pen.text(
                &shorten(&text, 14),
                (x + w - 9., y),
                11.,
                p.canvas,
                1.,
                FontWeight::SEMIBOLD,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chart(src: &str) -> Chart {
        let doc = Runtime::parse(src).unwrap().render().unwrap();
        Chart::parse(&doc.root, Palette::dark()).unwrap()
    }

    #[test]
    fn stacked_signed_totals_guides_and_orientation_use_the_same_extent() {
        let mut c = chart(
            r#"root=Chart("horizontalBar",[{k:"a",a:4,b:7,c:-4},{k:"b",a:-3,b:-6,c:4}],"k",["a","b","c"],null,true,200,{unit:"ms",target:24,baseline:-11,highlight:"b"},$id)
$id="a""#,
        );
        let (min, max) = c.y_range();
        assert!(min <= -11. && max >= 24.);
        assert_eq!(c.amount(8.), "8ms");
        assert_eq!(c.highlight, Some(1));
        assert_eq!(c.selected, Some(0));
        assert_eq!(c.hit(410., 200., 200., 40.), Some(0));
        assert_eq!(c.hit(410., 200., 200., 130.), Some(1));
        c.target = None;
        c.baseline = None;
        let (min, max) = c.y_range();
        assert!(min <= -9. && max >= 11.);
    }

    #[test]
    fn missing_points_are_skipped_by_keyboard_and_mouse_and_size_is_not_a_series() {
        let c = chart(
            r#"root=Chart("line",[{k:"a",v:2},{k:"b",v:null},{k:"c",v:8}],"k",["v"],null,false,180,{},$id)
$id="a""#,
        );
        assert_eq!(c.hit(465., 200., 249., 80.), None);
        assert_eq!(c.adjacent(false), Some(2));
        let c = chart(
            r#"root=Chart("scatter",[{x:1,v:10,s:4},{x:2,v:6,s:16}],"x",null,null,false,220,{sizeKey:"s"})"#,
        );
        assert_eq!(c.series.len(), 1);
        assert!(c.radii[1] > c.radii[0]);
        let ring = chart(r#"root=Chart("donut",[{k:"a",v:1},{k:"b",v:1}],"k",["v"])"#);
        assert_eq!(ring.hit(300., 200., 150., 100.), None);
        assert_eq!(ring.hit(300., 200., 230., 100.), Some(0));
        assert_eq!(ring.hit(300., 200., 70., 100.), Some(1));
    }
}
