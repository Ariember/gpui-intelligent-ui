//! A single OpenUI fence in a GPUI chat transcript. The message owner stores
//! one Entity<AnswerBlock> per (thread, message, block) and subscribes once.
//! No platform bootstrap or provider code is needed in the host.
use crate::{
    Error, IntelligentUi, Language, Prepared, Program, Result, Runtime, State, Stream, UiEvent,
    is_openui_fence,
};
use gpui::{Context, Entity, EventEmitter, Render, Subscription, Task, Window, div, prelude::*};

/// Forward with the original sender so async replies can target this exact instance.
pub struct BlockEvent {
    pub view: Entity<IntelligentUi>,
    pub event: UiEvent,
}

/// Background preparation of a complete fence, or progressive rendering of a stream.
/// Subscribe to BlockEvent for effects. The host owns the entity's lifetime.
pub struct AnswerBlock {
    language: Language,
    state: BlockState,
    stream: Option<Live>,
}

struct Live {
    decoder: Stream,
    saved: Option<State>,
    configure: Option<Box<dyn FnOnce(IntelligentUi) -> IntelligentUi>>,
}

enum BlockState {
    Waiting,
    Loading {
        _task: Task<()>,
    },
    Failed(Error),
    Ready {
        view: Entity<IntelligentUi>,
        _events: Subscription,
    },
}

impl EventEmitter<BlockEvent> for AnswerBlock {}

fn prepare(source: &str, saved: Option<State>) -> Result<Prepared> {
    let mut runtime = Runtime::parse(source)?;
    if let Some(snapshot) = saved {
        runtime.restore(snapshot)?;
    }
    runtime.prepare()
}

impl AnswerBlock {
    fn ready(ui: IntelligentUi, cx: &mut Context<Self>) -> BlockState {
        let view = cx.new(|_| ui);
        let events = cx.subscribe(&view, |_, view, event: &UiEvent, cx| {
            cx.emit(BlockEvent {
                view,
                event: event.clone(),
            });
        });
        BlockState::Ready {
            view,
            _events: events,
        }
    }

    /// Create an initially empty answer. Feed body deltas with push, then call finish.
    pub fn streaming(
        info: &str,
        saved: Option<State>,
        language: Language,
        cx: &mut gpui::App,
    ) -> Option<Entity<Self>> {
        Self::streaming_with(info, saved, language, |ui| ui, cx)
    }

    /// The configuration closure is applied exactly once, on first successful preview.
    pub fn streaming_with(
        info: &str,
        saved: Option<State>,
        language: Language,
        configure: impl FnOnce(IntelligentUi) -> IntelligentUi + 'static,
        cx: &mut gpui::App,
    ) -> Option<Entity<Self>> {
        is_openui_fence(info).then(|| {
            cx.new(|_| Self {
                state: BlockState::Waiting,
                language,
                stream: Some(Live {
                    decoder: Stream::default(),
                    saved,
                    configure: Some(Box::new(configure)),
                }),
            })
        })
    }

    fn show(&mut self, program: Program, cx: &mut Context<Self>) -> Result<()> {
        if let Some(view) = self.view() {
            return view.update(cx, |ui, cx| ui.update_program(program, cx));
        }
        let live = self
            .stream
            .as_mut()
            .ok_or(Error::Invalid("stream is closed"))?;
        let mut rt = Runtime::new(program)?;
        if let Some(saved) = &live.saved {
            rt.restore(saved.clone())?;
        }
        let ui = IntelligentUi::new(rt)?.with_language(self.language);
        let configure = live
            .configure
            .take()
            .ok_or(Error::Invalid("view already mounted"))?;
        live.saved = None;
        self.state = Self::ready(configure(ui), cx);
        cx.notify();
        Ok(())
    }

    fn fail(&mut self, error: Error, cx: &mut Context<Self>) -> Error {
        self.stream = None;
        self.state = BlockState::Failed(error.clone());
        cx.notify();
        error
    }

    /// Append UTF-8 body deltas. Incomplete lines are buffered. No external requests
    /// or actions are enabled until finish validates the complete program.
    pub fn push(&mut self, delta: &str, cx: &mut Context<Self>) -> Result<bool> {
        let live = self
            .stream
            .as_mut()
            .ok_or(Error::Invalid("stream is closed"))?;
        match live.decoder.push(delta) {
            Ok(false) => return Ok(false),
            Err(error) => return Err(self.fail(error, cx)),
            Ok(true) => {}
        }
        let Some(preview) = live.decoder.preview() else {
            return Ok(false);
        };
        self.show(preview, cx)?;
        Ok(true)
    }

    /// Mount the final frame in the existing entity. An invalid last statement
    /// removes the preview so no stale controls can be activated.
    pub fn finish(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let live = self
            .stream
            .as_mut()
            .ok_or(Error::Invalid("stream is closed"))?;
        let result = std::mem::take(&mut live.decoder)
            .finish()
            .and_then(|p| self.show(p, cx));
        self.stream = None;
        result.map_err(|e| self.fail(e, cx))
    }

    /// Call when a complete Markdown fence arrives. Retain the returned entity across renders.
    pub fn from_fence(
        info: &str,
        source: impl Into<String>,
        saved: Option<State>,
        language: Language,
        cx: &mut gpui::App,
    ) -> Option<Entity<Self>> {
        Self::from_fence_with(info, source, saved, language, |ui| ui, cx)
    }

    /// Configure theme, custom node rendering or opted-in host requests on
    /// the foreground thread before the first paint.
    pub fn from_fence_with(
        info: &str,
        source: impl Into<String>,
        saved: Option<State>,
        language: Language,
        configure: impl FnOnce(IntelligentUi) -> IntelligentUi + 'static,
        cx: &mut gpui::App,
    ) -> Option<Entity<Self>> {
        is_openui_fence(info).then(|| {
            let source = source.into();
            cx.new(|cx: &mut Context<Self>| {
                let parse = cx.background_spawn(async move { prepare(&source, saved) });
                let task = cx.spawn(async move |weak, cx| {
                    let result = parse.await;
                    // A removed message no longer owns a view to update.
                    if let Some(block) = weak.upgrade() {
                        block.update(cx, |this, cx| {
                            this.state = match result {
                                Ok(prepared) => Self::ready(
                                    configure(
                                        IntelligentUi::from_prepared(prepared)
                                            .with_language(language),
                                    ),
                                    cx,
                                ),
                                Err(error) => BlockState::Failed(error),
                            };
                            cx.notify();
                        });
                    }
                });
                Self {
                    language,
                    stream: None,
                    state: BlockState::Loading { _task: task },
                }
            })
        })
    }

    /// Available once the first frame has been prepared.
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
            BlockState::Waiting | BlockState::Loading { .. } => block.child(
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
