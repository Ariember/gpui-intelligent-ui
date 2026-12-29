mod camera;
mod geography;
use super::*;
pub(in crate::native) use camera::Camera;
pub(in crate::native) use geography::MapReply;
use geography::Projection;
pub use geography::{MapData, MapRequest};
use gpui::relative;

#[derive(Clone)]
struct Pin {
    index: usize,
    title: String,
    category: String,
    icon: String,
    location: [f64; 2],
}

fn markers(n: &Node) -> Vec<Pin> {
    let mut pins = Vec::new();
    for (index, marker) in n.nodes(0).enumerate() {
        if marker.kind != C::MapMarker {
            continue;
        }
        let (Some(lat), Some(lon)) = (marker.value(1).as_f64(), marker.value(2).as_f64()) else {
            continue;
        };
        if lat.abs() > 90. || lon.abs() > 180. {
            continue;
        }
        pins.push(Pin {
            index,
            title: marker.text(0),
            category: marker.text(3),
            icon: marker.text(4),
            location: [lon, lat],
        });
    }
    pins
}

impl Frame<'_, '_> {
    pub(in crate::native) fn map(&mut self, n: &Node, key: &str) -> AnyElement {
        let p = self.p;
        let lang = self.lang;
        let mut pins = markers(n);
        if pins.is_empty() || pins.len() > 256 {
            return label(
                lang.pick(
                    "Map needs 1–256 valid locations",
                    "地图需要 1–256 个有效地点",
                ),
                13.,
                p.warning,
            )
            .into_any_element();
        }
        let filter_key = format!("{key}.category");
        let filter = self
            .ui
            .selection
            .get(&filter_key)
            .cloned()
            .unwrap_or_default();
        let mut categories = vec![String::new()];
        for pin in &pins {
            if !categories.contains(&pin.category) {
                categories.push(pin.category.clone());
            }
        }
        let mut base = col().gap_2();
        if categories.len() > 2 {
            let mut filters = row().gap_1().flex_wrap();
            for (i, category) in categories.into_iter().enumerate() {
                let title = if i == 0 {
                    lang.pick("All", "全部").to_owned()
                } else {
                    category.clone()
                };
                let active = category == filter;
                let chip = label(title.clone(), 12., if active { p.canvas } else { p.ink })
                    .rounded_full()
                    .py_1()
                    .px_3()
                    .bg(if active { p.ink } else { p.surface });
                let filter_key = filter_key.clone();
                filters = filters.child(
                    self.clickable(
                        chip,
                        &format!("{key}.filter.{i}"),
                        &title,
                        move |this, _, cx| {
                            this.selection.insert(filter_key.clone(), category.clone());
                            cx.notify();
                        },
                    )
                    .aria_selected(active),
                );
            }
            base = base.child(filters);
        }
        if !filter.is_empty() && pins.iter().any(|v| v.category == filter) {
            pins.retain(|v| v.category == filter);
        }
        let selected = n
            .value(2)
            .as_str()
            .or_else(|| self.ui.selection.get(key).map(String::as_str))
            .unwrap_or("")
            .to_owned();
        let expanded = self.ui.expanded.contains(key);
        let normal_height = n.number(3, 285.).clamp(160., 680.) as f32;
        let vp = self.window.viewport_size();
        let height = if expanded {
            (vp.height.as_f32() - 174.).max(165.)
        } else {
            normal_height
        };
        let (measured, probe) = self.measured(key);
        let width = if expanded {
            (vp.width.as_f32() - 32.).max(60.)
        } else {
            measured
        };
        let stops: Vec<_> = pins.iter().map(|pin| pin.location).collect();
        let route = n.bool(1) && stops.len() > 1;
        let request = MapRequest {
            locations: stops.clone(),
            route,
        };
        let response = self.map_reply(request.clone());
        let data = match &response {
            MapReply::Ready(data) => Some(data.clone()),
            MapReply::Failed(message) => {
                let title = lang.pick("Retry", "重试");
                base = base.child(
                    row()
                        .gap_2()
                        .child(label(message.clone(), 12., p.warning).flex_1())
                        .child(self.clickable(
                            label(title, 12., p.info),
                            &format!("{key}.retry"),
                            title,
                            move |ui, _, cx| {
                                ui.maps.retain(|(req, _)| req != &request);
                                ui.retain_services();
                                cx.notify();
                            },
                        )),
                );
                None
            }
            MapReply::Loading => {
                base = base.child(label(
                    lang.pick("Loading map…", "正在加载底图…"),
                    12.,
                    p.muted,
                ));
                None
            }
            MapReply::Disabled => None,
        };
        let credit = data.as_ref().and_then(|m| m.attribution.clone());
        if let Some(message) = data.as_ref().and_then(|m| m.notice.clone()) {
            base = base.child(label(message, 12., p.warning));
        }
        let path = data
            .as_ref()
            .filter(|_| route)
            .map_or(&[][..], |data| data.route.as_slice());
        let routable = !path.is_empty();
        self.active_cameras.insert(key.to_owned());
        let cam = self
            .ui
            .cameras
            .entry(key.into())
            .or_insert_with(|| Camera::new(stops.clone(), self.cx.focus_handle()));
        if cam.stops != stops {
            cam.stops = stops.clone();
            cam.reset();
        }
        let projection = Projection::fit(&stops, path, width - 60., height - 60.).adjusted(cam);
        let points = stops.iter().map(|&s| projection.position(s));
        let line = if routable {
            path.to_vec()
        } else {
            stops.clone()
        };
        let background = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let mut pen = Paint { bounds, window, cx };
                let (w, h) = (pen.width(), pen.height());
                if let Some(ref layer) = data
                    && layer.has_base()
                {
                    layer.paint(&mut pen, projection, p);
                } else {
                    for i in 1..=(w / 32.) as usize {
                        for j in 1..=(h / 32.) as usize {
                            pen.dot(i as f32 * 32., j as f32 * 32., 1., p.faint.opacity(0.3));
                        }
                    }
                }
                if route {
                    let path = line
                        .iter()
                        .map(|&pos| projection.pixel(pos, w, h))
                        .collect::<Vec<_>>();
                    pen.poly(&path, p.canvas, 6., false);
                    pen.poly(&path, p.chart[0], 3., false);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let mut plot = div().relative().size_full();
        let mut places = row().flex_wrap().gap(px(7.));
        for (pin, (x, y)) in pins.iter().zip(points) {
            let active = pin.title == selected;
            let number = pin.index + 1;
            let id = key.to_owned();
            let binding = n.binding.clone();
            let title = pin.title.clone();
            let choose =
                move |this: &mut IntelligentUi, _: &mut Window, cx: &mut Context<IntelligentUi>| {
                    if let Some(key) = &binding {
                        this.change(key, Value::String(title.clone()), cx);
                    } else {
                        this.selection.insert(id.clone(), title.clone());
                        cx.notify();
                    }
                };
            let marker = if pin.icon.is_empty() {
                number.to_string()
            } else {
                pin.icon.clone()
            };
            let size = if active { 34. } else { 29. };
            let mark = row()
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .ml(px(-size / 2.))
                .mt(px(-size / 2.))
                .size(px(size))
                .border_2()
                .border_color(p.canvas)
                .shadow_sm()
                .rounded_full()
                .justify_center()
                .bg(if active { p.ink } else { p.chart[0] })
                .child(
                    label(marker, 13., if active { p.canvas } else { gpui::white() })
                        .font_weight(FontWeight::SEMIBOLD),
                );
            plot = plot.child(
                self.clickable(
                    mark,
                    &format!("{key}.pin.{number}"),
                    &pin.title,
                    choose.clone(),
                )
                .aria_selected(active),
            );
            let tag = label(
                format!("{number}  {}", pin.title),
                12.,
                if active { p.info } else { p.muted },
            )
            .px_2()
            .py_1()
            .rounded_md()
            .when(active, |el| el.bg(p.info.opacity(0.1)));
            places = places.child(
                self.clickable(tag, &format!("{key}.place.{number}"), &pin.title, choose)
                    .aria_selected(active),
            );
        }
        let controls = self.map_controls(key, expanded);
        let caption = if routable {
            lang.pick("Road geometry", "道路路径")
        } else if route {
            lang.pick(
                "Straight connections · not road directions",
                "直线连接示意，不提供道路导航",
            )
        } else {
            lang.pick("Location overview", "地点分布示意")
        };
        let caption = match credit {
            Some(credit) => format!("{caption} · {credit}"),
            None => caption.into(),
        };
        let surface = self
            .map_surface(key, width, height)
            .child(background)
            .when(!expanded, |e| e.child(probe))
            .child(plot)
            .child(
                label(caption, 11., p.muted)
                    .absolute()
                    .left_3()
                    .right_3()
                    .bottom_1()
                    .line_clamp(2)
                    .px_1()
                    .rounded_sm()
                    .bg(p.canvas.opacity(0.9)),
            )
            .child(self.map_help(key))
            .child(controls);
        self.map_panel(
            key,
            base.child(surface).child(places),
            expanded,
            normal_height,
        )
    }
}
