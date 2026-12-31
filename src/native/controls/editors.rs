use super::*;
use crate::functions::number;
use gpui::{Entity, Subscription};
use gpui_component::{
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    slider::{Slider, SliderEvent, SliderState},
};

pub(in crate::native) struct Field {
    widget: Widget,
    _subscription: Subscription,
    model: Value,
    pub(in crate::native) binding: String,
    pub(in crate::native) invalid_number: bool,
}

enum Widget {
    Input(Entity<InputState>),
    Area(Entity<TextareaState>),
    Slider(Entity<SliderState>),
}

impl Field {
    pub(in crate::native) fn composing(&self, cx: &App) -> bool {
        match &self.widget {
            Widget::Input(state) => state.read(cx).is_composing(),
            Widget::Area(state) => state.read(cx).is_composing(),
            Widget::Slider(_) => false,
        }
    }
}

impl IntelligentUi {
    fn edited(
        &mut self,
        id: &str,
        binding: &str,
        text: String,
        numeric: bool,
        cx: &mut Context<Self>,
    ) {
        if self.locked() || self.fields.get(id).is_none_or(|f| f.composing(cx)) {
            return;
        }
        let mut invalid = false;
        let value = if numeric {
            if text.trim().is_empty() {
                Value::Null
            } else if let Ok(x) = text.trim().parse::<f64>()
                && x.is_finite()
            {
                number(x)
            } else {
                // Preserve intermediate input such as "-" in the editor. Never
                // submit the old model value while a different draft is visible.
                invalid = true;
                Value::Null
            }
        } else {
            Value::String(text)
        };
        self.errors.remove(binding);
        if let Some(field) = self.fields.get_mut(id) {
            field.model = value.clone();
            field.invalid_number = invalid;
        }
        self.change(binding, value, cx);
        if invalid {
            self.errors
                .insert(binding.to_owned(), "Enter a number".into());
        }
    }
}

impl Frame<'_, '_> {
    pub(super) fn editor(&mut self, n: &Node, key: &str, binding: &str) -> AnyElement {
        let area = n.kind == C::TextArea;
        let numeric = !area && n.string(2) == "number";
        let placeholder = n.text(if area { 2 } else { 3 });
        let rows = n.number(3, 3.).clamp(2., 20.) as usize;
        let id = format!("{key}.{binding}.{area}.{numeric}.{rows}.{placeholder}");
        self.active_fields.insert(id.clone());
        let value = n.value(0);
        let text = display(value);
        let title = if n.string(1).is_empty() {
            placeholder.clone()
        } else {
            n.text(1)
        };
        if !self.ui.fields.contains_key(&id) {
            let field_key = binding.to_owned();
            let binding = field_key.clone();
            let editor_id = id.clone();
            let (widget, sub) = if area {
                let state = self.cx.new(|cx| {
                    TextareaState::new(self.window, cx)
                        .rows(rows)
                        .placeholder(placeholder)
                        .default_value(text.clone())
                });
                let sub = self
                    .cx
                    .subscribe(&state, move |this, entity, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            this.edited(
                                &editor_id,
                                &binding,
                                entity.read(cx).value().to_string(),
                                false,
                                cx,
                            );
                        }
                    });
                (Widget::Area(state), sub)
            } else {
                let state = self.cx.new(|cx| {
                    InputState::new(self.window, cx)
                        .placeholder(placeholder)
                        .default_value(text.clone())
                });
                let sub = self
                    .cx
                    .subscribe(&state, move |this, entity, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            this.edited(
                                &editor_id,
                                &binding,
                                entity.read(cx).value().to_string(),
                                numeric,
                                cx,
                            );
                        }
                    });
                (Widget::Input(state), sub)
            };
            self.ui.fields.insert(
                id.clone(),
                Field {
                    widget,
                    _subscription: sub,
                    model: value.clone(),
                    binding: field_key,
                    invalid_number: false,
                },
            );
        }
        let disabled = self.locked();
        let field = self.ui.fields.get_mut(&id).unwrap();
        let changed = &field.model != value;
        if changed {
            field.invalid_number = false;
        }
        field.model = value.clone();
        let mut outer = col()
            .debug_selector(|| key.to_owned())
            .gap(px(6.))
            .flex_grow_1()
            .min_w(px(60.));
        if !n.string(1).is_empty() {
            outer = outer.child(label(n.text(1), 13., self.p.ink).font_weight(FontWeight::MEDIUM));
        }
        match &field.widget {
            Widget::Input(state) => {
                if changed {
                    state.update(self.cx, |v, cx| v.set_value(text, self.window, cx));
                }
                outer
                    .child(
                        text_field(Input::new(state), self.p)
                            .aria_label(title)
                            .disabled(disabled),
                    )
                    .into_any_element()
            }
            Widget::Area(state) => {
                if changed {
                    state.update(self.cx, |v, cx| v.set_value(text, self.window, cx));
                }
                outer
                    .child(
                        text_field(Textarea::new(state), self.p)
                            .aria_label(title)
                            .disabled(disabled),
                    )
                    .into_any_element()
            }
            Widget::Slider(_) => unreachable!(),
        }
    }

    pub(super) fn slider(&mut self, n: &Node, key: &str, binding: &str) -> AnyElement {
        let (min, max, step) = (
            n.number(1, 0.) as f32,
            n.number(2, 100.) as f32,
            n.number(3, 1.) as f32,
        );
        if !min.is_finite()
            || !max.is_finite()
            || !(max - min).is_finite()
            || min >= max
            || !step.is_finite()
            || step <= 0.
        {
            return label(
                self.lang.pick("Invalid slider range", "滑块范围无效"),
                13.,
                self.p.danger,
            )
            .into_any_element();
        }
        let value = (n.number(0, min as f64) as f32).clamp(min, max);
        let id = format!("{key}.{binding}.slider.{min}.{max}.{step}");
        self.active_fields.insert(id.clone());
        if !self.ui.fields.contains_key(&id) {
            let state = self.cx.new(|_| {
                SliderState::new()
                    .min(min)
                    .max(max)
                    .step(step)
                    .default_value(value)
            });
            let field_key = binding.to_owned();
            let binding = field_key.clone();
            let sub = self
                .cx
                .subscribe(&state, move |this, _, event: &SliderEvent, cx| {
                    if let SliderEvent::Change(v) = event {
                        // The widget uses f32. Convert its shortest decimal to the DSL number.
                        let x = v
                            .end()
                            .to_string()
                            .parse::<f64>()
                            .expect("finite slider value");
                        this.change(&binding, number(x), cx);
                    }
                });
            self.ui.fields.insert(
                id.clone(),
                Field {
                    widget: Widget::Slider(state),
                    _subscription: sub,
                    model: n.value(0).clone(),
                    binding: field_key,
                    invalid_number: false,
                },
            );
        }
        let Widget::Slider(state) = &self.ui.fields[&id].widget else {
            unreachable!()
        };
        if state.read(self.cx).value().end() != value {
            state.update(self.cx, |v, cx| v.set_value(value, self.window, cx));
        }
        let p = self.p;
        let title = n.text(4);
        let unit = n.string(5);
        let display = if matches!(unit, "$" | "€" | "¥" | "£") {
            format!("{unit}{value}")
        } else {
            format!("{value}{unit}")
        };
        let mut outer = col()
            .gap(px(6.))
            .flex_grow_1()
            .child(
                row()
                    .justify_between()
                    .gap_2()
                    .child(label(title.clone(), 13., p.ink).font_weight(FontWeight::MEDIUM))
                    .child(
                        label(display, 13., p.ink)
                            .font_weight(FontWeight::SEMIBOLD)
                            .font_features(tabular()),
                    ),
            )
            .child(
                div().w_full().debug_selector(|| key.to_owned()).child(
                    Slider::new(state)
                        .accessibility_label(title)
                        .disabled(self.locked())
                        .bg(p.info),
                ),
            );
        if let Some(marks) = n.value(6).as_array() {
            let mut ticks = div().relative().w_full().h(px(16.));
            for mark in marks {
                if let (Some(x), Some(caption)) = (mark["value"].as_f64(), mark["label"].as_str()) {
                    let pos = ((x as f32 - min) / (max - min)).clamp(0., 1.);
                    ticks = ticks.child(
                        label(caption.to_owned(), 11., p.muted)
                            .absolute()
                            .when(pos <= 0.5, |el| el.left(gpui::relative(pos)))
                            .when(pos > 0.5, |el| el.right(gpui::relative(1. - pos))),
                    );
                }
            }
            outer = outer.child(ticks);
        }
        outer.into_any_element()
    }
}

#[cfg(all(test, feature = "visual-tests", debug_assertions))]
mod tests {
    use super::*;
    use crate::{Capabilities, PatchError};
    use gpui::{EntityInputHandler, TestAppContext, VisualTestContext, size};
    use gpui_component::Root;

    #[test]
    fn marked_text_blocks_patches_and_both_submission_paths_until_commit() {
        let mut app = TestAppContext::single();
        app.update(gpui_component::init);
        let handle = app.open_window(size(px(400.), px(360.)), |window, cx| {
            let ui = cx.new(|_| {
                IntelligentUi::parse(
                    r#"root=Form([Input($x),Button("Run",@Submit("test")),Button("Ask")])
$x="""#,
                )
                .unwrap()
                .with_capabilities(Capabilities {
                    tool_submit: true,
                    ..Default::default()
                })
            });
            Root::new(ui, window, cx)
        });
        let view = app.read(|cx| {
            handle
                .read(cx)
                .unwrap()
                .view()
                .clone()
                .downcast::<IntelligentUi>()
                .unwrap()
        });
        let mut scene = VisualTestContext::from_window(handle.into(), &app);
        scene.update(|w, cx| w.draw(cx).clear(cx));
        let effects = std::rc::Rc::new(std::cell::Cell::new(0));
        let sink = effects.clone();
        scene.update(|window, cx| {
            cx.subscribe(&view, move |_, event: &UiEvent, _| {
                if matches!(event, UiEvent::Effect(_)) {
                    sink.set(sink.get() + 1);
                }
            })
            .detach();
            let Widget::Input(state) = &view.read(cx).fields.values().next().unwrap().widget else {
                panic!()
            };
            let state = state.clone();
            state.update(cx, |input, cx| {
                input.replace_and_mark_text_in_range(None, "ni", None, window, cx)
            });
            view.update(cx, |ui, cx| {
                assert!(ui.composing(cx));
                let fields = serde_json::json!({"x":"remote"})
                    .as_object()
                    .unwrap()
                    .clone();
                assert_eq!(
                    ui.apply_patch(ui.revision(), fields, cx),
                    Err(PatchError::Composing)
                );
                let form = ui.document.root.clone();
                for button in form.nodes(0).skip(1) {
                    ui.activate(button, Some(&form), cx);
                }
                assert_eq!(ui.submission, SubmissionState::Idle);
                assert_eq!(ui.runtime.state()["x"], "");
            });
            state.update(cx, |input, cx| {
                input.replace_text_in_range(None, "你", window, cx)
            });
        });
        scene.run_until_parked();
        assert_eq!(effects.get(), 0);
        scene.update(|_, cx| {
            view.update(cx, |ui, cx| {
                assert_eq!(ui.runtime.state()["x"], "你");
                let form = ui.document.root.clone();
                ui.activate(form.nodes(0).nth(1).unwrap(), Some(&form), cx);
                assert!(matches!(ui.submission, SubmissionState::Pending(_)));
            })
        });
    }
}
