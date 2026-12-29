use super::*;
use crate::{Capabilities, PatchError, Revision, State, ToolSubmission};
use gpui::{
    Bounds, Element, GlobalElementId, InspectorElementId, LayoutId, Pixels, Size, WeakEntity,
};

/// Live environment of one answer. Setting it never replaces a GPUI entity.
#[derive(Clone, Copy, Debug)]
pub struct ViewOptions {
    pub language: Language,
    /// None follows the host's active light/dark theme.
    pub palette: Option<Palette>,
    /// Base body text size in logical pixels, before scaling.
    pub font_size: f32,
    pub scale: f32,
    pub reduce_motion: bool,
    pub read_only: bool,
    /// For work started by the host, independently of a local submission.
    pub pending: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            language: Language::English,
            palette: None,
            font_size: 14.,
            scale: 1.,
            reduce_motion: false,
            read_only: false,
            pending: false,
        }
    }
}

impl ViewOptions {
    pub(super) fn validate(self) -> Result<Self> {
        if !(8.0..=48.).contains(&self.font_size) || !(0.5..=3.).contains(&self.scale) {
            return Err(Error::Invalid("font size must be 8–48 and scale 0.5–3"));
        }
        Ok(self)
    }

    pub(super) fn factor(self) -> f32 {
        self.font_size / 14. * self.scale
    }
}

/// Opaque identity for matching the completion to a single user gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SubmissionId(Revision);

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum SubmissionState {
    #[default]
    Idle,
    Pending(SubmissionId),
    Failed(String),
    Succeeded,
}

/// Optional second event channel, identical on AnswerBlock and IntelligentUi.
/// This is a request, never evidence that the host executed an operation.
#[derive(Clone)]
#[non_exhaustive]
pub enum HostEvent {
    Submit {
        id: SubmissionId,
        submission: ToolSubmission,
    },
    OpenFile {
        resource_id: String,
        line: Option<u32>,
    },
    Lightbox {
        resource_id: String,
    },
    Resized(Size<Pixels>),
    PreparationFailed(Error),
}

impl EventEmitter<HostEvent> for IntelligentUi {}

impl IntelligentUi {
    pub fn options(&self) -> ViewOptions {
        self.options
    }

    pub fn set_options(&mut self, options: ViewOptions, cx: &mut Context<Self>) -> Result<()> {
        self.options = options.validate()?;
        if self.locked() {
            self.pause_timers();
        }
        if options.reduce_motion {
            self.celebrations.values_mut().for_each(|v| *v = None);
        }
        cx.notify();
        Ok(())
    }

    pub fn with_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    pub fn set_capabilities(&mut self, capabilities: Capabilities, cx: &mut Context<Self>) {
        if !capabilities.tool_submit {
            self.cancel_pending();
        }
        self.capabilities = capabilities;
        cx.notify();
    }

    pub fn revision(&self) -> Revision {
        self.runtime.revision()
    }
    pub fn summary(&self) -> String {
        self.runtime.summary()
    }

    /// Unlike an explicit edit with set(), a patch never emits UiEvent::Changed.
    pub fn apply_patch(
        &mut self,
        base: Revision,
        fields: State,
        cx: &mut Context<Self>,
    ) -> std::result::Result<Revision, PatchError> {
        if base != self.revision() {
            return Err(PatchError::Stale);
        }
        if self.fields.values().any(|field| {
            fields
                .keys()
                .any(|key| key.strip_prefix('$').unwrap_or(key) == field.binding)
                && field.composing(cx)
        }) {
            return Err(PatchError::Composing);
        }
        let prepared = self.runtime.patched(base, fields)?;
        self.install(prepared, false, cx);
        Ok(self.revision())
    }

    pub fn submission_state(&self) -> &SubmissionState {
        &self.submission
    }

    /// False means the reply is stale, duplicated or for another message.
    /// A failure must contain a sanitized, user-facing explanation.
    pub fn finish_submission(
        &mut self,
        id: SubmissionId,
        result: std::result::Result<(), String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.submission != SubmissionState::Pending(id) {
            return false;
        }
        self.submission = match result {
            Ok(()) => SubmissionState::Succeeded,
            Err(message) => SubmissionState::Failed(message),
        };
        cx.notify();
        true
    }

    pub(super) fn cancel_pending(&mut self) {
        if matches!(self.submission, SubmissionState::Pending(_)) {
            self.submission = SubmissionState::Idle;
        }
    }

    pub(super) fn locked(&self) -> bool {
        self.document.partial
            || self.options.read_only
            || self.options.pending
            || matches!(
                self.submission,
                SubmissionState::Pending(_) | SubmissionState::Succeeded
            )
    }

    pub(super) fn composing(&self, cx: &App) -> bool {
        self.fields.values().any(|field| field.composing(cx))
    }

    pub(super) fn submit(
        &mut self,
        node: &Node,
        form: Option<&Node>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let form = form.ok_or(Error::Invalid("@Submit requires a Form"))?;
        let submission = self.runtime.submission(node, form, self.capabilities)?;
        self.check_numbers(&submission.fields)?;
        let id = SubmissionId(Revision::next());
        self.error = None;
        self.errors.clear();
        self.submission = SubmissionState::Pending(id);
        self.pause_timers();
        cx.emit(HostEvent::Submit { id, submission });
        cx.notify();
        Ok(())
    }

    pub(super) fn check_numbers(&self, fields: &State) -> Result<()> {
        let invalid: BTreeMap<_, _> = self
            .fields
            .values()
            .filter(|field| {
                field.invalid_number && fields.get(&field.binding).is_some_and(Value::is_null)
            })
            .map(|field| (field.binding.clone(), "Enter a number".to_owned()))
            .collect();
        if invalid.is_empty() {
            Ok(())
        } else {
            Err(Error::Validation(invalid))
        }
    }

    pub(super) fn status(&self, p: Palette) -> Option<Div> {
        let lang = self.options.language;
        let (symbol, text, color) = match &self.submission {
            _ if self.options.pending => (
                "clock",
                lang.pick("Submitting…", "正在提交…").to_owned(),
                p.info,
            ),
            SubmissionState::Pending(_) => (
                "clock",
                lang.pick("Submitting…", "正在提交…").to_owned(),
                p.info,
            ),
            SubmissionState::Succeeded => (
                "circle-check",
                lang.pick("Submitted", "已提交").to_owned(),
                p.success,
            ),
            SubmissionState::Failed(message) => (
                "circle-alert",
                format!("{} · {message}", lang.pick("Submission failed", "提交失败")),
                p.danger,
            ),
            _ if self.options.read_only => {
                ("lock", lang.pick("Read only", "只读").to_owned(), p.muted)
            }
            _ => return None,
        };
        Some(
            row()
                .gap_2()
                .px_3()
                .py_2()
                .bg(color.opacity(0.08))
                .rounded_md()
                .child(icon(symbol, 15., color))
                .child(label(text, 13., color)),
        )
    }
}

/// Apply typography only inside this message. The host window (and adjacent
/// answers) keep their own rem size. Measure actual layout, including inline errors.
pub(super) struct Surface {
    pub child: AnyElement,
    pub owner: WeakEntity<IntelligentUi>,
    pub previous: Option<Size<Pixels>>,
    pub rem: Pixels,
}

impl Element for Surface {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (
            window.with_rem_size(Some(self.rem), |w| self.child.request_layout(w, cx)),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(self.rem), |w| {
            self.child.prepaint(w, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(self.rem), |w| self.child.paint(w, cx));
        if self.previous != Some(bounds.size) {
            self.previous = Some(bounds.size);
            let owner = self.owner.clone();
            cx.defer(move |cx| {
                if let Some(view) = owner.upgrade() {
                    view.update(cx, |ui, cx| {
                        if ui.last_size.replace(bounds.size) != Some(bounds.size) {
                            cx.emit(HostEvent::Resized(bounds.size));
                        }
                    });
                }
            });
        }
    }
}
