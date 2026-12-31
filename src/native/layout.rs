use super::*;
use gpui::{StyleRefinement, canvas, relative};
use gpui_component::carousel::{Carousel, CarouselContent, CarouselItem, CarouselState};

fn align(base: Div, side: &str, horizontal: bool) -> Div {
    match side {
        "start" => base.items_start(),
        "center" => base.items_center(),
        "end" => base.items_end(),
        "stretch" => base.items_stretch(),
        _ if horizontal => base.items_center(),
        _ => base.items_stretch(),
    }
}

fn justify(base: Div, how: &str) -> Div {
    match how {
        "center" => base.justify_center(),
        "end" => base.justify_end(),
        "between" => base.justify_between(),
        _ => base.justify_start(),
    }
}

impl Frame<'_, '_> {
    pub(super) fn inset_color(&self) -> Hsla {
        if self.card_background == Some(self.p.surface) {
            self.p.canvas
        } else {
            self.p.surface
        }
    }

    // Cards and metrics share one outline. Inside it, separate groups with
    // alternating theme surfaces so a group stays visible even on a soft card.
    pub(super) fn panel(&self, key: &str, variant: &str, padding: &Value) -> (Div, Hsla) {
        let p = self.p;
        let (background, outline) = match (variant, self.card_background) {
            ("soft", _) => (p.surface, false),
            ("outline", _) | (_, None) => (p.canvas, true),
            (_, Some(bg)) if key == "root" => return (col().p(spacing(padding, 0.)), bg),
            _ => (self.inset_color(), false),
        };
        let inset = self.card_background.is_some();
        let panel = col()
            .rounded(px(if inset { 10. } else { 12. }))
            .p(spacing(padding, if inset { 12. } else { 16. }))
            .bg(background)
            .when(outline, |el| el.border_1().border_color(p.border));
        (panel, background)
    }

    // Observe the actual answer width, including when the workbench's side
    // panels change without resizing the window.
    pub(super) fn measured(&self, key: &str) -> (f32, AnyElement) {
        let weak = self.cx.weak_entity();
        let previous = self.ui.widths.get(key).copied();
        let id = key.to_owned();
        let probe = canvas(
            move |bounds, window, _| {
                let width = bounds.size.width.as_f32();
                if width > 0. && previous.is_none_or(|n| (n - width).abs() > 0.5) {
                    window.on_next_frame(move |_, cx| {
                        if let Some(view) = weak.upgrade() {
                            view.update(cx, |this, cx| {
                                this.widths.insert(id, width);
                                cx.notify();
                            });
                        }
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(1.))
        .into_any_element();
        (
            previous.unwrap_or(self.window.viewport_size().width.as_f32().min(720.)),
            probe,
        )
    }

    pub(super) fn layout(&mut self, n: &Node, key: &str) -> AnyElement {
        let p = self.p;
        match n.kind {
            C::Divider => {
                return div()
                    .w_full()
                    .h(px(1.))
                    .flex_shrink_0()
                    .bg(p.border)
                    .into_any_element();
            }
            C::Spacer => return div().flex_1().min_w_0().into_any_element(),
            C::Card => {
                let (panel, background) = self.panel(key, n.string(1), n.value(3));
                let parent = self.card_background.replace(background);
                let children = self.content(n.arg(0), key);
                self.card_background = parent;
                return panel
                    .gap(spacing(n.value(2), 12.))
                    .children(children)
                    .into_any_element();
            }
            C::Popover | C::Flashcard => {
                let expanded = self.ui.expanded.contains(key);
                let flash = n.kind == C::Flashcard;
                let side = usize::from(flash && expanded);
                let content = self.content(n.arg(side), &format!("{key}.trigger"));
                let id = key.to_owned();
                let title = if flash {
                    self.lang.pick("Flip card", "翻转卡片")
                } else {
                    self.lang.pick("Details", "详情")
                };
                let base = if flash {
                    col()
                        .p(px(16.))
                        .gap(px(12.))
                        .min_h(px(140.))
                        .items_center()
                        .justify_center()
                        .text_center()
                        .when(self.card_background.is_none(), |v| {
                            v.border_1().border_color(p.border)
                        })
                        .rounded(px(12.))
                        .bg(if expanded {
                            p.info.opacity(0.08)
                        } else if self.card_background.is_some() {
                            self.inset_color()
                        } else {
                            p.canvas
                        })
                        .children(content)
                        .child(label(
                            if !expanded && !n.string(2).is_empty() {
                                n.string(2).to_owned()
                            } else {
                                title.to_owned()
                            },
                            12.,
                            p.muted,
                        ))
                } else {
                    row()
                        .gap_1()
                        .text_color(p.info)
                        .children(content)
                        .child(icon(
                            if expanded {
                                "chevron-up"
                            } else {
                                "chevron-down"
                            },
                            13.,
                            p.muted,
                        ))
                };
                let trigger = self.clickable(
                    base,
                    &format!("{key}.trigger-btn"),
                    title,
                    move |this, _, cx| this.toggle(&id, cx),
                );
                if flash {
                    return trigger.into_any_element();
                }
                let body = if expanded {
                    Some(
                        col()
                            .gap_2()
                            .p_3()
                            .children(self.content(n.arg(1), &format!("{key}.details")))
                            .into_any_element(),
                    )
                } else {
                    None
                };
                return self.popup(
                    key,
                    col().child(trigger.aria_expanded(expanded)),
                    body,
                    Some(310.),
                );
            }
            _ => {}
        }
        let old_form = if n.kind == C::Form {
            self.form.replace(Arc::new(n.clone()))
        } else {
            None
        };
        let children = self.content(n.arg(0), key);
        if n.kind == C::Form {
            self.form = old_form;
        }
        let base = match n.kind {
            C::Col => align(col().gap(spacing(n.value(1), 16.)), n.string(2), false),
            C::Form => col().gap(px(16.)),
            C::Row => justify(
                align(row().gap(spacing(n.value(1), 8.)), n.string(2), true),
                n.string(3),
            )
            .when(n.bool(4), |el| el.flex_wrap()),
            C::Box => {
                let horizontal = n.string(1) == "row";
                let mut el = justify(
                    align(
                        if horizontal { row() } else { col() },
                        n.string(10),
                        horizontal,
                    ),
                    n.string(11),
                )
                .gap(spacing(n.value(2), 0.))
                .p(spacing(n.value(3), 0.))
                .when(n.bool(6), |el| el.border_1().border_color(p.border))
                .when(n.bool(12), |el| el.flex_wrap());
                if let Some(color) = p.background(n.string(4)) {
                    el = el.bg(color);
                }
                if !n.value(5).is_null() {
                    el = el.rounded(radius(n.value(5), 0.)).overflow_hidden();
                }
                if let Some(w) = length(n.value(7)) {
                    el = el.w(w).flex_shrink_0();
                }
                if let Some(h) = length(n.value(8)) {
                    el = el.h(h).flex_shrink_0();
                }
                if let Some(grow) = n.value(9).as_f64() {
                    el = el
                        .flex_basis(px(0.))
                        .flex_grow(grow.clamp(0., 10000.) as f32);
                }
                el
            }
            C::Grid => {
                let mut count = n.number(1, 2.).clamp(1., 12.) as u16;
                let gap = spacing(n.value(3), 12.);
                let min = n.number(2, 0.) as f32;
                let (width, probe) = self.measured(key);
                if min > 0. {
                    count = count.min(
                        ((width + gap.as_f32()) / (min + gap.as_f32()))
                            .floor()
                            .max(1.) as u16,
                    );
                }
                return div()
                    .relative()
                    .min_w_0()
                    .child(probe)
                    .child(
                        div().grid().grid_cols(count).w_full().gap(gap).children(
                            children
                                .into_iter()
                                .map(|item| div().min_w_0().flex().flex_col().child(item)),
                        ),
                    )
                    .into_any_element();
            }
            C::Carousel => {
                return self.carousel(n, key, children);
            }
            _ => unreachable!(),
        };
        base.children(children).into_any_element()
    }

    fn carousel(&mut self, n: &Node, key: &str, children: Vec<AnyElement>) -> AnyElement {
        let count = children.len();
        if count == 0 {
            return div().into_any_element();
        }
        let (width, probe) = self.measured(key);
        let item = px(n.number(1, 240.).clamp(60., 1600.) as f32);
        let gap = spacing(n.value(2), 12.);
        let state = self.window.use_keyed_state(
            SharedString::from(format!("{key}.carousel")),
            self.cx,
            |_, _| CarouselState::new(count),
        );
        if state.read(self.cx).item_count() != count {
            state.update(self.cx, |s, cx| s.set_item_count(count, cx));
        }
        let slides = children.into_iter().enumerate().map(|(i, content)| {
            CarouselItem::new(SharedString::from(format!("{key}.item.{i}")), i, &state)
                .w(item + gap)
                .max_w(relative(1.))
                .pl(gap)
                .flex()
                .flex_col()
                .child(content)
        });
        let track = CarouselContent::new(&state)
            .track_style(StyleRefinement::default().ml(-gap))
            .children(slides);
        let mut result = col().relative().gap_1().w_full().child(probe).child(
            Carousel::new(SharedString::from(key.to_owned()), &state)
                .w_full()
                .min_w_0()
                .accessibility_label(self.lang.pick("Carousel", "轮播"))
                .child(track),
        );
        if count > 1 && (item + gap).as_f32() * count as f32 - gap.as_f32() > width + 0.5 {
            let mut nav = row().gap_1().justify_end();
            for (back, id, name, title) in [
                (
                    true,
                    "prev",
                    "chevron-left",
                    self.lang.pick("Previous item", "上一项"),
                ),
                (
                    false,
                    "next",
                    "chevron-right",
                    self.lang.pick("Next item", "下一项"),
                ),
            ] {
                let control = row()
                    .p_1()
                    .rounded_full()
                    .border_1()
                    .border_color(self.p.border)
                    .child(icon(name, 16., self.p.ink));
                let active = if back {
                    state.read(self.cx).has_previous()
                } else {
                    state.read(self.cx).has_next()
                };
                if active {
                    let state = state.clone();
                    nav = nav.child(self.clickable(
                        control,
                        &format!("{key}.{id}"),
                        title,
                        move |_, _, cx| {
                            state.update(cx, |s, cx| {
                                if back {
                                    s.select_previous(cx)
                                } else {
                                    s.select_next(cx)
                                }
                            });
                        },
                    ));
                } else {
                    nav = nav.child(control.opacity(0.4));
                }
            }
            result = result.child(nav);
        }
        result.into_any_element()
    }
}
