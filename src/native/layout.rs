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
                        .p(px(18.))
                        .gap(px(12.))
                        .min_h(px(140.))
                        .items_center()
                        .justify_center()
                        .text_center()
                        .border_1()
                        .border_color(p.border)
                        .rounded(px(14.))
                        .bg(if expanded {
                            p.info.opacity(0.08)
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
                            .rounded_lg()
                            .bg(p.canvas)
                            .border_1()
                            .border_color(p.border)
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
            C::Form => col().gap(px(18.)),
            C::Row => justify(
                align(row().gap(spacing(n.value(1), 8.)), n.string(2), true),
                n.string(3),
            )
            .when(n.bool(4), |el| el.flex_wrap()),
            C::Card => {
                let soft = n.string(1) == "soft";
                col()
                    .rounded(px(16.))
                    .gap(spacing(n.value(2), 14.))
                    .p(spacing(n.value(3), 18.))
                    .bg(if soft { p.surface } else { p.canvas })
                    .when(!soft, |el| el.border_1().border_color(p.border))
            }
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

    pub(super) fn table(&mut self, n: &Node, key: &str) -> AnyElement {
        let p = self.p;
        let cols = n.value(0).as_array().map(Vec::as_slice).unwrap_or(&[]);
        if cols.is_empty() {
            return label(self.lang.pick("No columns", "暂无列"), 13., p.muted).into_any_element();
        }
        if cols.len() > 64 {
            return label(
                self.lang.pick("Too many columns", "列数过多"),
                13.,
                p.danger,
            )
            .into_any_element();
        }
        let raw_rows = n.value(1).as_array();
        let mixed = n.arg(1).list();
        let len = raw_rows.map_or(mixed.len(), Vec::len);
        let get_cell = |i: usize, j: usize| -> Arg {
            if let Some(rows) = raw_rows {
                Arg::Data(rows[i][j].clone())
            } else if let Some(cell) = mixed[i].list().get(j) {
                cell.clone()
            } else {
                Arg::Data(mixed[i].data()[j].clone())
            }
        };
        let numeric = (0..cols.len())
            .map(|j| (0..len.min(16)).any(|i| get_cell(i, j).data().is_number()))
            .collect::<Vec<_>>();
        let grid = || {
            div()
                .grid()
                .grid_cols(cols.len() as u16)
                .gap(px(10.))
                .px(px(12.))
                .py(px(9.))
        };
        let mut header = grid().bg(p.surface);
        for (i, c) in cols.iter().enumerate() {
            header = header.child(
                label(display(c), 12., p.muted)
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(numeric[i], |el| el.text_right()),
            );
        }
        let mut table = col()
            .w_full()
            .min_w(px(cols.len() as f32 * 100.))
            .child(header);
        let page_size = 20;
        let page = self
            .ui
            .selection
            .get(key)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0)
            .min(len.saturating_sub(1) / page_size);
        let range = page * page_size..len.min((page + 1) * page_size);
        for i in range.clone() {
            let mut r = grid()
                .border_t_1()
                .border_color(p.border)
                .items_center()
                .hover(|s| s.bg(p.ink.opacity(0.035)));
            for (j, right) in numeric.iter().copied().enumerate() {
                let cell = get_cell(i, j);
                let contents = self.content(&cell, &format!("{key}.r{i}.c{j}"));
                r = r.child(
                    col()
                        .text_size(px(13.))
                        .when(right, |el| el.items_end().text_right())
                        .children(contents),
                );
            }
            table = table.child(r);
        }
        let mut out = col()
            .w_full()
            .border_1()
            .border_color(p.border)
            .rounded(px(12.))
            .overflow_hidden()
            .child(
                div()
                    .id(SharedString::from(format!("{key}.scroll")))
                    .w_full()
                    .overflow_x_scroll()
                    .child(table),
            );
        if len == 0 {
            out = out.child(label(self.lang.pick("No rows", "暂无数据"), 13., p.muted).p_3());
        }
        if len > page_size {
            let mut nav = row().p_2().gap_2().justify_end().child(label(
                format!("{}–{} / {len}", range.start + 1, range.end),
                12.,
                p.muted,
            ));
            for (back, idx) in [(true, page.saturating_sub(1)), (false, page + 1)] {
                let name = if back {
                    "chevron-left"
                } else {
                    "chevron-right"
                };
                let id = key.to_owned();
                let btn = div()
                    .p_1()
                    .rounded_md()
                    .bg(p.surface)
                    .child(icon(name, 16., p.ink));
                if idx != page && idx * page_size < len {
                    nav = nav.child(self.clickable(
                        btn,
                        &format!("{key}.{name}"),
                        name,
                        move |this, _, cx| {
                            this.selection.insert(id.clone(), idx.to_string());
                            cx.notify();
                        },
                    ));
                } else {
                    nav = nav.child(btn.opacity(0.35));
                }
            }
            out = out.child(nav);
        }
        out.into_any_element()
    }
}
