//! A shared floating surface for disclosures, selects and date pickers.
//! Anchor to the measured trigger, even inside a scrolled, variable-height row.
use super::*;
use gpui::{Anchor, Bounds, Pixels, anchored, canvas, deferred, point};
use std::cell::Cell;

impl Frame<'_, '_> {
    pub(super) fn popup(
        &mut self,
        key: &str,
        trigger: Div,
        content: Option<AnyElement>,
        width: Option<f32>,
    ) -> AnyElement {
        let state = self.window.use_keyed_state(
            SharedString::from(format!("{key}.anchor")),
            self.cx,
            |_, _| Rc::new(Cell::new(Bounds::<Pixels>::default())),
        );
        let bounds = state.read(self.cx).clone();
        let anchor = bounds.get();
        let open = content.is_some();
        let weak = self.cx.weak_entity();
        let probe = canvas(
            move |b, window, _| {
                let previous = bounds.replace(b);
                if open && previous != b {
                    window.on_next_frame(move |_, cx| {
                        if let Some(view) = weak.upgrade() {
                            view.update(cx, |_, cx| cx.notify());
                        }
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let trigger = trigger.relative().child(probe);
        let Some(content) = content else {
            return trigger.into_any_element();
        };
        let vp = self.window.viewport_size();
        let w = width
            .unwrap_or_else(|| anchor.size.width.as_f32())
            .max(148.)
            .min((vp.width.as_f32() - 16.).max(1.));
        let dismiss = key.to_string();
        let escape = key.to_string();
        let surface = div()
            .id(SharedString::from(format!("{key}.panel")))
            .debug_selector(|| format!("{key}.panel"))
            .occlude()
            .shadow_md()
            .rounded(px(10.))
            .border_1()
            .border_color(self.p.border)
            .max_h((vp.height - px(20.)).max(px(48.)))
            .overflow_y_scroll()
            .w(px(w))
            .bg(self.p.canvas)
            .on_mouse_down_out(
                self.cx
                    .listener(move |ui, ev: &gpui::MouseDownEvent, _, cx| {
                        if !anchor.contains(&ev.position) && ui.expanded.remove(&dismiss) {
                            cx.notify();
                        }
                    }),
            )
            .child(content);
        let overlay = anchored()
            .anchor(Anchor::TopLeft)
            .attach(anchor, Anchor::BottomLeft)
            .offset(point(px(0.), px(5.)))
            .snap_to_window_with_margin(px(8.))
            .child(surface);
        trigger
            .on_key_down(
                self.cx
                    .listener(move |ui, event: &gpui::KeyDownEvent, _, cx| {
                        if event.keystroke.key == "escape" && ui.expanded.remove(&escape) {
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }),
            )
            .child(deferred(overlay).with_priority(3))
            .into_any_element()
    }
}
