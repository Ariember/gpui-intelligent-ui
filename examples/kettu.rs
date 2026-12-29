//! Mount this once per complete (thread, message, block) in a Kettu view.
//! The shell already owns gpui_component::init and its Root window.
use gpui::{App, Context, Entity, EventEmitter, Render, Subscription, Window, div, prelude::*};
use gpui_intelligent_ui::{
    AnswerBlock, BlockEvent, Capabilities, Effect, HostEvent, Language, Prepared, PromptOptions,
    Result, State, SubmissionId, ToolSubmission, UiEvent,
};

/// Keep the originating message and this ID together until the host replies.
/// The parent must still validate fields and context against its own schema.
pub struct ExportRequest {
    pub id: SubmissionId,
    pub submission: ToolSubmission,
}

/// Example host. The parent decides whether a requested effect is permitted.
pub struct KettuMessage {
    block: Entity<AnswerBlock>,
    _events: [Subscription; 2],
    error: Option<String>,
}

impl EventEmitter<Effect> for KettuMessage {}
impl EventEmitter<ExportRequest> for KettuMessage {}

impl KettuMessage {
    pub fn from_fence(
        info: &str,
        body: &str,
        saved: Option<State>,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let block = AnswerBlock::from_fence(info, body, saved, Language::Chinese, cx)?;
        Some(Self::bind(block, cx))
    }

    /// Only the tool surface enables structured submissions. Ordinary chat
    /// messages keep the default capabilities even if their source uses @Submit.
    pub fn export_form(cx: &mut App) -> Entity<Self> {
        let block = AnswerBlock::from_fence_with(
            "openui",
            include_str!("programs/tool.oui"),
            None,
            Language::Chinese,
            |ui| ui.with_capabilities(export_capabilities()),
            cx,
        )
        .expect("known OpenUI fence");
        Self::bind(block, cx)
    }

    fn bind(block: Entity<AnswerBlock>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            let events = cx.subscribe(&block, |this, _, event: &BlockEvent, cx| {
                match &event.event {
                    UiEvent::Changed => {
                        // Read only the allowed fields when saving message state.
                        this.error = None;
                        cx.notify();
                    }
                    UiEvent::Effect(effect) => cx.emit(effect.clone()),
                    UiEvent::Query(query) => {
                        // Replace this branch with the host's authorized tool registry.
                        // Forward the original request even if the user switched messages.
                        let result = event.view.update(cx, |ui, cx| {
                            ui.resolve(query, Err("该消息未启用数据工具".to_owned()), cx)
                        });
                        if let Err(err) = result {
                            this.error = Some(err.to_string());
                            cx.notify();
                        }
                    }
                    // The view already displays validation and rendering errors.
                    UiEvent::Error(_) => {}
                    // Both host services are opt-in and are disabled in this example.
                    UiEvent::Image(_) | UiEvent::Map(_) => {}
                }
            });
            let host = cx.subscribe(&block, |_, block, event: &HostEvent, cx| {
                match event {
                    HostEvent::Submit { id, submission } if submission.action_id == "export" => {
                        cx.emit(ExportRequest {
                            id: *id,
                            submission: submission.clone(),
                        });
                    }
                    HostEvent::Submit { id, .. } => {
                        block.update(cx, |b, cx| {
                            b.finish_submission(*id, Err("未授权的操作".into()), cx)
                        });
                    }
                    HostEvent::Resized(_) => cx.notify(),
                    // The block displays preparation errors. No resource gestures are enabled.
                    _ => {}
                }
            });
            Self {
                block,
                _events: [events, host],
                error: None,
            }
        })
    }

    /// Call on the original message only, after the host has authorized and
    /// completed the operation. Return false for expired or duplicate replies.
    pub fn finish_export(
        &self,
        id: SubmissionId,
        reply: std::result::Result<(), String>,
        cx: &mut App,
    ) -> bool {
        self.block
            .update(cx, |block, cx| block.finish_submission(id, reply, cx))
    }

    pub fn saved_fields(&self, keys: &[&str], cx: &App) -> Option<State> {
        let view = self.block.read(cx).view()?;
        let state = view.read(cx).runtime().state();
        Some(
            keys.iter()
                .filter_map(|&key| state.get(key).cloned().map(|value| (key.to_owned(), value)))
                .collect(),
        )
    }
}

impl Render for KettuMessage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(self.block.clone())
            .when_some(self.error.clone(), |el, err| el.child(err))
    }
}

fn export_capabilities() -> Capabilities {
    Capabilities {
        tool_submit: true,
        ..Default::default()
    }
}

fn main() -> Result<()> {
    let answer = Prepared::parse(include_str!("programs/packing.oui"))?;
    let form = Prepared::parse(include_str!("programs/tool.oui"))?;
    let options = PromptOptions::default();
    let prompt = options.for_host(export_capabilities());
    let mut count = 0;
    answer.document().root.visit(&mut |_| count += 1);
    form.document().root.visit(&mut |_| count += 1);
    println!(
        "OpenUI · 聊天和工具示例共 {count} 个节点，精简提示词 {} 字节",
        prompt.compact().len()
    );
    Ok(())
}

#[cfg(all(test, feature = "visual-tests"))]
#[test]
fn mounts_only_openui_and_isolates_messages() {
    use gpui::TestAppContext;
    use gpui_intelligent_ui::Value;
    use std::{cell::Cell, rc::Rc};

    let app = TestAppContext::single();
    let src = "root=Checkbox($ok,\"Done\")\n$ok=false";
    let (a, b) = app.update(|cx| {
        assert!(AnswerBlock::from_fence("ui stats", src, None, Language::Chinese, cx).is_none());
        let mut saved = State::new();
        saved.insert("ok".into(), Value::Bool(true));
        (
            AnswerBlock::from_fence("openui", src, Some(saved), Language::Chinese, cx).unwrap(),
            AnswerBlock::from_fence("openui-lang", src, None, Language::Chinese, cx).unwrap(),
        )
    });
    app.run_until_parked();
    let changes = Rc::new(Cell::new(0));
    let sink = changes.clone();
    let _subscription = app.update(|cx| {
        cx.subscribe(&a, move |_, event: &BlockEvent, _| {
            if matches!(event.event, UiEvent::Changed) {
                sink.set(sink.get() + 1);
            }
        })
    });
    app.update(|cx| {
        let view = |entity: &Entity<AnswerBlock>| entity.read(cx).view().expect("ready").clone();
        let (first, second) = (view(&a), view(&b));
        assert_eq!(first.read(cx).runtime().state()["ok"], true);
        assert_eq!(second.read(cx).runtime().state()["ok"], false);
        first.update(cx, |v, cx| v.set("ok", false.into(), cx).unwrap());
        second.update(cx, |v, cx| v.set("ok", true.into(), cx).unwrap());
        assert_eq!(first.read(cx).runtime().state()["ok"], false);
    });
    app.run_until_parked();
    assert_eq!(changes.get(), 1);
}

#[cfg(all(test, feature = "visual-tests"))]
#[test]
fn kettu_host_routes_clicks_and_saves_only_requested_keys() {
    use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};
    use gpui_component::Root;
    use gpui_intelligent_ui::QueryStatus;
    use std::{cell::RefCell, rc::Rc};

    let mut app = TestAppContext::single();
    app.update(gpui_component::init);
    let effects = Rc::new(RefCell::new(Vec::new()));
    let sink = effects.clone();
    let handle=app.open_window(size(px(540.),px(680.)),|window,cx|{
        let source=r#"root=Col([Checkbox($selected,"Selected"),Text(q.title),Button("Ask",@ToAssistant($selected ? "Picked" : "Empty"))])
$selected=false
$draft="Unsubmitted"
q=Query("unregistered",{},{title:"Waiting"})"#;
        let msg=KettuMessage::from_fence("openui",source,None,cx).unwrap();
        cx.subscribe(&msg,move |_,_,e:&Effect,_|sink.borrow_mut().push(e.clone())).detach();
        Root::new(msg,window,cx)
    });
    let msg = app.read(|cx| {
        handle
            .read(cx)
            .unwrap()
            .view()
            .clone()
            .downcast::<KettuMessage>()
            .unwrap()
    });
    let mut scene = VisualTestContext::from_window(handle.into(), &app);
    for _ in 0..3 {
        scene.run_until_parked();
        scene.update(|window, cx| window.draw(cx).clear(cx));
    }
    assert!(effects.borrow().is_empty());
    scene.update(|_, cx| {
        let block = msg.read(cx).block.read(cx);
        let query = &block.view().unwrap().read(cx).document().queries[0];
        assert!(matches!(&query.1,QueryStatus::Failed(s) if s=="该消息未启用数据工具"));
    });
    for id in ["root.0", "root.2"] {
        let center = scene.debug_bounds(id).unwrap().center();
        scene.simulate_click(center, Modifiers::default());
        scene.run_until_parked();
        scene.update(|window, cx| window.draw(cx).clear(cx));
    }
    assert!(matches!(&effects.borrow()[..],[Effect::ToAssistant{message,..}] if message=="Picked"));
    let snapshot = scene.update(|_, cx| msg.read(cx).saved_fields(&["selected"], cx).unwrap());
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot["selected"], true);
}

#[cfg(all(test, feature = "visual-tests"))]
#[test]
fn invalid_answer_keeps_a_diagnostic_and_no_interactive_view() {
    let app = gpui::TestAppContext::single();
    let block = app.update(|cx| {
        AnswerBlock::from_fence("openui", "root=Text(", None, Language::Chinese, cx).unwrap()
    });
    app.run_until_parked();
    app.read(|cx| {
        assert!(block.read(cx).view().is_none());
        assert!(matches!(
            block.read(cx).error(),
            Some(gpui_intelligent_ui::Error::Syntax { line: 1, .. })
        ));
    });
}
