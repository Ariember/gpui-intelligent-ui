use super::*;
use gpui::ElementId;

type ChangeHandler = dyn Fn(&bool, &mut Window, &mut App);

/// A controlled GPUI switch. Render it with the same ID and the host's current
/// value each frame. Only user activation requests a change.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    label: SharedString,
    checked: bool,
    description: SharedString,
    disabled: bool,
    palette: Option<Palette>,
    on_change: Option<Box<ChangeHandler>>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            description: SharedString::default(),
            disabled: false,
            palette: None,
            on_change: None,
        }
    }

    /// Optional help text, included in the click target.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = description.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Override the light/dark palette selected from the active GPUI theme.
    pub fn with_palette(mut self, palette: Palette) -> Self {
        self.palette = Some(palette);
        self
    }

    /// Receives the requested value. Without a handler the switch is read-only.
    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette.unwrap_or_else(|| active_palette(cx));
        let checked = self.checked;
        let track = row()
            .w(px(34.))
            .h(px(20.))
            .px(px(3.))
            .rounded_full()
            .flex_shrink_0()
            .bg(if checked { p.info } else { p.faint })
            .when(checked, |v| v.justify_end())
            .child(div().rounded_full().size(px(14.)).bg(p.canvas));
        let mut base = row()
            .gap(px(9.))
            .min_h(px(28.))
            .rounded_md()
            .child(track)
            .child(label(self.label.clone(), 14., p.ink));
        if !self.description.is_empty() {
            base = col()
                .gap_1()
                .child(base)
                .child(label(self.description.clone(), 12., p.muted));
        }
        let button = base
            .debug_selector(|| self.id.to_string())
            .id(self.id)
            .role(Role::Switch)
            .aria_label(self.label)
            .when(!self.description.is_empty(), |v| {
                v.aria_description(self.description)
            })
            .aria_toggled(checked.into());
        let Some(handler) = self.on_change.filter(|_| !self.disabled) else {
            return button.opacity(0.6);
        };
        interactive(button, p.info).on_click(move |_, window, cx| {
            cx.stop_propagation();
            handler(&!checked, window, cx);
        })
    }
}
