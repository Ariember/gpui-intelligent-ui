use super::*;
use gpui::{MouseButton, Pixels, Point, anchored, deferred, point};

/// Offsets use fractions of the inner plot, so they survive layout changes.
pub(in crate::native) struct Camera {
    pub(super) stops: Vec<[f64; 2]>,
    pub(super) zoom: f64,
    pub(super) offset: [f64; 2],
    dragging: Option<Point<Pixels>>,
    show_help: bool,
    focus: gpui::FocusHandle,
}

impl Camera {
    pub(super) fn new(stops: Vec<[f64; 2]>, focus: gpui::FocusHandle) -> Self {
        Self {
            stops,
            zoom: 1.,
            offset: [0.; 2],
            dragging: None,
            show_help: false,
            focus,
        }
    }
    pub(super) fn reset(&mut self) {
        self.zoom = 1.;
        self.offset = [0.; 2];
        self.dragging = None;
    }
    fn scale(&mut self, factor: f64) {
        let zoom = (self.zoom * factor).clamp(1., 16.);
        if zoom == 1. {
            self.reset();
            return;
        }
        for offset in &mut self.offset {
            *offset *= zoom / self.zoom;
        }
        self.zoom = zoom;
        self.clamp();
    }
    fn clamp(&mut self) {
        let max = self.zoom / 2.;
        for offset in &mut self.offset {
            *offset = offset.clamp(-max, max);
        }
    }
}

impl Frame<'_, '_> {
    pub(super) fn map_controls(&self, key: &str, expanded: bool) -> AnyElement {
        let p = self.p;
        let lang = self.lang;
        let mut tools = col().absolute().right_2().top_2().gap_1();
        for (name, glyph, title) in [
            (
                "expand",
                if expanded { "minimize-2" } else { "maximize-2" },
                lang.pick("Resize map", "切换地图大小"),
            ),
            ("in", "plus", lang.pick("Zoom in", "放大地图")),
            ("out", "minus", lang.pick("Zoom out", "缩小地图")),
            ("fit", "locate", lang.pick("Fit stops", "显示全部地点")),
        ] {
            let id = key.to_owned();
            tools = tools.child(
                self.clickable(
                    row()
                        .bg(p.canvas)
                        .rounded_md()
                        .size(px(27.))
                        .justify_center()
                        .shadow_sm()
                        .child(icon(glyph, 15., p.ink)),
                    &format!("{key}.{name}"),
                    title,
                    move |ui, window, cx| {
                        let Some(camera) = ui.cameras.get_mut(&id) else {
                            return;
                        };
                        match name {
                            "in" => camera.scale(1.5),
                            "out" => camera.scale(1. / 1.5),
                            "fit" => camera.reset(),
                            _ => {
                                let focus = camera.focus.clone();
                                ui.toggle(&id, cx);
                                window.focus(&focus, cx);
                            }
                        }
                        cx.notify();
                    },
                ),
            );
        }
        tools.into_any_element()
    }

    pub(super) fn map_surface(&self, key: &str, width: f32, height: f32) -> Div {
        let (down, up, out, moved) = (
            key.to_owned(),
            key.to_owned(),
            key.to_owned(),
            key.to_owned(),
        );
        let mut surface = div()
            .relative()
            .w_full()
            .h(px(height))
            .rounded(px(14.))
            .overflow_hidden()
            .p(px(30.))
            .bg(self.p.surface)
            .debug_selector(|| format!("{key}.canvas"));
        if self.locked() {
            return surface;
        }
        surface = surface
            .cursor(gpui::CursorStyle::OpenHand)
            .on_mouse_down(
                MouseButton::Left,
                self.cx
                    .listener(move |ui, ev: &gpui::MouseDownEvent, _, _| {
                        if let Some(cam) = ui.cameras.get_mut(&down) {
                            cam.dragging = Some(ev.position);
                        }
                    }),
            )
            .on_mouse_up(
                MouseButton::Left,
                self.cx.listener(move |ui, _, _, _| {
                    if let Some(cam) = ui.cameras.get_mut(&up) {
                        cam.dragging = None;
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                self.cx.listener(move |ui, _, _, _| {
                    if let Some(cam) = ui.cameras.get_mut(&out) {
                        cam.dragging = None;
                    }
                }),
            )
            .on_mouse_move(
                self.cx
                    .listener(move |ui, ev: &gpui::MouseMoveEvent, _, cx| {
                        let Some(cam) = ui.cameras.get_mut(&moved) else {
                            return;
                        };
                        if ev.pressed_button != Some(MouseButton::Left) {
                            cam.dragging = None;
                            return;
                        }
                        if let Some(last) = cam.dragging {
                            let delta = ev.position - last;
                            cam.offset[0] += (delta.x.as_f32() / (width - 60.).max(1.)) as f64;
                            cam.offset[1] += (delta.y.as_f32() / (height - 60.).max(1.)) as f64;
                            cam.clamp();
                            cam.dragging = Some(ev.position);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }),
            );
        surface
    }

    pub(super) fn map_help(&self, key: &str) -> AnyElement {
        let id = key.to_string();
        let p = self.p;
        let show = self.ui.cameras[key].show_help;
        let mut help = col()
            .absolute()
            .top_2()
            .left_2()
            .right(px(50.))
            .items_start()
            .gap_1();
        help = help.child(
            self.clickable(
                row()
                    .rounded_full()
                    .size(px(26.))
                    .justify_center()
                    .bg(p.canvas)
                    .shadow_sm()
                    .child(icon("info", 16., p.ink)),
                &format!("{key}.info"),
                self.lang.pick("About map", "地图说明"),
                move |ui, _, cx| {
                    if let Some(cam) = ui.cameras.get_mut(&id) {
                        cam.show_help = !cam.show_help;
                        cx.notify();
                    }
                },
            )
            .aria_expanded(show),
        );
        if show {
            help=help.child(label(self.lang.pick("Drag to pan. Use + and − to zoom, or the target to show every stop. Select a pin or place below.","拖动平移，用加减号缩放，点定位按钮显示全部地点。可点选图钉或下方地名。"),12.,p.ink)
                .p_2().rounded_md().bg(p.canvas).max_w(px(286.)).shadow_sm());
        }
        help.into_any_element()
    }

    pub(super) fn map_panel(
        &self,
        key: &str,
        content: Div,
        expanded: bool,
        normal_height: f32,
    ) -> AnyElement {
        let vp = self.window.viewport_size();
        let camera = &self.ui.cameras[key];
        let id = key.to_string();
        let disabled = self.locked();
        let holder = div()
            .id(SharedString::from(format!("{key}.map")))
            .track_focus(&camera.focus)
            .on_key_down(self.cx.listener(move |ui, ev: &gpui::KeyDownEvent, _, cx| {
                if disabled || ui.locked() {
                    return;
                }
                let Some(cam) = ui.cameras.get_mut(&id) else {
                    return;
                };
                match ev.keystroke.key.as_str() {
                    "escape" if cam.show_help => cam.show_help = false,
                    "escape" if expanded => {
                        ui.expanded.remove(&id);
                    }
                    "+" | "=" => cam.scale(1.5),
                    "-" => cam.scale(1. / 1.5),
                    "0" => cam.reset(),
                    "left" => cam.offset[0] += 0.1,
                    "right" => cam.offset[0] -= 0.1,
                    "up" => cam.offset[1] += 0.1,
                    "down" => cam.offset[1] -= 0.1,
                    _ => return,
                }
                cam.clamp();
                cx.stop_propagation();
                cx.notify();
            }));
        if !expanded {
            return holder.child(content).into_any_element();
        }
        let modal = col()
            .w(vp.width)
            .h(vp.height)
            .p_4()
            .bg(self.p.canvas)
            .occlude()
            .id(SharedString::from(format!("{key}.overlay")))
            .role(Role::Dialog)
            .aria_label(self.lang.pick("Expanded map", "展开地图"))
            .overflow_y_scroll()
            .child(content.flex_shrink_0());
        holder
            .w_full()
            .h(px(normal_height))
            .child(
                deferred(anchored().position(point(px(0.), px(0.))).child(modal)).with_priority(2),
            )
            .into_any_element()
    }
}
