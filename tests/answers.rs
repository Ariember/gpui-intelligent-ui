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

#[test]
fn short_and_full_prompts_match_the_machine_manifest() {
    use gpui_intelligent_ui::Capabilities;
    let offline = PromptOptions::default();
    let manifest = offline.manifest();
    assert_eq!(manifest["functions"].as_array().unwrap().len(), 73);
    assert!(offline.compact().len() < offline.fenced().len() / 4);
    for name in [
        "Metric",
        "Progress",
        "Tabs",
        "Switch",
        "CheckboxGroup",
        "Steps",
        "Timeline",
        "Callout",
        "KeyValue",
        "Disabled",
        "Table",
        "Chart",
    ] {
        assert!(
            manifest["components"]
                .as_array()
                .unwrap()
                .contains(&json!(name))
        );
        for text in [offline.compact(), offline.fenced(), offline.standalone()] {
            assert!(text.contains(&format!("{name}(")), "{name}");
        }
    }
    for feature in [
        "@Submit",
        "Image",
        "SearchImage",
        "Map",
        "MapMarker",
        "YouTube",
        "Gallery",
        "ImageCompare",
        "FileLink",
        "HtmlView",
        "Query",
        "lightbox",
    ] {
        assert!(!manifest.to_string().contains(&format!("\"{feature}\"")));
        assert!(
            !offline.fenced().contains(&format!("{feature}(")),
            "{feature}"
        );
        assert!(
            !offline.compact().contains(&format!("{feature}(")),
            "{feature}"
        );
    }
    let caps = Capabilities {
        tool_submit: true,
        resources: true,
        lightbox: true,
        file_links: true,
    };
    let prompt = offline.for_host(caps);
    let enabled = prompt.manifest();
    assert_eq!(enabled["lightbox"], true);
    assert!(
        enabled["actions"]
            .as_array()
            .unwrap()
            .contains(&json!("@Submit"))
    );
    for name in ["Gallery", "ImageCompare", "FileLink"] {
        assert!(
            enabled["components"]
                .as_array()
                .unwrap()
                .contains(&json!(name))
        );
    }
    for text in [prompt.compact(), prompt.standalone(), prompt.fenced()] {
        assert!(
            text.contains("@Submit(")
                && text.contains("Gallery(")
                && text.contains("ImageCompare(")
        );
        assert!(text.contains("FileLink(") && text.contains("lightbox"));
        assert!(!text.contains("Image(src:") && !text.contains("Query("));
    }
    let inert = offline.for_host(Capabilities {
        lightbox: true,
        ..Default::default()
    });
    assert_eq!(inert.manifest(), manifest);
    assert_eq!(inert.compact(), offline.compact());
}

#[test]
fn data_tools_are_independent_of_submission_and_host_assets() {
    let opts = PromptOptions {
        map: true,
        search_image: true,
        ..Default::default()
    }
    .tool("inventory", "{sku: string}")
    .unwrap();
    let manifest = opts.manifest();
    assert_eq!(manifest["Query"][0]["name"], "inventory");
    assert!(
        manifest["components"]
            .as_array()
            .unwrap()
            .contains(&json!("MapMarker"))
    );
    assert!(
        manifest["components"]
            .as_array()
            .unwrap()
            .contains(&json!("SearchImage"))
    );
    assert!(
        !manifest["components"]
            .as_array()
            .unwrap()
            .contains(&json!("Image"))
    );
    assert!(!opts.compact().contains("Gallery("));
    assert!(!opts.fenced().contains("@Submit("));
}
