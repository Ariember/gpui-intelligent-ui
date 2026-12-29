use gpui_intelligent_ui::{
    Component as C, Effect, Error, Node, Program, QueryStatus, Runtime, Stream, Value,
};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

fn programs() -> BTreeMap<String, String> {
    serde_json::from_str(include_str!("fixtures/upstream.json")).unwrap()
}

fn find(ui: &Runtime, kind: C, label: &str) -> Node {
    let mut found = None;
    ui.render().unwrap().root.visit(&mut |n| {
        if found.is_none() && n.kind == kind && (label.is_empty() || n.string(0) == label) {
            found = Some(n.clone());
        }
    });
    found.unwrap_or_else(|| panic!("missing {kind:?} {label}"))
}

#[test]
fn gallery_programs_evaluate() {
    let mut seen = HashSet::new();
    let mut errors = vec![];
    let mut samples = programs();
    assert_eq!(samples.len(), 44);
    for (name, source) in [
        (
            "dashboard",
            include_str!("../examples/programs/dashboard.oui"),
        ),
        ("table", include_str!("../examples/programs/table.oui")),
        ("tool", include_str!("../examples/programs/tool.oui")),
        (
            "timeline",
            include_str!("../examples/programs/timeline.oui"),
        ),
        ("compare", include_str!("../examples/programs/compare.oui")),
        ("studio", include_str!("../examples/programs/studio.oui")),
    ] {
        assert!(
            samples
                .insert(format!("native-{name}"), source.into())
                .is_none()
        );
    }
    for (name, src) in samples {
        match Runtime::parse(&src).and_then(|ui| ui.render()) {
            Ok(doc) => {
                doc.root.visit(&mut |n| {
                    seen.insert(n.kind);
                });
                if !doc.warnings.is_empty() {
                    errors.push(format!("{name}: {:?}", doc.warnings));
                }
            }
            Err(err) => errors.push(format!("{name}: {err}")),
        }
    }
    assert!(errors.is_empty(), "{errors:#?}");
    assert_eq!(
        seen.len(),
        C::ALL.len(),
        "missing {:?}",
        C::ALL
            .iter()
            .filter(|c| !seen.contains(c))
            .collect::<Vec<_>>()
    );
}

#[test]
fn every_upstream_answer_streams_one_declaration_at_a_time() {
    let mut failures = Vec::new();
    for (name, source) in programs() {
        let mut stream = Stream::default();
        let mut ui: Option<Runtime> = None;
        for (i, line) in source.lines().enumerate() {
            if stream.push(line).unwrap() {
                panic!("a fragment should not commit a declaration");
            }
            stream.push("\n").unwrap();
            let Some(program) = stream.preview() else {
                continue;
            };
            let next = match &mut ui {
                Some(runtime) => runtime.update_program(program),
                None => Runtime::new(program).map(|value| ui = Some(value)),
            };
            match next.and_then(|_| ui.as_ref().unwrap().render()) {
                Ok(doc) => assert!(doc.partial),
                Err(err) => {
                    failures.push(format!("{name} line {}: {err}", i + 1));
                    continue;
                }
            }
        }
        let final_program = stream.finish().unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut ui = ui.expect("sample has a root");
        ui.update_program(final_program).unwrap();
        assert!(!ui.render().unwrap().partial);
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn partial_program_never_activates_an_unfinished_button() {
    let mut stream = Stream::default();
    stream.push("root=Button(\"Send\",action)\n").unwrap();
    let mut ui = Runtime::new(stream.preview().unwrap()).unwrap();
    let doc = ui.render().unwrap();
    assert!(matches!(
        ui.activate(&doc.root, None),
        Err(Error::Invalid(_))
    ));
    stream.push("action=@Set($x,2)").unwrap();
    ui.update_program(stream.finish().unwrap()).unwrap();
    assert!(
        ui.activate(&ui.render().unwrap().root, None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(ui.state()["x"], 2);
}

#[test]
fn fenced_chat_preserves_utf8_and_rejects_extra_text() {
    let mut stream = Stream::default();
    for ch in "\x60\x60\x60openui\r\nroot=Text(\"杭州\\n🌉\")\r\n\x60\x60\x60".chars() {
        stream.push(&ch.to_string()).unwrap();
    }
    let ui = Runtime::new(stream.finish().unwrap()).unwrap();
    assert_eq!(ui.render().unwrap().root.text(0), "杭州\n🌉");
    assert!(Program::parse("\x60\x60\x60openui\nroot=Text(1)").is_err());
    assert!(Program::parse("\x60\x60\x60openui\nroot=Text(1)\n\x60\x60\x60\nmore").is_err());
}

#[test]
fn progressive_answer_keeps_user_input() {
    let mut stream = Stream::default();
    stream
        .push("root = Col([heading, body])\nheading = Title(\"Total\")\n")
        .unwrap();
    let mut ui = Runtime::new(stream.preview().unwrap()).unwrap();
    assert_eq!(ui.render().unwrap().root.nodes(0).count(), 1);
    ui.set("x", json!(6)).unwrap();
    stream.push("body = Text($x * 2 + \"元\")\n$x = 3").unwrap();
    ui.update_program(stream.finish().unwrap()).unwrap();
    assert_eq!(find(&ui, C::Text, "").string(0), "12元");
    ui.reset("x");
    assert_eq!(find(&ui, C::Text, "").string(0), "6元");
}

#[test]
fn shopping_list_and_captured_loop_values() {
    let mut ui = Runtime::parse(&programs()["prompt-1"]).unwrap();
    ui.activate(&find(&ui, C::IconButton, "plus"), None)
        .unwrap();
    assert_eq!(ui.state()["guests"], 5);
    let row = find(&ui, C::Pressable, "");
    ui.activate(&row, None).unwrap();
    assert_eq!(ui.state()["got"], json!(["spaghetti"]));
    let effects = ui
        .activate(&find(&ui, C::Button, "Copy list"), None)
        .unwrap();
    assert_eq!(
        effects,
        vec![Effect::CopyToClipboard {
            text: "500 g spaghetti\n8 tomatoes\n100 g parmesan".into()
        }]
    );
    let snapshot = serde_json::to_string(ui.state()).unwrap();
    ui.reset_all();
    ui.restore(serde_json::from_str(&snapshot).unwrap())
        .unwrap();
    assert_eq!(ui.value("lines").unwrap()[0]["qty"], "500 g");
}

#[test]
fn nested_each_and_transactional_steps() {
    let mut ui = Runtime::parse(&programs()["bill"]).unwrap();
    let old = ui.value("subtotal").unwrap().as_f64().unwrap();
    ui.set("itemName", json!("Cake")).unwrap();
    ui.set("itemAmount", json!(13)).unwrap();
    ui.activate(&find(&ui, C::Button, "Add item"), None)
        .unwrap();
    assert_eq!(ui.value("subtotal").unwrap().as_f64(), Some(old + 13.));
    assert_eq!(ui.state()["itemAmount"], Value::Null);
    assert_eq!(ui.value("shares").unwrap().as_array().unwrap().len(), 4);
    let mut ui=Runtime::parse(r#"root = Button("Go", Action([@Set($x,$x+1),@Set($y,double),@ToAssistant("Next",{x:$x,y:$y})]))
$x = 1
double = $x*2"#).unwrap();
    let effects = ui.activate(&ui.render().unwrap().root, None).unwrap();
    assert_eq!(
        effects,
        vec![Effect::ToAssistant {
            message: "Next".into(),
            context: json!({"x":2,"y":4}),
            form: Default::default()
        }]
    );
}

#[test]
fn forms_are_scoped_and_validated() {
    let mut ui=Runtime::parse(r#"root = Col([Input($other),Form([Input($email,"Email","text",null,{required:true,email:true}),Checkbox($consent,"OK",false,{required:true}),Button("Submit")])])
$other="private""#).unwrap();
    let form = find(&ui, C::Form, "");
    let button = find(&ui, C::Button, "Submit");
    assert!(
        matches!(ui.activate(&button,Some(&form)),Err(Error::Validation(fields)) if fields.len()==2)
    );
    ui.set("email", json!("a@example.org")).unwrap();
    ui.set("consent", json!(true)).unwrap();
    let effects = ui.activate(&button, Some(&form)).unwrap();
    let Effect::ToAssistant { message, form, .. } = &effects[0] else {
        panic!()
    };
    assert_eq!(message, "Submit");
    assert_eq!(json!(form), json!({"email":"a@example.org","consent":true}));
}

#[test]
fn query_lifecycle_rejects_stale_replies() {
    let mut ui = Runtime::parse(&programs()["sales"]).unwrap();
    let doc = ui.render().unwrap();
    let (query, status) = &doc.queries[0];
    assert_eq!(status, &QueryStatus::Pending);
    assert_eq!(query.refresh_seconds, Some(300));
    ui.resolve(query,Ok(json!({"rows":[{"date":"2026-01-02","amount":123,"category":"Tools","region":"W","channel":"Web"}]}))).unwrap();
    assert_eq!(ui.value("last7").unwrap(), 123);
    assert_eq!(ui.render().unwrap().queries[0].1, QueryStatus::Ready);
    ui.set("days", json!("30")).unwrap();
    assert_eq!(ui.resolve(query, Ok(json!({}))), Err(Error::StaleQuery));
    let q = ui.render().unwrap().queries.remove(0).0;
    ui.resolve(&q, Err("Offline".into())).unwrap();
    assert_eq!(
        ui.render().unwrap().queries[0].1,
        QueryStatus::Failed("Offline".into())
    );
}

#[test]
fn errors_and_unsupported_actions_are_explicit() {
    for (src, expected) in [
        ("root = Missing()", Error::Unknown("Missing".into())),
        ("root = Col([foo])", Error::Unresolved("foo".into())),
        ("root = a\na = a", Error::Cycle("a".into())),
        (
            "root = @Each(@Range(0,5000),\"i\",Text(i))",
            Error::Limit("rendered nodes"),
        ),
    ] {
        assert_eq!(Runtime::parse(src).unwrap().render().unwrap_err(), expected);
    }
    let mut ui = Runtime::parse(
        r#"root = Button("Go", Action([@Set($x,1), @OpenUrl("file:///C:/windows")]))"#,
    )
    .unwrap();
    assert_eq!(
        ui.activate(&ui.render().unwrap().root, None),
        Err(Error::UnsafeUrl)
    );
    assert!(!ui.state().contains_key("x"));
    assert!(Program::parse("root=Text(1)\nroot=Text(2)").is_err());
}

#[test]
fn invalid_defaults_warn_and_invalid_action_context_rolls_back() {
    let mut ui=Runtime::parse(r#"root=Col([Text($amount),Button("Send",Action([@Set($count,2),@ToAssistant("OK",{meters:@Convert(1,"kg","m")})]))])
$count=1
$amount=@Convert(1,"km","kg")"#).unwrap();
    assert_eq!(ui.render().unwrap().warnings, ["@Convert"]);
    let submit = find(&ui, C::Button, "Send");
    assert_eq!(
        ui.activate(&submit, None),
        Err(Error::Invalid("invalid function arguments in action"))
    );
    assert_eq!(ui.state()["count"], 1);
}

#[test]
fn evaluation_preserves_precedence_and_short_circuiting() {
    let ui = Runtime::parse(
        r#"root = Text(v)
v = !false && (1 + 2 * 3 == 7) ? ("ok" + (4 / 0)) : missing
nested = @Each([1,2],"v",@Each([2,3],"w",v*w))
wrong = @Convert(2,"kg","km")"#,
    )
    .unwrap();
    assert_eq!(ui.value("v").unwrap(), "ok0");
    assert_eq!(ui.value("nested").unwrap(), json!([[2, 3], [4, 6]]));
    assert_eq!(ui.value("wrong").unwrap(), Value::Null);
}
