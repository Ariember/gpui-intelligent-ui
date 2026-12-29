use gpui_intelligent_ui::{
    Capabilities, Component, Error, PatchError, Runtime, State, Stream, Value, is_openui_fence,
};
use serde_json::json;

fn fields(value: Value) -> State {
    value.as_object().unwrap().clone()
}

const FORM: &str = r#"root=Form([Title("Export"),Input($email,"Recipient","text",null,{required:true,email:true}),Switch($include,"Include notes"),CheckboxGroup($formats,["csv","pdf"],"Formats",null,{required:true}),Disabled(!$include,[TextArea($notes,"Notes")]),Button("Export",@Submit("export",{source:"table"}),"solid",null,null,null,$locked)])
$email=""
$formats=[]
$include=false
$notes="draft"
$locked=false
$private="private""#;

fn enabled() -> Capabilities {
    Capabilities {
        tool_submit: true,
        ..Default::default()
    }
}

#[test]
fn patches_are_atomic_validated_and_scoped_to_a_revision() {
    let mut rt = Runtime::parse(FORM).unwrap();
    let other = Runtime::parse(FORM).unwrap();
    let initial = rt.revision();
    assert_eq!(
        rt.apply_patch(other.revision(), fields(json!({"include":true}))),
        Err(PatchError::Stale)
    );
    for bad in [
        json!({"email":"x", "include":true}),
        json!({"formats":["csv","csv"]}),
        json!({"formats":["unknown"]}),
        json!({"include":"true"}),
        json!({"$include":true,"include":false}),
        json!({"locked":42}),
        json!({"missing":null}),
    ] {
        assert!(matches!(
            rt.apply_patch(initial, fields(bad)),
            Err(PatchError::Invalid(_))
        ));
        assert_eq!(rt.revision(), initial);
        assert_eq!(rt.state()["include"], false);
    }
    let next = rt
        .apply_patch(
            initial,
            fields(json!({"include":true,"$formats":["pdf"],"email":"a@b.org"})),
        )
        .unwrap();
    assert_ne!(initial, next);
    assert_eq!(rt.state()["notes"], "draft");
    rt.set("notes", json!("typed locally")).unwrap();
    assert_eq!(
        rt.apply_patch(next, fields(json!({"notes":"late"}))),
        Err(PatchError::Stale)
    );
    assert_eq!(rt.state()["notes"], "typed locally");
    assert_eq!(other.state()["formats"], json!([]));
}

#[test]
fn structured_submission_needs_capability_and_valid_active_fields() {
    let mut rt = Runtime::parse(FORM).unwrap();
    let doc = rt.render().unwrap();
    let button = doc.root.nodes(0).last().unwrap();
    assert!(
        matches!(rt.submission(button,&doc.root,enabled()),Err(Error::Validation(errors)) if errors.len()==2)
    );
    rt.set("email", json!("me@example.org")).unwrap();
    rt.set("formats", json!(["csv"])).unwrap();
    let doc = rt.render().unwrap();
    let button = doc.root.nodes(0).last().unwrap();
    assert!(
        rt.submission(button, &doc.root, Capabilities::default())
            .is_err()
    );
    assert!(rt.activate(button, Some(&doc.root)).is_err());
    let event = rt.submission(button, &doc.root, enabled()).unwrap();
    assert_eq!(event.action_id, "export");
    assert_eq!(event.context, Some(json!({"source":"table"})));
    assert_eq!(
        json!(event.fields),
        json!({"email":"me@example.org","formats":["csv"],"include":false})
    );
    rt.set("locked", true.into()).unwrap();
    let doc = rt.render().unwrap();
    assert!(
        rt.submission(doc.root.nodes(0).last().unwrap(), &doc.root, enabled())
            .is_err()
    );
    let mixed =
        Runtime::parse(r#"root=Button("Go",Action([@Set($x,1),@Submit("export")]))"#).unwrap();
    assert!(mixed.render().is_err());
}

#[test]
fn summaries_never_use_live_text_even_through_indirect_references() {
    let mut rt = Runtime::parse(r#"root=Card([heading, Input($x,"Draft"), Text(derived),Text(secret),Text($x),$x ? Text("yes") : Text("no"),Button("Copy",@CopyToClipboard($x))])
heading=Title("Feedback")
derived="Hello " + $x
secret=Query("lookup",{},"cached")
$x="default""#).unwrap();
    rt.set("x", json!("sensitive")).unwrap();
    let query = rt.render().unwrap().queries.remove(0).0;
    rt.resolve(&query, Ok(json!("private reply"))).unwrap();
    assert_eq!(rt.summary(), "Feedback\nDraft\nCopy");
}

#[test]
fn previews_cannot_submit_or_dispatch_chat_actions() {
    assert!(!is_openui_fence("ui table"));
    let mut stream = Stream::default();
    stream
        .push("root=Form([Button(\"OK\",@Submit(\"run\")),Button(\"Chat\")])\n")
        .unwrap();
    let mut rt = Runtime::new(stream.preview().unwrap()).unwrap();
    let doc = rt.render().unwrap();
    for button in doc.root.nodes(0) {
        assert_eq!(button.kind, Component::Button);
        assert!(rt.submission(button, &doc.root, enabled()).is_err());
        assert!(rt.activate(button, Some(&doc.root)).is_err());
    }
    rt.update_program(stream.finish().unwrap()).unwrap();
    let doc = rt.render().unwrap();
    let request = rt
        .submission(doc.root.nodes(0).next().unwrap(), &doc.root, enabled())
        .unwrap();
    assert_eq!(request.context, None);
    assert!(request.fields.is_empty());
}

#[test]
fn selection_ids_are_stable_unique_and_validate_submissions_and_patches() {
    let mut rt=Runtime::parse(r#"root=Form([Table([{key:"name",label:"Name"}],[{id:"a",name:"Abel"},{id:"b",name:"Beta"}],{selectable:"multi"},$ids),Chart("column",[{k:"A",v:3},{k:"B",v:5}],"k",["v"],null,false,180,{},$point),Button("OK",@Submit("inspect"))])
$ids=[]
$point=null"#).unwrap();
    let base = rt.revision();
    for bad in [
        json!({"ids":["z"]}),
        json!({"ids":["b","b"]}),
        json!({"point":"missing"}),
        json!({"point":["A"]}),
    ] {
        assert!(matches!(
            rt.apply_patch(base, fields(bad)),
            Err(PatchError::Invalid(Error::Validation(_)))
        ));
    }
    rt.apply_patch(base, fields(json!({"ids":["b","a"],"point":"A"})))
        .unwrap();
    let doc = rt.render().unwrap();
    let button = doc.root.nodes(0).last().unwrap();
    assert_eq!(
        rt.submission(button, &doc.root, enabled()).unwrap().fields,
        *rt.state()
    );
    for program in [
        r#"root=Table(["A"],[[1],[2]],{rowIds:["x","x"]},$s)"#,
        r#"root=Table(["A"],[[1]],{rowIds:["x","y"]},$s)"#,
        r#"root=Table(["A"],[[1]],{selectable:"single"},$s)"#,
        r#"root=Chart("bar",[{k:"A"},{k:"A"}],"k",["v"],null,false,200,{},$s)"#,
    ] {
        assert!(Runtime::parse(program).unwrap().render().is_err());
    }
}
