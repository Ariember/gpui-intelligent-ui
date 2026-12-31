mod calendar;
mod editors;
mod timer;
pub(super) use editors::Field;
pub(super) use timer::Countdown;

use super::*;

fn field_trigger(p: Palette, open: bool) -> Div {
    text_field(row(), p)
        .gap_2()
        .border_1()
        .px(px(10.))
        .py(px(6.))
        .when(open, |v| v.border_color(p.info))
}

impl Frame<'_, '_> {
    pub(super) fn control(&mut self, n: &Node, key: &str) -> AnyElement {
        if n.kind.binding_index().is_some() && n.binding.is_none() {
            return label(
                format!(
                    "{} · {}",
                    n.kind.name(),
                    self.lang.pick("Expected $variable", "需要绑定 $变量")
                ),
                13.,
                self.p.danger,
            )
            .into_any_element();
        }
        let binding = n.binding.clone().unwrap_or_default();
        let control = match n.kind {
            C::Button | C::IconButton | C::Pressable => return self.action(n, key),
            C::Input | C::TextArea => self.editor(n, key, &binding),
            C::Slider => self.slider(n, key, &binding),
            C::Timer => self.timer(n, key, &binding),
            C::Checkbox => self.checkbox(n, key, &binding),
            C::Switch => self.switch(n, key, &binding),
            C::RadioGroup | C::SegmentedControl | C::Select | C::Tabs | C::CheckboxGroup => {
                self.options(n, key, &binding)
            }
            C::DatePicker => self.calendar(n, key, &binding),
            _ => unreachable!(),
        };
        self.field_error(&binding, control)
    }

    pub(super) fn field_error(&self, binding: &str, control: AnyElement) -> AnyElement {
        if let Some(error) = self.ui.errors.get(binding) {
            let text = if self.lang == Language::Chinese {
                validation_text(error)
            } else {
                error
            };
            return col()
                .gap_1()
                .child(control)
                .child(label(text.to_owned(), 12., self.p.danger))
                .into_any_element();
        }
        control
    }

    fn action(&mut self, n: &Node, key: &str) -> AnyElement {
        let p = self.p;
        let icon_only = n.kind == C::IconButton;
        let submit = matches!(n.arg(1), Arg::Action(action) if action.is_submission());
        let title = if submit && matches!(self.ui.submission, SubmissionState::Failed(_)) {
            format!("{} · {}", self.lang.pick("Retry", "重试"), n.text(0))
        } else if icon_only && !n.string(2).is_empty() {
            n.text(2)
        } else {
            n.text(0)
        };
        let disabled = (submit
            && (!self.ui.capabilities.tool_submit || self.form.is_none() || n.kind != C::Button))
            || (n.kind == C::Button && n.bool(6))
            || (n.kind != C::Button && !matches!(n.arg(1), Arg::Action(_)));
        let base = if n.kind == C::Pressable {
            let selected = n.bool(2);
            let bg = p.background(n.string(4)).unwrap_or_else(|| {
                if selected {
                    p.info.opacity(0.08)
                } else if self.card_background.is_some() {
                    self.inset_color()
                } else {
                    p.canvas.opacity(0.)
                }
            });
            col()
                .gap(px(6.))
                .p(spacing(n.value(3), 10.))
                .rounded(radius(n.value(5), 10.))
                .bg(bg)
                .border_1()
                .border_color(if selected {
                    p.info
                } else if self.card_background.is_some() && Some(bg) != self.card_background {
                    p.border.opacity(0.)
                } else {
                    p.border
                })
                .children(self.content(n.arg(0), &format!("{key}.contents")))
        } else {
            let variant = if icon_only { n.string(3) } else { n.string(2) };
            let color = if icon_only {
                p.ink
            } else {
                p.color(n.string(3)).unwrap_or(p.ink)
            };
            let (h, font) = match n.string(4) {
                "sm" => (30., 12.),
                "lg" => (44., 15.),
                _ => (CONTROL_HEIGHT, 13.),
            };
            let (bg, fg, border) = match variant {
                "ghost" => (p.canvas.opacity(0.), color, p.canvas.opacity(0.)),
                "soft" => (color.opacity(0.09), color, p.canvas.opacity(0.)),
                "outline" => (p.canvas.opacity(0.), color, p.border),
                "" if icon_only => (p.canvas.opacity(0.), color, p.border),
                _ => (color, p.canvas, color),
            };
            let mut btn = row()
                .gap(px(6.))
                .justify_center()
                .min_h(px(h))
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(border)
                .bg(bg)
                .text_color(fg)
                .text_size(super::font(font))
                .font_weight(FontWeight::MEDIUM)
                .line_height(super::font(font + 5.));
            if icon_only {
                btn = btn
                    .size(px(h))
                    .flex_shrink_0()
                    .child(icon(n.string(0), 16., fg));
            } else {
                btn = btn.px(px(h * 0.42)).py(px(4.));
                if n.bool(7) {
                    btn = btn.w_full();
                }
                if !n.string(5).is_empty() {
                    btn = btn.child(icon(n.string(5), font + 2., fg));
                }
                btn = btn.child(title.clone());
            }
            btn
        };
        if disabled {
            return base
                .debug_selector(|| key.to_owned())
                .opacity(0.45)
                .into_any_element();
        }
        let form = self.form.clone();
        let node = n.clone();
        let button = self.clickable(base, key, &title, move |this, _, cx| {
            this.activate(&node, form.as_deref(), cx)
        });
        if n.kind == C::Button && !n.bool(7) || icon_only {
            row().child(button).into_any_element()
        } else {
            button.into_any_element()
        }
    }

    fn switch(&self, n: &Node, key: &str, binding: &str) -> AnyElement {
        let binding = binding.to_owned();
        let revision = self.ui.revision();
        Switch::new(key.to_owned(), n.text(1), n.bool(0))
            .description(n.string(2).to_owned())
            .with_palette(self.p)
            .disabled(self.locked())
            .on_change(self.cx.listener(move |this, checked: &bool, _, cx| {
                if this.revision() == revision {
                    this.change(&binding, Value::Bool(*checked), cx);
                }
            }))
            .into_any_element()
    }

    fn checkbox(&self, n: &Node, key: &str, binding: &str) -> AnyElement {
        let p = self.p;
        let checked = n.bool(0);
        let strike = checked && n.bool(2);
        let base = row()
            .gap_2()
            .min_h(px(30.))
            .rounded_md()
            .child(choice_mark(p, checked, true))
            .child(
                label(n.text(1), 13., if strike { p.muted } else { p.ink })
                    .when(strike, |v| v.line_through()),
            );
        let binding = binding.to_owned();
        self.clickable(base, key, n.string(1), move |this, _, cx| {
            let old = this
                .runtime
                .state()
                .get(&binding)
                .and_then(Value::as_bool)
                .unwrap_or(false);
            this.change(&binding, Value::Bool(!old), cx);
        })
        .role(Role::CheckBox)
        .aria_selected(checked)
        .into_any_element()
    }

    fn options(&mut self, n: &Node, key: &str, binding: &str) -> AnyElement {
        let p = self.p;
        let dropdown = n.kind == C::Select;
        let tabs = n.kind == C::Tabs;
        let multi = n.kind == C::CheckboxGroup;
        let segmented = n.kind == C::SegmentedControl || tabs;
        let cards = !segmented && !dropdown && n.string(3) == "cards";
        let pills = !segmented && !dropdown && n.string(3) == "pills";
        let expanded = self.ui.expanded.contains(key);
        let mut outer = col().gap(px(6.));
        if !segmented && !n.string(2).is_empty() {
            outer = outer.child(label(n.text(2), 13., p.ink).font_weight(FontWeight::MEDIUM));
        }
        let mut choices = if tabs {
            row()
                .flex_wrap()
                .gap_2()
                .border_b_1()
                .border_color(p.border)
        } else if segmented {
            row()
                .flex_wrap()
                .rounded(px(10.))
                .bg(p.ink.opacity(0.06))
                .p(px(3.))
                .gap(px(2.))
        } else if pills || cards {
            row().flex_wrap().items_stretch().gap_2()
        } else {
            col().gap(px(3.))
        };
        let mut selected = None;
        let options = n.value(1).as_array().map(Vec::as_slice).unwrap_or_default();
        for (i, option) in options.iter().enumerate() {
            let (value, title, description) = if let Value::String(s) = option {
                (s.as_str(), s.as_str(), "")
            } else {
                let Some(v) = option["value"].as_str() else {
                    continue;
                };
                (
                    v,
                    option["label"].as_str().unwrap_or(v),
                    option["description"].as_str().unwrap_or(""),
                )
            };
            let active = if multi {
                n.value(0)
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item == value))
            } else {
                value == n.string(0)
            };
            if active {
                selected = Some(title.to_owned());
            }
            if dropdown && !expanded {
                continue;
            }
            let mut chip = row()
                .gap_2()
                .py(px(6.))
                .when(segmented || dropdown || pills, |el| el.px(px(10.)))
                .min_h(px(30.))
                .rounded(px(if pills { 18. } else { CONTROL_RADIUS }));
            if tabs {
                chip = chip.rounded_none().border_b_2().border_color(if active {
                    p.info
                } else {
                    p.border.opacity(0.)
                });
            } else if segmented {
                if n.bool(2) {
                    chip = chip.flex_1();
                }
                chip = chip
                    .justify_center()
                    .when(active, |el| el.bg(p.canvas).shadow_sm());
            } else if cards || pills {
                chip = chip
                    .border_1()
                    .border_color(if active && !multi {
                        p.info.opacity(0.5)
                    } else {
                        p.border.opacity(0.)
                    })
                    .bg(if active {
                        p.info.opacity(0.08)
                    } else {
                        self.inset_color()
                    })
                    .when(cards, |el| {
                        el.items_start()
                            .flex_grow_1()
                            .flex_basis(px(150.))
                            .p(px(12.))
                            .rounded(px(10.))
                    })
                    .when(multi && pills, |el| el.child(choice_mark(p, active, true)));
            } else if dropdown {
                chip = chip.when(active, |el| el.bg(p.info.opacity(0.08)));
            } else {
                chip = chip.child(choice_mark(p, active, multi));
            }
            let mut heading = label(
                title.to_owned(),
                13.,
                if active && (tabs || dropdown || pills) {
                    p.info
                } else if !active && segmented {
                    p.muted
                } else {
                    p.ink
                },
            )
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else if cards {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            });
            if cards {
                heading = row()
                    .gap_2()
                    .justify_between()
                    .child(heading)
                    .child(choice_mark(p, active, multi));
            }
            let mut texts = col().gap_1().when(cards, |v| v.w_full()).child(heading);
            if !description.is_empty() {
                texts = texts.child(label(description.to_owned(), 12., p.muted));
            }
            chip = chip.child(texts);
            if dropdown && active {
                chip = chip.child(div().flex_1()).child(icon("check", 16., p.info));
            }
            let (id, value, binding) = (key.to_owned(), value.to_owned(), binding.to_owned());
            choices = choices.child(
                self.clickable(chip, &format!("{key}.{i}"), title, move |this, _, cx| {
                    this.expanded.remove(&id);
                    this.select_value(&binding, &value, multi, cx);
                })
                .aria_selected(active),
            );
        }
        if dropdown {
            let id = key.to_owned();
            let keys: Vec<String> = options
                .iter()
                .filter_map(|v| v.as_str().or_else(|| v["value"].as_str()))
                .map(String::from)
                .collect();
            let field = binding.to_owned();
            let partial = self.locked();
            let title = selected.unwrap_or_else(|| {
                if n.string(3).is_empty() {
                    self.lang.pick("Choose…", "请选择…").to_owned()
                } else {
                    n.text(3)
                }
            });
            outer = outer.child(
                self.clickable(
                    field_trigger(p, expanded)
                        .justify_between()
                        .child(label(title.clone(), 13., p.ink))
                        .child(icon(
                            if expanded {
                                "chevron-up"
                            } else {
                                "chevron-down"
                            },
                            16.,
                            p.muted,
                        )),
                    key,
                    &title,
                    move |this, _, cx| this.toggle(&id, cx),
                )
                .aria_expanded(expanded)
                .on_key_down(self.cx.listener(
                    move |ui, event: &gpui::KeyDownEvent, _, cx| {
                        if keys.is_empty() || partial {
                            return;
                        }
                        let current = ui
                            .runtime
                            .state()
                            .get(&field)
                            .and_then(Value::as_str)
                            .and_then(|s| keys.iter().position(|key| key == s));
                        let index = match event.keystroke.key.as_str() {
                            "up" => current.map_or(keys.len() - 1, |i| i.saturating_sub(1)),
                            "down" => current.map_or(0, |i| (i + 1).min(keys.len() - 1)),
                            "home" => 0,
                            "end" => keys.len() - 1,
                            _ => return,
                        };
                        cx.stop_propagation();
                        ui.change(&field, Value::String(keys[index].clone()), cx);
                    },
                )),
            );
            if !expanded {
                return self.popup(key, outer, None, None);
            }
            choices = choices.p_1();
            if options.is_empty() {
                choices = choices
                    .child(label(self.lang.pick("No choices", "暂无选项"), 13., p.muted).p_2());
            }
            let panel = choices
                .id(SharedString::from(format!("{key}.list")))
                .max_h(px(230.))
                .overflow_y_scroll()
                .into_any_element();
            return self.popup(key, outer, Some(panel), None);
        }
        if segmented && !tabs && !n.bool(2) {
            row().child(choices).into_any_element()
        } else {
            outer.child(choices).into_any_element()
        }
    }
}

impl IntelligentUi {
    pub(super) fn select_value(
        &mut self,
        binding: &str,
        value: &str,
        multi: bool,
        cx: &mut Context<Self>,
    ) {
        let next = if multi {
            let mut items = self
                .runtime
                .state()
                .get(binding)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if let Some(i) = items.iter().position(|v| v == value) {
                items.remove(i);
            } else {
                items.push(Value::from(value));
            }
            Value::Array(items)
        } else {
            Value::from(value)
        };
        self.change(binding, next, cx);
    }
}

pub(super) fn validation_text(message: &str) -> &str {
    match message {
        "This field is required" => "此项必填",
        "Enter a number" => "请输入数字",
        "Below minimum" => "低于最小值",
        "Above maximum" => "超过最大值",
        "Too short" => "内容过短",
        "Too long" => "内容过长",
        "Enter a valid email address" => "请输入有效邮箱",
        "Enter a valid HTTP(S) link" => "请输入有效的 HTTP(S) 链接",
        "Choose a date in range" => "请选择范围内的日期",
        "Invalid validation pattern" => "校验表达式无效",
        "Invalid format" => "格式不正确",
        "Invalid field value" => "字段值无效",
        _ => message,
    }
}
