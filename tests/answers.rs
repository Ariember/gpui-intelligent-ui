use gpui_intelligent_ui::{Error, PromptOptions, Runtime, SavedAnswer};
use serde_json::json;

#[test]
fn snapshots_are_versioned_scoped_and_allowlisted_in_both_directions() {
    let mut rt =
        Runtime::parse("root=Text($title)\n$title=\"A\"\n$other=12\n$private=\"draft\"").unwrap();
    rt.set("title", json!("改名")).unwrap();
    let encoded = SavedAnswer::capture("chat/turn/1", &rt, &["$title", "other"]).unwrap();
    assert!(!encoded.contains("draft"));
    assert!(SavedAnswer::decode(&encoded, "chat/turn/2", &["title"]).is_err());
    let saved = SavedAnswer::decode(&encoded, "chat/turn/1", &["title"]).unwrap();
    assert_eq!(json!(saved), json!({"title":"改名"}));
    assert!(SavedAnswer::decode("{}", "chat/turn/1", &[]).is_err());
    assert!(SavedAnswer::capture("", &rt, &[]).is_err());
    let mut parsed: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    parsed["version"] = json!(2);
    assert!(SavedAnswer::decode(&parsed.to_string(), "chat/turn/1", &["title"]).is_err());
}

#[test]
fn refresh_invalidates_only_one_live_query() {
    let mut rt = Runtime::parse(
        r#"root=Col([Text(a),Text(b)])
a=Query("first", {}, "A", 30)
b=Query("second", {}, "B")"#,
    )
    .unwrap();
    let qs = rt.render().unwrap().queries;
    rt.resolve(&qs[0].0, Ok(json!("fresh"))).unwrap();
    rt.resolve(&qs[1].0, Ok(json!("stable"))).unwrap();
    rt.invalidate(&qs[0].0).unwrap();
    assert_eq!(rt.value("a").unwrap(), "A");
    assert_eq!(rt.value("b").unwrap(), "stable");
    let mut obsolete = qs[0].0.clone();
    obsolete.args = json!({"old":true});
    assert_eq!(rt.invalidate(&obsolete), Err(Error::StaleQuery));
}

#[test]
fn prompts_match_enabled_capabilities() {
    let plain = PromptOptions::default();
    assert_eq!(plain.fenced(), gpui_intelligent_ui::FENCED_PROMPT);
    assert_eq!(plain.standalone(), gpui_intelligent_ui::SYSTEM_PROMPT);
    let text = PromptOptions {
        image: true,
        search_image: true,
        map: true,
        youtube: false,
        ..Default::default()
    }
    .tool("search_catalog", "{term: string}")
    .unwrap()
    .fenced();
    assert_eq!(text.matches("MapMarker(label:").count(), 1);
    assert!(text.contains("requests a path from the host"));
    assert!(text.contains("Image(src:"));
    assert!(text.contains("SearchImage(query:"));
    assert!(text.contains("Query(") && text.contains("search_catalog"));
    assert!(!text.contains("HtmlView(html:"));
    assert!(!text.contains("Do not emit HTML, scripts or external media."));
    assert!(PromptOptions::default().tool("bad\nname", "items").is_err());
}
