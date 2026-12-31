//! One GPUI entity per OpenUI fence, owned by the message.
use super::{HostEvent, IntelligentUi, Language, SubmissionId, UiEvent, ViewOptions};
use crate::{
    Capabilities, Error, PatchError, Prepared, Program, Result, Revision, Runtime, State, Stream,
    is_openui_fence,
};
use gpui::{
    App, Context, Entity, EventEmitter, Render, Subscription, Task, Window, div, prelude::*,
};

/// Forward with the original sender so async replies can target this exact instance.
pub struct BlockEvent {
    pub view: Entity<IntelligentUi>,
    pub event: UiEvent,
}

/// Subscribe to BlockEvent for chat effects and HostEvent for optional host gestures.
pub struct AnswerBlock {
    language: Language,
    options: Option<ViewOptions>,
    capabilities: Option<Capabilities>,
    state: BlockState,
    stream: Option<Live>,
}

struct Live {
    decoder: Stream,
    saved: Option<State>,
    configure: Option<Box<dyn FnOnce(IntelligentUi) -> IntelligentUi>>,
    background: bool,
    queued: String,
    bytes: usize,
    finishing: bool,
    task: Option<Task<()>>,
}

enum BlockState {
    Waiting,
    Failed(Error),
    Ready {
        view: Entity<IntelligentUi>,
        _events: [Subscription; 2],
    },
}

impl EventEmitter<BlockEvent> for AnswerBlock {}
impl EventEmitter<HostEvent> for AnswerBlock {}

fn prepare(program: Program, existing: Option<Runtime>, saved: Option<State>) -> Result<Prepared> {
    if let Some(mut runtime) = existing {
        runtime.update_program(program)?;
        runtime.prepare()
    } else {
        let mut runtime = Runtime::new(program)?;
        if let Some(snapshot) = saved {
            runtime.restore(snapshot)?;
        }
        runtime.prepare()
    }
}

impl AnswerBlock {
    /// Synchronous incremental API for small programs. Use streaming_background
    /// to coalesce deltas and run decoding, defaults and first renders off-thread.
    pub fn streaming(
        info: &str,
        saved: Option<State>,
        language: Language,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        Self::streaming_with(info, saved, language, |ui| ui, cx)
    }

    /// The configuration closure is applied exactly once, on first successful preview.
    pub fn streaming_with(
        info: &str,
        saved: Option<State>,
        language: Language,
        configure: impl FnOnce(IntelligentUi) -> IntelligentUi + 'static,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        is_openui_fence(info).then(|| {
            cx.new(|_| Self {
                language,
                options: None,
                capabilities: None,
                state: BlockState::Waiting,
                stream: Some(Live {
                    decoder: Stream::default(),
                    saved,
                    configure: Some(Box::new(configure)),
                    background: false,
                    queued: String::new(),
                    bytes: 0,
                    finishing: false,
                    task: None,
                }),
            })
        })
    }

    pub fn streaming_background(
        info: &str,
        saved: Option<State>,
        language: Language,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        Self::streaming_background_with(info, saved, language, |ui| ui, cx)
    }

    pub fn streaming_background_with(
        info: &str,
        saved: Option<State>,
        language: Language,
        configure: impl FnOnce(IntelligentUi) -> IntelligentUi + 'static,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let block = Self::streaming_with(info, saved, language, configure, cx)?;
        block.update(cx, |block, _| {
            block.stream.as_mut().unwrap().background = true
        });
        Some(block)
    }

    fn show(&mut self, prepared: Prepared, cx: &mut Context<Self>) {
        if let Some(view) = self.view() {
            view.update(cx, |ui, cx| ui.install(prepared, false, cx));
            return;
        }
        let live = self.stream.as_mut().expect("a stream owns the first frame");
        let configure = live.configure.take().expect("configure once");
        live.saved = None;
        let mut ui = configure(
            IntelligentUi::from_prepared(prepared)
                .with_language(self.language)
                .with_host_frame(true),
        );
        if let Some(options) = self.options {
            ui.options = options;
        }
        if let Some(capabilities) = self.capabilities {
            ui.capabilities = capabilities;
        }
        let view = cx.new(|_| ui);
        let chat = cx.subscribe(&view, |_, view, event: &UiEvent, cx| {
            cx.emit(BlockEvent {
                view,
                event: event.clone(),
            });
        });
        let host = cx.subscribe(&view, |_, _, event: &HostEvent, cx| cx.emit(event.clone()));
        self.state = BlockState::Ready {
            view,
            _events: [chat, host],
        };
        cx.notify();
    }

    fn fail(&mut self, error: Error, cx: &mut Context<Self>) -> Error {
        self.stream = None;
        self.state = BlockState::Failed(error.clone());
        cx.emit(HostEvent::PreparationFailed(error.clone()));
        cx.notify();
        error
    }

    fn current(&self, cx: &App) -> Option<Runtime> {
        self.view().map(|view| view.read(cx).runtime().clone())
    }

    // A single in-flight batch per block. The decoder travels with the task;
    // newer bytes stay in queued. Rebase on host edits before publishing a frame.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        let Some(live) = &self.stream else { return };
        if live.task.is_some() {
            return;
        }
        let existing = self.current(cx);
        let base = existing.as_ref().map(Runtime::revision);
        let live = self.stream.as_mut().unwrap();
        let mut decoder = std::mem::take(&mut live.decoder);
        let delta = std::mem::take(&mut live.queued);
        let saved = live.saved.clone();
        let finish = live.finishing;
        let batch = cx.background_spawn(async move {
            let result = decoder.push(&delta).and_then(|_| {
                let program = if finish {
                    Some(decoder.clone().finish()?)
                } else {
                    decoder.preview()
                };
                program
                    .map(|program| prepare(program, existing, saved))
                    .transpose()
            });
            (decoder, result)
        });
        live.task = Some(cx.spawn(async move |weak, cx| {
            let (decoder, result) = batch.await;
            if let Some(block) = weak.upgrade() {
                block.update(cx, |this, cx| {
                    let Some(live) = &mut this.stream else { return };
                    live.decoder = decoder;
                    live.task = None;
                    let again = live.finishing || live.queued.contains('\n');
                    if base != this.revision(cx) {
                        this.schedule(cx);
                        return;
                    }
                    match result {
                        Err(error) => {
                            this.fail(error, cx);
                            return;
                        }
                        Ok(Some(prepared)) => this.show(prepared, cx),
                        Ok(None) => {}
                    }
                    if finish {
                        this.stream = None;
                    } else if again {
                        this.schedule(cx);
                    }
                });
            }
        }));
    }

    /// Append UTF-8 deltas. In background mode true means a batch was queued.
    /// Previews cannot trigger external requests or user actions.
    pub fn push(&mut self, delta: &str, cx: &mut Context<Self>) -> Result<bool> {
        let live = self
            .stream
            .as_mut()
            .filter(|s| !s.finishing)
            .ok_or(Error::Invalid("stream is closed"))?;
        if live.background {
            live.bytes = live.bytes.saturating_add(delta.len());
            if live.bytes > crate::lang::MAX_BYTES {
                return Err(self.fail(Error::Limit("source bytes"), cx));
            }
            live.queued.push_str(delta);
            if delta.contains('\n') {
                self.schedule(cx);
                return Ok(true);
            }
            return Ok(false);
        }
        match live.decoder.push(delta) {
            Ok(false) => return Ok(false),
            Err(error) => return Err(self.fail(error, cx)),
            Ok(true) => {}
        }
        let Some(program) = live.decoder.preview() else {
            return Ok(false);
        };
        let saved = live.saved.clone();
        self.show(prepare(program, self.current(cx), saved)?, cx);
        Ok(true)
    }

    /// Close input. In background mode completion is asynchronous. Observe error()
    /// or HostEvent::PreparationFailed, and document().partial on the mounted view.
    pub fn finish(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let live = self
            .stream
            .as_mut()
            .filter(|s| !s.finishing)
            .ok_or(Error::Invalid("stream is closed"))?;
        live.finishing = true;
        if live.background {
            self.schedule(cx);
            return Ok(());
        }
        let saved = live.saved.take();
        let prepared = std::mem::take(&mut live.decoder)
            .finish()
            .and_then(|p| prepare(p, self.current(cx), saved))
            .map_err(|e| self.fail(e, cx))?;
        self.show(prepared, cx);
        self.stream = None;
        Ok(())
    }

    /// Prepare a complete Markdown fence on GPUI's background executor.
    pub fn from_fence(
        info: &str,
        source: impl Into<String>,
        saved: Option<State>,
        language: Language,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        Self::from_fence_with(info, source, saved, language, |ui| ui, cx)
    }

    pub fn from_fence_with(
        info: &str,
        source: impl Into<String>,
        saved: Option<State>,
        language: Language,
        configure: impl FnOnce(IntelligentUi) -> IntelligentUi + 'static,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let block = Self::streaming_background_with(info, saved, language, configure, cx)?;
        block.update(cx, |this, cx| {
            let live = this.stream.as_mut().unwrap();
            live.queued = source.into();
            live.finishing = true;
            this.schedule(cx);
        });
        Some(block)
    }

    pub fn set_options(&mut self, options: ViewOptions, cx: &mut Context<Self>) -> Result<()> {
        self.options = Some(options.validate()?);
        self.language = options.language;
        if let Some(view) = self.view() {
            view.update(cx, |ui, cx| ui.set_options(options, cx))?;
        }
        cx.notify();
        Ok(())
    }

    pub fn options(&self, cx: &App) -> ViewOptions {
        self.view()
            .map(|v| v.read(cx).options())
            .or(self.options)
            .unwrap_or(ViewOptions {
                language: self.language,
                ..Default::default()
            })
    }

    pub fn set_capabilities(&mut self, capabilities: Capabilities, cx: &mut Context<Self>) {
        self.capabilities = Some(capabilities);
        if let Some(view) = self.view() {
            view.update(cx, |ui, cx| ui.set_capabilities(capabilities, cx));
        }
    }

    pub fn revision(&self, cx: &App) -> Option<Revision> {
        self.view().map(|view| view.read(cx).revision())
    }

    pub fn apply_patch(
        &mut self,
        base: Revision,
        fields: State,
        cx: &mut Context<Self>,
    ) -> std::result::Result<Revision, PatchError> {
        self.view()
            .ok_or(PatchError::Stale)?
            .update(cx, |ui, cx| ui.apply_patch(base, fields, cx))
    }

    pub fn finish_submission(
        &mut self,
        id: SubmissionId,
        reply: std::result::Result<(), String>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.view()
            .is_some_and(|view| view.update(cx, |ui, cx| ui.finish_submission(id, reply, cx)))
    }

    pub fn summary(&self, cx: &App) -> Option<String> {
        self.view().map(|view| view.read(cx).summary())
    }

    pub fn view(&self) -> Option<&Entity<IntelligentUi>> {
        match &self.state {
            BlockState::Ready { view, .. } => Some(view),
            _ => None,
        }
    }

    pub fn error(&self) -> Option<&Error> {
        match &self.state {
            BlockState::Failed(error) => Some(error),
            _ => None,
        }
    }
}

impl Render for AnswerBlock {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let block = div().w_full().min_w_0();
        match &self.state {
            BlockState::Waiting => block.child(
                self.language
                    .pick("Preparing interactive answer…", "正在准备交互内容…"),
            ),
            BlockState::Failed(error) => block.child(format!(
                "{} · {error}",
                self.language
                    .pick("Unable to prepare answer", "交互内容解析失败")
            )),
            BlockState::Ready { view, .. } => block.child(view.clone()),
        }
    }
}
