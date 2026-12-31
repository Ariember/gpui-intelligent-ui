#![cfg(all(feature = "visual-tests", debug_assertions))]

use gpui::{
    AppContext, Bounds, Entity, KeyUpEvent, Keystroke, Modifiers, Pixels, TestAppContext,
    VisualTestContext, point, px, size,
};
use gpui_component::Root;
use gpui_intelligent_ui::{Effect, Error, IntelligentUi, Language, QueryStatus, UiEvent, Value};
use serde_json::json;
use std::{cell::RefCell, rc::Rc};

struct Scene {
    cx: VisualTestContext,
    ui: Entity<IntelligentUi>,
    events: Rc<RefCell<Vec<UiEvent>>>,
}

impl Scene {
    fn new(src: &str, width: f32) -> Self {
        Self::with_images(src, width, false)
    }

    fn with_images(src: &str, width: f32, enabled: bool) -> Self {
        Self::configured(src, width, |ui| {
            ui.with_image_requests(enabled).with_map_requests(enabled)
        })
    }

    fn configured(
        src: &str,
        width: f32,
        configure: impl FnOnce(IntelligentUi) -> IntelligentUi,
    ) -> Self {
        let mut app = TestAppContext::single();
        app.update(gpui_component::init);
        let events = Rc::new(RefCell::new(vec![]));
        let handle = app.open_window(size(px(width), px(1100.)), |window, cx| {
            let view = cx.new(|_| {
                configure(IntelligentUi::parse(src).unwrap())
                    .with_motion(false)
                    .with_language(Language::Chinese)
            });
            let sink = events.clone();
            cx.subscribe(&view, move |_, _, e: &UiEvent, _| {
                sink.borrow_mut().push(e.clone())
            })
            .detach();
            Root::new(view, window, cx)
        });
        let ui = app.read(|cx| {
            handle
                .read(cx)
                .unwrap()
                .view()
                .clone()
                .downcast::<IntelligentUi>()
                .unwrap()
        });
        let cx = VisualTestContext::from_window(handle.into(), &app);
        let mut scene = Self { cx, ui, events };
        scene.draw();
        scene
    }

    fn draw(&mut self) {
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
        self.cx.run_until_parked();
    }

    fn bounds(&mut self, key: &'static str) -> Bounds<Pixels> {
        self.cx
            .debug_bounds(key)
            .unwrap_or_else(|| panic!("no target for {key}"))
    }

    fn click(&mut self, key: &'static str) {
        let target = self.bounds(key).center();
        self.cx.simulate_click(target, Modifiers::default());
        self.draw();
    }

    fn state(&mut self, name: &str) -> Value {
        self.cx.update(|_, cx| {
            self.ui
                .read(cx)
                .runtime()
                .state()
                .get(name)
                .cloned()
                .unwrap_or_default()
        })
    }
}

#[test]
fn standalone_switch_only_requests_changes_from_enabled_clicks() {
    use gpui::{Context, IntoElement, Render, Window};
    use gpui_intelligent_ui::Switch;

    #[derive(Default)]
    struct Settings {
        checked: bool,
        disabled: bool,
        requests: Vec<bool>,
    }

    impl Render for Settings {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            Switch::new("alerts", "Alerts", self.checked)
                .description("Show notifications")
                .disabled(self.disabled)
                .with_palette(Palette::dark())
                .on_change(cx.listener(|this, next: &bool, _, _| this.requests.push(*next)))
        }
    }

    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|_, _| Settings::default());
    let render = |cx: &mut VisualTestContext, checked, disabled| {
        view.update(cx, |settings, cx| {
            settings.checked = checked;
            settings.disabled = disabled;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        cx.debug_bounds("alerts").unwrap().center()
    };
    let requests = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).requests.clone());

    let target = render(cx, false, false);
    assert!(requests(cx).is_empty());
    cx.simulate_click(target, Modifiers::default());
    cx.simulate_click(target, Modifiers::default());
    assert_eq!(requests(cx), [true, true]);

    let target = render(cx, true, true);
    cx.simulate_click(target, Modifiers::default());
    assert_eq!(requests(cx), [true, true]);

    let target = render(cx, true, false);
    assert_eq!(requests(cx), [true, true]);
    cx.simulate_click(target, Modifiers::default());
    assert_eq!(requests(cx), [true, true, false]);
}

#[test]
fn openui_switch_respects_disabled_scopes_and_silent_patches() {
    let mut scene = Scene::new(
        r#"root=Disabled($locked,[Switch($alerts,"Alerts","When a task finishes")])
$locked=true
$alerts=false"#,
        360.,
    );
    scene.click("root.0");
    assert_eq!(scene.state("alerts"), false);
    scene.patch(json!({"locked":false, "alerts":true}));
    assert!(scene.events.borrow().is_empty());

    scene.click("root.0");
    assert_eq!(scene.state("alerts"), false);
    assert!(matches!(
        scene.events.borrow().as_slice(),
        [UiEvent::Changed]
    ));
    scene.cx.simulate_keystrokes("space");
    scene.cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("space").unwrap(),
    });
    scene.draw();
    assert_eq!(scene.state("alerts"), true);
    assert!(matches!(
        scene.events.borrow().as_slice(),
        [UiEvent::Changed, UiEvent::Changed]
    ));
}

#[test]
fn answer_block_shares_its_frame_and_keeps_card_controls_live() {
    let mut app = TestAppContext::single();
    app.update(gpui_component::init);
    let handle = app.open_window(size(px(360.), px(600.)), |window, cx| {
        let block = AnswerBlock::from_fence(
            "openui",
            r#"root=Card([Button("Add",@Set($n,$n+1)),Card([Button("Inside")]),Progress("Done",$n,9)])
$n=7"#,
            None,
            Language::English,
            cx,
        )
        .unwrap();
        block.update(cx, |b, cx| b.set_options(ViewOptions::default(), cx).unwrap());
        Root::new(block, window, cx)
    });
    let mut cx = VisualTestContext::from_window(handle.into(), &app);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let add = cx.debug_bounds("root.0").unwrap();
    assert_eq!(add.left(), px(0.));
    assert_eq!(cx.debug_bounds("root.1.0").unwrap().left(), px(12.));
    let fill = cx.debug_bounds("root.2.fill").unwrap();
    assert_eq!(fill.size, size(px(280.), px(5.)));
    cx.simulate_click(add.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(cx.debug_bounds("root.2.fill").unwrap().size.width, px(320.));
}

#[test]
fn card_insets_follow_the_parent_and_respect_explicit_styles() {
    let mut scene = Scene::new(
        r#"root=Col([Card([Button("Outer"),Card([Button("Nested")]),Card([Button("Outline")],"outline",null,2)]), Card([Button("Sibling")]), Card([Button("Soft")],"soft")])"#,
        360.,
    );
    let outer = scene.bounds("root.0.0").left();
    assert_eq!(outer, px(17.)); // 16px padding and one outline
    assert_eq!(scene.bounds("root.0.1.0").left(), outer + px(12.));
    assert_eq!(scene.bounds("root.0.2.0").left(), outer + px(9.));
    assert_eq!(scene.bounds("root.1.0").left(), outer);
    assert_eq!(scene.bounds("root.2.0").left(), px(16.));

    let mut framed = Scene::configured(
        r#"root=Card([Button("First"),Button("Second")],null,2,3)"#,
        360.,
        |ui| ui.with_host_frame(true),
    );
    let first = framed.bounds("root.0");
    assert_eq!(first.left(), px(12.));
    assert_eq!(framed.bounds("root.1").top() - first.bottom(), px(8.));
}

#[test]
fn streaming_block_preserves_the_entity_and_finishes_strictly() {
    use gpui_intelligent_ui::{AnswerBlock, State};
    let app = TestAppContext::single();
    app.update(|cx| {
        let mut saved = State::new();
        saved.insert("n".into(), json!(4));
        let block = AnswerBlock::streaming("openui", Some(saved), Language::Chinese, cx).unwrap();
        block.update(cx, |block, cx| {
            assert!(!block.push("root=Col([a,b", cx).unwrap());
            assert!(block.view().is_none());
            assert!(block.push("])\na=Text(\"人数\"+$n)\n$n=2\n", cx).unwrap());
            let old = block.view().unwrap().clone();
            assert!(old.read(cx).document().partial);
            assert_eq!(old.read(cx).runtime().state()["n"], 4);
            old.update(cx, |view, cx| view.set("n", json!(9), cx).unwrap());
            block.push("b=Button(\"+\",@Set($n,$n+1))", cx).unwrap();
            block.finish(cx).unwrap();
            assert_eq!(block.view().unwrap().entity_id(), old.entity_id());
            assert!(!old.read(cx).document().partial);
            assert_eq!(old.read(cx).runtime().state()["n"], 9);
            assert!(block.push("more", cx).is_err());
        });
        let bad = AnswerBlock::streaming("oui", None, Language::Chinese, cx).unwrap();
        bad.update(cx, |b, cx| {
            b.push("root=Text(1)\nx=Bad(", cx).unwrap();
            assert!(matches!(b.finish(cx), Err(Error::Syntax { line: 2, .. })));
            assert!(b.view().is_none() && b.error().is_some());
        });
    });
}

#[test]
fn managed_queries_refresh_stop_on_removal_and_retry_only_on_request() {
    use gpui_intelligent_ui::Services;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let tools = Services::default()
        .query("data", move |args| {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            async move {
                assert_eq!(args["kind"], "today");
                if n == 0 {
                    Err("Try later".to_string())
                } else {
                    Ok(json!(n))
                }
            }
        })
        .unwrap();
    let mut scene = Scene::configured(
        r#"root=Col([Checkbox($show,"Show"),$show ? Text(q) : Text("None")])
$show=true
q=Query("data",{kind:"today"},0,2)"#,
        420.,
        |ui| ui.with_services(tools),
    );
    scene.draw();
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(scene.events.borrow().is_empty());
    scene
        .cx
        .background_executor
        .advance_clock(Duration::from_secs(3));
    scene.draw();
    assert_eq!(count.load(Ordering::SeqCst), 1);
    scene.click("query-retry-0");
    scene.draw();
    assert_eq!(
        scene
            .cx
            .update(|_, cx| scene.ui.read(cx).runtime().value("q").unwrap()),
        1
    );
    scene
        .cx
        .background_executor
        .advance_clock(Duration::from_secs(2));
    scene.draw();
    assert_eq!(count.load(Ordering::SeqCst), 3);
    scene.click("root.0");
    scene
        .cx
        .background_executor
        .advance_clock(Duration::from_secs(4));
    scene.draw();
    assert_eq!(count.load(Ordering::SeqCst), 3);
    scene.click("root.0");
    scene.draw();
    assert_eq!(count.load(Ordering::SeqCst), 4);
}

#[test]
fn click_changes_bound_state_and_emits_only_after_a_gesture() {
    let mut scene = Scene::new(
        r#"root=Col([Checkbox($checked,"Ready"), Button("Copy",@CopyToClipboard($checked ? "yes":"no")),Button("Send")])
$checked=false"#,
        420.,
    );
    assert!(scene.events.borrow().is_empty());
    scene.click("root.0");
    assert_eq!(scene.state("checked"), true);
    scene.click("root.1");
    scene.click("root.2");
    let events = scene.events.borrow();
    assert!(matches!(&events[0], UiEvent::Changed));
    assert!(matches!(&events[1],UiEvent::Effect(Effect::CopyToClipboard{text}) if text=="yes"));
    assert!(
        matches!(&events[2],UiEvent::Effect(Effect::ToAssistant{message,..}) if message=="Send")
    );
}

#[test]
fn form_controls_align_and_option_cards_keep_the_whole_hit_target() {
    let mut scene = Scene::new(
        r#"root=Card([Grid([Input($name),Select($topic,["A","B"]),DatePicker($date),Button("Apply")],4,140,3),RadioGroup($mode,[{value:"a",label:"First",description:"More details about this choice"},"Second"],"Mode","cards")])
$name=""
$topic="A"
$date="2027-01-15"
$mode="a""#,
        720.,
    );
    scene.draw();
    let input = scene.bounds("root.0.0");
    assert_eq!(input.size.height, px(36.));
    for key in ["root.0.1", "root.0.2", "root.0.3"] {
        let control = scene.bounds(key);
        assert_eq!(control.top(), input.top());
        assert_eq!(control.bottom(), input.bottom());
    }

    scene.cx.simulate_resize(size(px(390.), px(850.)));
    scene.draw();
    scene.draw();
    let first = scene.bounds("root.1.0");
    let second = scene.bounds("root.1.1");
    assert!(first.right() < second.left());
    assert_eq!(first.top(), second.top());
    assert_eq!(first.bottom(), second.bottom());
    scene.click("root.1.1");
    assert_eq!(scene.state("mode"), "Second");
    let detail = point(first.left() + px(24.), first.bottom() - px(17.));
    scene.cx.simulate_click(detail, Modifiers::default());
    scene.draw();
    assert_eq!(scene.state("mode"), "a");
}

#[test]
fn nested_table_fills_the_card_and_preserves_selection() {
    let mut scene = Scene::new(
        r#"root=Card([Button("Refresh"),Table(["Name"],[["One"],["Two"]],{selectable:"multi",rowIds:["a","b"]},$ids)])
$ids=[]"#,
        390.,
    );
    let row = scene.bounds("root.1.row.a");
    assert_eq!(row.left(), scene.bounds("root.0").left());
    assert_eq!(row.right(), px(390.) - row.left());
    scene.click("root.1.row.a");
    assert_eq!(scene.state("ids"), json!(["a"]));
    assert_eq!(row, scene.bounds("root.1.row.a"));
}

#[test]
fn grid_adapts_to_the_container_and_options_update() {
    let mut scene = Scene::new(
        r#"root=Col([Grid([Button("A"),Button("B")],2,200,3),SegmentedControl($mode,["A","B"]),Select($option,["C","D"])])
$mode="A"
$option="C""#,
        340.,
    );
    scene.draw();
    let a = scene.bounds("root.0.0");
    let b = scene.bounds("root.0.1");
    assert!(
        b.top() >= a.bottom(),
        "narrow grid should wrap: {a:?}, {b:?}"
    );
    scene.click("root.1.1");
    assert_eq!(scene.state("mode"), "B");
    scene.click("root.2");
    scene.click("root.2.1");
    assert_eq!(scene.state("option"), "D");
    scene.cx.simulate_resize(size(px(800.), px(800.)));
    scene.draw();
    scene.draw();
    assert_eq!(
        scene.bounds("root.0.0").top(),
        scene.bounds("root.0.1").top()
    );
}

#[test]
fn native_editors_sync_on_reset_and_repeated_input() {
    let mut scene = Scene::new(
        r#"root=Col([Input($title),TextArea($notes),Button("Clear",@Reset($title,$notes))])
$title=""
$notes="""#,
        480.,
    );
    scene.click("root.0");
    scene.cx.simulate_input("杭州");
    scene.draw();
    scene.cx.simulate_input("骑行");
    scene.draw();
    assert_eq!(scene.state("title"), "杭州骑行");
    scene.click("root.1");
    scene.cx.simulate_input("路线");
    scene.draw();
    assert_eq!(scene.state("notes"), "路线");
    scene.click("root.2");
    assert_eq!(scene.state("title"), "");
    assert_eq!(scene.state("notes"), "");
    scene.click("root.0");
    scene.cx.simulate_input("OK");
    scene.draw();
    assert_eq!(scene.state("title"), "OK");
}

#[test]
fn incomplete_number_cannot_submit_a_stale_or_empty_optional_value() {
    let mut scene = Scene::new(
        r#"root=Form([Input($price,null,"number"),Button("Send"),Button("Reset",@Reset($price))])
$price=null"#,
        460.,
    );
    scene.click("root.0");
    scene.cx.simulate_input("7");
    scene.draw();
    assert_eq!(scene.state("price"), 7);
    scene.cx.simulate_input("-");
    scene.draw();
    assert_eq!(scene.state("price"), Value::Null);
    scene.click("root.1");
    assert!(
        !scene
            .events
            .borrow()
            .iter()
            .any(|e| matches!(e, UiEvent::Effect(_)))
    );
    assert!(scene.events.borrow().iter().any(|e| matches!(e,
        UiEvent::Error(Error::Validation(v)) if v["price"] == "Enter a number"
    )));
    // The reset must discard the draft even though both model values are null.
    scene.click("root.2");
    scene.click("root.0");
    scene.cx.simulate_input("-3.5");
    scene.draw();
    assert_eq!(scene.state("price"), json!(-3.5));
    scene.click("root.1");
    assert!(matches!(scene.events.borrow().last(), Some(UiEvent::Effect(
        Effect::ToAssistant { form, .. })) if form["price"] == json!(-3.5)));
}

#[test]
fn countdown_pauses_resets_and_stops_when_hidden() {
    let mut scene = Scene::new(
        r#"root=Col([$show ? Timer($left,"Timer") : null, Checkbox($show,"Show")])
$left=3
$show=true"#,
        430.,
    );
    let advance = |scene: &mut Scene, seconds| {
        scene
            .cx
            .background_executor
            .advance_clock(std::time::Duration::from_secs(seconds));
        scene.cx.run_until_parked();
        scene.draw();
    };
    scene.click("root.0");
    advance(&mut scene, 1);
    assert_eq!(scene.state("left"), 2);
    scene.click("root.0");
    advance(&mut scene, 2);
    assert_eq!(scene.state("left"), 2);
    scene.click("root.0.reset");
    assert_eq!(scene.state("left"), 3);
    scene.click("root.0");
    scene.click("root.1");
    advance(&mut scene, 4);
    assert_eq!(scene.state("left"), 3);
    scene.click("root.1");
    scene.click("root.0");
    advance(&mut scene, 5);
    assert_eq!(scene.state("left"), 0);
}

#[test]
fn query_events_are_deduplicated_and_results_invalidate_the_frame() {
    let mut scene = Scene::new(
        r#"root=Col([Text(data.name),Text(data.name),Checkbox($active,"Active")])
data=Query("catalog",{active:$active},{name:"..."})
$active=true"#,
        400.,
    );
    scene.draw();
    let events = scene.events.borrow().clone();
    let [UiEvent::Query(first)] = events.as_slice() else {
        panic!("expected one request")
    };
    scene.cx.update(|_, cx| {
        scene.ui.update(cx, |ui, cx| {
            ui.resolve(first, Ok(json!({"name":"Kettu"})), cx).unwrap();
            assert_eq!(ui.document().root.nodes(0).next().unwrap().text(0), "Kettu");
            assert_eq!(ui.document().queries[0].1, QueryStatus::Ready);
        })
    });
    scene.draw();
    assert_eq!(scene.events.borrow().len(), 1);
    scene.click("root.2");
    assert!(
        matches!(scene.events.borrow().last(), Some(UiEvent::Query(new)) if new.args["active"] == false)
    );
    scene.cx.update(|_, cx| {
        scene.ui.update(cx, |ui, cx| {
            assert_eq!(ui.resolve(first, Ok(json!({})), cx), Err(Error::StaleQuery));
        })
    });
}

#[test]
fn slider_and_date_picker_use_real_hit_targets() {
    let mut scene = Scene::new(
        r#"root=Col([Slider($price,0,100,5,"Price"),DatePicker($date,"Date","2027-02-02","2027-02-28")])
$price=0
$date="2027-02-08""#,
        480.,
    );
    let bounds = scene.bounds("root.0");
    let pos = point(bounds.left() + bounds.size.width * 0.75, bounds.center().y);
    scene.cx.simulate_click(pos, Modifiers::default());
    scene.draw();
    assert_eq!(scene.state("price"), json!(75));
    scene.click("root.1");
    assert!(scene.cx.debug_bounds("root.1.1").is_none());
    scene.click("root.1.15");
    assert_eq!(scene.state("date"), "2027-02-15");
}

#[test]
fn floating_controls_do_not_shift_messages_and_dismiss_cleanly() {
    let mut scene = Scene::new(
        r#"root=Col([Select($s,["First","Second","Third"],"Pick"),Popover("More",[Text("Details"),Button("Add",@Set($count,$count+1))]),Button("Other",@Set($count,4))])
$s="First"
$count=0"#,
        372.,
    );
    let original = scene.bounds("root.2");
    scene.click("root.0");
    assert!(scene.cx.debug_bounds("root.0.panel").is_some());
    assert_eq!(scene.bounds("root.2"), original);
    scene.cx.simulate_keystrokes("down");
    scene.draw();
    assert_eq!(scene.state("s"), "Second");
    scene.cx.simulate_keystrokes("escape");
    scene.draw();
    assert!(scene.cx.debug_bounds("root.0.panel").is_none());
    scene.click("root.1.trigger-btn");
    scene.draw();
    assert_eq!(scene.bounds("root.2"), original);
    scene.click("root.1.details.1");
    assert_eq!(scene.state("count"), 1);
    scene.click("root.0");
    assert!(scene.cx.debug_bounds("root.1.panel").is_none());
    scene.click("root.0.2");
    assert_eq!(scene.state("s"), "Third");
    assert!(scene.cx.debug_bounds("root.0.panel").is_none());
}

#[test]
fn empty_calendar_opens_in_an_available_month() {
    let mut scene = Scene::new(
        r#"root=DatePicker($date,"Date","2084-02-20","2084-02-29")"#,
        320.,
    );
    scene.click("root");
    assert!(scene.cx.debug_bounds("root.19").is_none());
    assert!(scene.cx.debug_bounds("root.chevron-left").is_none());
    assert!(scene.cx.debug_bounds("root.chevron-right").is_none());
    scene.click("root.29");
    assert_eq!(scene.state("date"), "2084-02-29");
}

#[test]
fn map_pan_zoom_fit_and_expanded_view_preserve_selected_place() {
    use gpui::MouseButton;
    let mut scene = Scene::new(
        r#"root=Map([MapMarker("A",10,119),MapMarker("B",10,120),MapMarker("C",10,121)],true,$stop)
$stop="B""#,
        500.,
    );
    scene.draw();
    let a = scene.bounds("root.pin.1").center();
    let b = scene.bounds("root.pin.2").center();
    let pos = point(b.x, b.y + px(44.));
    let end = point(pos.x + px(47.), pos.y - px(20.));
    scene
        .cx
        .simulate_mouse_down(pos, MouseButton::Left, Modifiers::default());
    scene
        .cx
        .simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    scene
        .cx
        .simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    scene.draw();
    let moved = scene.bounds("root.pin.2").center();
    assert!((moved.x - b.x - px(47.)).abs() < px(1.) && (moved.y - b.y + px(20.)).abs() < px(1.));
    scene.click("root.fit");
    assert_eq!(scene.bounds("root.pin.1").center(), a);
    scene.click("root.in");
    assert!(scene.bounds("root.pin.1").center().x < a.x);
    scene.click("root.out");
    assert_eq!(scene.bounds("root.pin.1").center(), a);
    let small = scene.bounds("root.canvas");
    scene.click("root.expand");
    scene.draw();
    assert!(scene.bounds("root.canvas").size.height > small.size.height);
    scene.click("root.place.3");
    assert_eq!(scene.state("stop"), "C");
    scene.cx.simulate_keystrokes("escape");
    scene.draw();
    assert_eq!(scene.bounds("root.canvas").size.height, small.size.height);
    assert_eq!(scene.state("stop"), "C");
}

#[test]
fn keyboard_activation_and_map_selection() {
    let mut scene = Scene::new(
        r#"root=Col([Button("Add",@Set($n,$n+1)),Map([MapMarker("A",30,120),MapMarker("B",31,121)],true,$stop)])
$n=0
$stop="A""#,
        400.,
    );
    scene.click("root.0");
    assert_eq!(scene.state("n"), 1);
    scene.cx.simulate_keystrokes("enter");
    scene.cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
    });
    scene.draw();
    assert_eq!(scene.state("n"), 2);
    scene.click("root.1.pin.2");
    assert_eq!(scene.state("stop"), "B");
}

#[test]
fn every_upstream_view_draws_in_a_narrow_host() {
    let samples: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("fixtures/upstream.json")).unwrap();
    for (name, code) in samples {
        let mut scene = Scene::new(&code, 390.);
        scene.draw();
        assert!(
            !scene
                .events
                .borrow()
                .iter()
                .any(|e| matches!(e, UiEvent::Error(_))),
            "{name}"
        );
    }
}

#[test]
fn carousel_navigation_and_table_paging_keep_action_targets() {
    let mut carousel = Scene::new(
        r#"root=Carousel([Button("A"),Button("B"),Button("C")],240,2)"#,
        280.,
    );
    carousel.draw();
    assert!(carousel.cx.debug_bounds("root.prev").is_none());
    carousel.click("root.next");
    assert!(carousel.cx.debug_bounds("root.prev").is_some());
    carousel.click("root.prev");
    assert!(carousel.cx.debug_bounds("root.prev").is_none());
    carousel.click("root.0");
    assert!(
        matches!(carousel.events.borrow().last(),Some(UiEvent::Effect(
        Effect::ToAssistant{message,..})) if message=="A")
    );

    let mut table = Scene::new(
        r#"root=Table(["Index","Pick"],@Each(@Range(0,22),"i",[i,Button("Pick",@Set($chosen,i),null,null,"sm")]))"#,
        475.,
    );
    table.click("root.chevron-right");
    table.click("root.r20.c1");
    assert_eq!(table.state("chosen"), 20);
    table.click("root.chevron-left");
    table.click("root.r0.c1");
    assert_eq!(table.state("chosen"), 0);
}

#[test]
fn map_fits_host_routes_and_expires_requests_after_filtering() {
    use gpui_intelligent_ui::MapData;
    use std::sync::Arc;

    let src = r#"root=Map([MapMarker("A",10,1,"Food"),MapMarker("B",10,2,"Park")],true,$stop)"#;
    let local = Scene::new(src, 470.);
    assert!(local.events.borrow().is_empty());
    let mut scene = Scene::with_images(src, 470., true);
    scene.draw();
    let before = scene.bounds("root.pin.1").center().y;
    let events = scene.events.borrow().clone();
    let [UiEvent::Map(request)] = events.as_slice() else {
        panic!("expected a single map request");
    };
    assert_eq!(request.locations, vec![[1., 10.], [2., 10.]]);
    assert!(request.route);
    let layer = Arc::new(MapData {
        route: vec![[1., 10.], [1.5, 10.5], [2., 10.]],
        ..MapData::default()
    });
    scene.cx.update(|_, cx| {
        scene.ui.update(cx, |ui, cx| {
            ui.resolve_map(request, Ok(layer.clone()), cx).unwrap();
        })
    });
    scene.draw();
    assert!(scene.bounds("root.pin.1").center().y > before);
    scene.click("root.filter.1");
    assert!(scene.cx.debug_bounds("root.pin.2").is_none());
    assert!(matches!(scene.events.borrow().last(),
        Some(UiEvent::Map(request)) if !request.route && request.locations == vec![[1.,10.]]));
    scene.cx.update(|_, cx| {
        scene.ui.update(cx, |ui, cx| {
            assert_eq!(
                ui.resolve_map(request, Ok(layer), cx),
                Err(Error::Invalid("map request expired"))
            );
        })
    });
}

#[test]
fn chart_toggles_series_without_hiding_the_last_quantity() {
    let mut scene = Scene::new(
        r#"root=Chart("bar",[{x:"A",price:"¥2,360",stock:8},{x:"B",price:"¥1,200",stock:6}])"#,
        420.,
    );
    scene.bounds("root.shown.0");
    scene.bounds("root.shown.1");
    scene.click("root.series.0");
    assert!(scene.cx.debug_bounds("root.shown.0").is_none());
    scene.click("root.series.1");
    scene.bounds("root.shown.1");
    scene.click("root.series.0");
    scene.bounds("root.shown.0");
    scene.click("root.series.1");
    assert!(scene.cx.debug_bounds("root.shown.1").is_none());
}

#[test]
fn media_is_opt_in_bounded_and_scoped_to_active_content() {
    let program = r#"root=Col([Checkbox($show,"Show"),$show ? Image("https://example.org/1.jpg","A") : null,SearchImage("Lake"),SearchImage("Lake"),Image("file:///not-a-photo"),HtmlView("<p>Static</p>")])
$show=true"#;
    let disabled = Scene::new(program, 460.);
    assert!(disabled.events.borrow().is_empty());
    let mut scene = Scene::with_images(program, 460., true);
    let requests = scene.events.borrow().clone();
    let [UiEvent::Image(url), UiEvent::Image(search)] = requests.as_slice() else {
        panic!("two unique requests expected")
    };
    scene.cx.update(|_, cx| {
        scene.ui.update(cx, |ui, cx| {
            ui.resolve_image(search, Err("Not available".into()), cx)
                .unwrap();
        })
    });
    scene.draw();
    assert_eq!(scene.events.borrow().len(), 2);
    scene.click("root.0");
    scene.cx.update(|_, cx| {
        scene.ui.update(cx, |ui, cx| {
            assert_eq!(
                ui.resolve_image(url, Err("Offline".into()), cx),
                Err(Error::Invalid("image request expired"))
            );
        })
    });
    let many = Scene::with_images(
        r#"root=Col(@Each(@Range(0,50),"i",SearchImage("City " + i)))"#,
        420.,
        true,
    );
    assert_eq!(
        many.events
            .borrow()
            .iter()
            .filter(|e| matches!(e, UiEvent::Image(_)))
            .count(),
        32
    );
}

use gpui_intelligent_ui::{
    AnswerBlock, Capabilities, HostEvent, Palette, PatchError, State, SubmissionState, ViewOptions,
};

impl Scene {
    fn host_events(&mut self) -> Rc<RefCell<Vec<HostEvent>>> {
        let events = Rc::new(RefCell::new(vec![]));
        let sink = events.clone();
        self.cx.update(|_, cx| {
            cx.subscribe(&self.ui, move |_, event: &HostEvent, _| {
                sink.borrow_mut().push(event.clone())
            })
            .detach();
        });
        events
    }

    fn options(&mut self, update: impl FnOnce(&mut ViewOptions)) {
        self.cx.update(|_, cx| {
            self.ui.update(cx, |ui, cx| {
                let mut options = ui.options();
                update(&mut options);
                ui.set_options(options, cx).unwrap();
            })
        });
        self.draw();
    }

    fn patch(&mut self, value: Value) {
        self.cx.update(|_, cx| {
            self.ui.update(cx, |ui, cx| {
                ui.apply_patch(ui.revision(), value.as_object().unwrap().clone(), cx)
                    .unwrap();
            })
        });
        self.draw();
    }
}

const TOOL_FORM: &str = r#"root=Form([Input($who,"","text","Name",{required:true}),Switch($ok,"Ready"),Button("Run",@Submit("export",{source:"report"}),null,null,null,null,!$ok)])
$ok=false
$who=""
$secret="private""#;

#[test]
fn cloned_runtime_mounts_have_independent_revisions() {
    let runtime = gpui_intelligent_ui::Runtime::parse("root = Text(\"hello\")").unwrap();
    let first = IntelligentUi::new(runtime.clone()).unwrap();
    let second = IntelligentUi::new(runtime).unwrap();
    assert_ne!(first.revision(), second.revision());
}

fn allow_submit(ui: IntelligentUi) -> IntelligentUi {
    ui.with_capabilities(Capabilities {
        tool_submit: true,
        ..Default::default()
    })
}

#[test]
fn tool_form_is_gated_validated_and_retry_is_a_distinct_gesture() {
    let mut disabled = Scene::new(TOOL_FORM, 400.);
    let events = disabled.host_events();
    disabled.patch(json!({"ok":true,"who":"Ada"}));
    disabled.click("root.2");
    assert!(
        !events
            .borrow()
            .iter()
            .any(|evt| matches!(evt, HostEvent::Submit { .. }))
    );
    assert!(disabled.events.borrow().is_empty());

    let mut scene = Scene::configured(TOOL_FORM, 400., allow_submit);
    let host = scene.host_events();
    let requests = || {
        host.borrow()
            .iter()
            .filter_map(|evt| {
                if let HostEvent::Submit { id, submission } = evt {
                    assert_eq!(submission.action_id, "export");
                    assert_eq!(json!(submission.fields), json!({"ok":true,"who":"Ada"}));
                    assert_eq!(submission.context, Some(json!({"source":"report"})));
                    Some(*id)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    scene.click("root.2");
    assert!(scene.events.borrow().is_empty());
    scene.click("root.1");
    scene.click("root.2");
    assert!(
        matches!(scene.events.borrow().last(),Some(UiEvent::Error(Error::Validation(e))) if e.contains_key("who"))
    );
    assert!(requests().is_empty());
    scene.click("root.0");
    scene.cx.simulate_input("Ada");
    scene.draw();
    scene.click("root.2");
    let first = requests()[0];
    scene.click("root.2");
    scene.click("root.1");
    assert_eq!(scene.state("ok"), true);
    assert_eq!(requests(), [first]);
    disabled.cx.update(|_, cx| {
        disabled.ui.update(cx, |ui, cx| {
            assert!(!ui.finish_submission(first, Ok(()), cx));
        })
    });
    scene.cx.update(|_, cx| {
        scene.ui.update(cx, |ui, cx| {
            assert_eq!(ui.submission_state(), &SubmissionState::Pending(first));
            assert!(ui.finish_submission(first, Err("Temporary failure".into()), cx));
            assert_eq!(
                ui.submission_state(),
                &SubmissionState::Failed("Temporary failure".into())
            );
        })
    });
    scene.draw();
    assert_eq!(scene.state("who"), "Ada");
    scene.click("root.2");
    let second = requests()[1];
    assert_ne!(first, second);
    scene.cx.update(|_, cx| {
        scene.ui.update(cx, |ui, cx| {
            assert!(!ui.finish_submission(first, Ok(()), cx));
            assert!(ui.finish_submission(second, Ok(()), cx));
            assert!(!ui.finish_submission(second, Err("late".into()), cx));
            assert_eq!(ui.submission_state(), &SubmissionState::Succeeded);
        })
    });
    scene.draw();
    scene.click("root.2");
    scene.click("root.1");
    assert_eq!(scene.state("ok"), true);
    assert_eq!(requests(), [first, second]);
    assert!(
        !scene
            .events
            .borrow()
            .iter()
            .any(|e| matches!(e, UiEvent::Effect(_)))
    );
}

#[test]
fn appearance_updates_preserve_editing_and_patches_never_echo() {
    let mut scene = Scene::new(
        r#"root=Col([Input($text),Checkbox($ok,"Ready"),Button("Ask"),Text($text)])
$text=""
$ok=false"#,
        440.,
    );
    let host = scene.host_events();
    scene.click("root.0");
    scene.cx.simulate_input("杭州");
    scene.draw();
    let height = scene.bounds("root.1").size.height;
    let before = scene.cx.update(|_, cx| scene.ui.read(cx).revision());
    scene.options(|o| {
        o.font_size = 18.;
        o.language = Language::English;
        o.palette = Some(Palette::dark());
        o.scale = 1.3;
    });
    scene.draw();
    assert!(scene.bounds("root.1").size.height > height);
    assert!(
        host.borrow()
            .iter()
            .any(|e| matches!(e,HostEvent::Resized(s) if s.height>px(0.)))
    );
    scene.events.borrow_mut().clear();
    scene.patch(json!({"ok":true}));
    assert!(scene.events.borrow().is_empty());
    scene.cx.simulate_input("西湖");
    scene.draw();
    assert_eq!(scene.state("text"), "杭州西湖");
    scene.cx.update(|_, cx| {
        scene.ui.update(cx, |ui, cx| {
            assert_eq!(
                ui.apply_patch(before, State::new(), cx),
                Err(PatchError::Stale)
            );
            assert!(!ui.summary().contains("西湖"));
        })
    });
    scene.events.borrow_mut().clear();
    for pending in [false, true] {
        scene.options(|o| {
            o.read_only = !pending;
            o.pending = pending;
        });
        scene.click("root.1");
        scene.click("root.2");
        assert_eq!(scene.state("ok"), true);
        assert!(scene.events.borrow().is_empty());
    }
    scene.options(|o| {
        o.pending = false;
        o.read_only = false;
    });
    scene.click("root.1");
    assert_eq!(scene.state("ok"), false);
}

#[test]
fn table_selection_survives_sort_search_filter_paging_and_patches() {
    let mut scene = Scene::new(
        r#"root=Table([{key:"name",label:"Name"},{key:"cost",numeric:true,format:"currency"},{key:"status",format:"status",badges:{ok:"success"}}],rows,{searchable:true,filters:[{key:"status",label:"Ready",value:"ok"}],pageSize:2,selectable:"multi"},$ids)
rows=[{id:"a",name:"Ada",cost:10,status:"ok"},{id:"b",name:"Bob",cost:2,status:"new"},{id:"c",name:"Cam",cost:2,status:"ok"}]
$ids=[]"#,
        456.,
    );
    scene.click("root.row.a");
    scene.click("root.sort.1");
    assert!(scene.bounds("root.row.b").top() < scene.bounds("root.row.c").top());
    assert!(scene.cx.debug_bounds("root.row.a").is_none());
    scene.click("root.row.c");
    scene.click("root.chevron-right");
    assert!(scene.cx.debug_bounds("root.row.a").is_some());
    scene.click("root.filter.1");
    assert!(scene.cx.debug_bounds("root.row.b").is_none());
    assert_eq!(scene.state("ids"), json!(["a", "c"]));
    scene.click("root.search");
    scene.cx.simulate_input("CAM");
    scene.draw();
    assert!(scene.cx.debug_bounds("root.row.a").is_none());
    assert!(scene.cx.debug_bounds("root.row.c").is_some());
    scene.options(|o| o.language = Language::English);
    scene.patch(json!({"ids":["b","c"]}));
    assert!(scene.cx.debug_bounds("root.row.a").is_none());
    scene.click("root.row.c");
    assert_eq!(scene.state("ids"), json!(["b"]));
    assert_eq!(
        scene
            .events
            .borrow()
            .iter()
            .filter(|e| matches!(e, UiEvent::Changed))
            .count(),
        3
    );
}

#[test]
fn chart_and_single_select_table_share_ids_in_both_directions() {
    let mut scene = Scene::new(
        r#"root=Col([Table([{key:"name",label:"Name"}],rows,{selectable:"single"},$id),Chart("column",rows,"name",["sales"],null,false,180,{idKey:"id",unit:"k",target:5,baseline:1,highlight:"a"},$id)])
rows=[{id:"a",name:"North",sales:3},{id:"b",name:"West",sales:7},{id:"c",name:"East",sales:2}]
$id=null"#,
        460.,
    );
    scene.click("root.0.row.a");
    assert!(scene.cx.debug_bounds("root.1.selected.0").is_some());
    scene.click("root.1.plot");
    assert_eq!(scene.state("id"), "b");
    scene.patch(json!({"id":"c"}));
    assert!(scene.cx.debug_bounds("root.1.selected.2").is_some());
    scene.options(|o| o.read_only = true);
    scene.click("root.1.plot");
    scene.click("root.0.row.a");
    assert_eq!(scene.state("id"), "c");
}

#[test]
fn background_stream_coalesces_and_rebases_without_replacing_the_view() {
    let app = TestAppContext::single();
    let block = app.update(|cx| {
        let b = AnswerBlock::streaming_background("openui", None, Language::English, cx).unwrap();
        b.update(cx, |b, cx| {
            b.set_options(
                ViewOptions {
                    language: Language::Chinese,
                    read_only: true,
                    ..Default::default()
                },
                cx,
            )
            .unwrap();
            b.push("root=Col([Input($title),result])\n", cx).unwrap();
            b.push("$title=\"first\"\n", cx).unwrap();
        });
        b
    });
    app.run_until_parked();
    let original = app.update(|cx| {
        block.update(cx, |b, cx| {
            let view = b.view().unwrap().clone();
            assert!(view.read(cx).document().partial);
            assert!(view.read(cx).options().read_only);
            b.push("result=Text($title)\n", cx).unwrap();
            b.apply_patch(
                b.revision(cx).unwrap(),
                json!({"title":"updated"}).as_object().unwrap().clone(),
                cx,
            )
            .unwrap();
            b.finish(cx).unwrap();
            assert!(b.finish(cx).is_err());
            view
        })
    });
    app.run_until_parked();
    app.read(|cx| {
        assert_eq!(
            block.read(cx).view().unwrap().entity_id(),
            original.entity_id()
        );
        let ui = original.read(cx);
        assert!(!ui.document().partial);
        assert_eq!(
            ui.document().root.nodes(0).last().unwrap().text(0),
            "updated"
        );
        assert_eq!(ui.options().language, Language::Chinese);
    });
    let bad = app.update(|cx| {
        let b = AnswerBlock::streaming_background("oui", None, Language::English, cx).unwrap();
        b.update(cx, |b, cx| {
            b.push("root=Button(\"Ask\")\nlate=Text(", cx).unwrap();
            b.finish(cx).unwrap();
        });
        b
    });
    app.run_until_parked();
    app.read(|cx| {
        assert!(bad.read(cx).view().is_none());
        assert!(matches!(
            bad.read(cx).error(),
            Some(Error::Syntax { line: 2, .. })
        ));
    });
}

#[test]
fn previews_disable_submissions_links_and_background_requests_until_finished() {
    let src = r#"root=Form([Button("Go",@Submit("run")),Button("Send"),Link("Site","https://example.com"),Image("https://example.com/image.png","Demo"),Text(q)])
q=Query("read",{},"waiting")
"#;
    let mut stream = gpui_intelligent_ui::Stream::default();
    stream.push(src).unwrap();
    let rt = gpui_intelligent_ui::Runtime::new(stream.preview().unwrap()).unwrap();
    let mut scene = Scene::configured("root=Text(1)", 470., |_| {
        allow_submit(IntelligentUi::new(rt).unwrap()).with_image_requests(true)
    });
    let host = scene.host_events();
    for key in ["root.0", "root.1", "root.2"] {
        scene.click(key);
    }
    assert!(scene.events.borrow().is_empty());
    assert!(
        !host
            .borrow()
            .iter()
            .any(|e| matches!(e, HostEvent::Submit { .. }))
    );
    scene.cx.update(|_, cx| {
        scene.ui.update(cx, |ui, cx| {
            ui.update_program(stream.finish().unwrap(), cx).unwrap()
        })
    });
    scene.draw();
    assert!(
        scene
            .events
            .borrow()
            .iter()
            .any(|e| matches!(e, UiEvent::Query(_)))
    );
    assert!(
        scene
            .events
            .borrow()
            .iter()
            .any(|e| matches!(e, UiEvent::Image(_)))
    );
    scene.click("root.0");
    assert!(
        host.borrow()
            .iter()
            .any(|e| matches!(e, HostEvent::Submit { .. }))
    );
}

#[test]
fn conditional_inputs_and_controls_only_change_enabled_bindings() {
    let mut scene = Scene::new(
        r#"root=Col([Tabs($mode,[{label:"Team",value:"team"},"Solo"]),Switch($edit,"Edit"),Disabled(!$edit,[CheckboxGroup($channels,["email","chat"],"Delivery")]),$mode=="team"?Button("Team"):null])
$mode="Solo"
$edit=false
$channels=[]"#,
        330.,
    );
    assert!(scene.cx.debug_bounds("root.3").is_none());
    scene.click("root.2.0.0");
    assert_eq!(scene.state("channels"), json!([]));
    scene.click("root.0.0");
    assert_eq!(scene.state("mode"), "team");
    assert!(scene.cx.debug_bounds("root.3").is_some());
    scene.click("root.1");
    scene.click("root.2.0.0");
    scene.click("root.2.0.1");
    scene.click("root.2.0.0");
    assert_eq!(scene.state("channels"), json!(["chat"]));
}

#[test]
fn opaque_resources_never_generate_url_requests_and_require_opt_in_for_gestures() {
    use std::sync::Arc;
    let source = r#"root=Col([Gallery(images,100),ImageCompare(images,120),FileLink("View file","item",7)])
images=[{id:"a",caption:"Bridge"},{id:"b",caption:"Bay"}]"#;
    let image = Arc::new(gpui::Image::from_bytes(
        gpui::ImageFormat::Svg,
        include_bytes!("../examples/gallery/art/bridge.svg").to_vec(),
    ));
    let mut scene = Scene::configured(source, 450., |ui| {
        ui.with_image_requests(true)
            .with_resource("a", image)
            .unwrap()
    });
    let host = scene.host_events();
    assert!(scene.cx.debug_bounds("root.0.image.0").is_none());
    scene.cx.update(|_, cx| {
        scene.ui.update(cx, |ui, cx| {
            ui.set_capabilities(
                Capabilities {
                    resources: true,
                    lightbox: true,
                    file_links: true,
                    ..Default::default()
                },
                cx,
            );
            ui.set_resource("b", Err("Unavailable".into()), cx).unwrap();
        })
    });
    scene.draw();
    assert!(scene.cx.debug_bounds("root.0.image.1").is_none());
    scene.click("root.1.mode.1");
    scene.click("root.1.image.0");
    scene.click("root.2");
    assert!(
        host.borrow()
            .iter()
            .any(|e| matches!(e,HostEvent::Lightbox{resource_id} if resource_id=="a"))
    );
    assert!(
        host.borrow().iter().any(
            |e| matches!(e,HostEvent::OpenFile{resource_id,line:Some(7)} if resource_id=="item")
        )
    );
    assert!(scene.events.borrow().is_empty());
}
