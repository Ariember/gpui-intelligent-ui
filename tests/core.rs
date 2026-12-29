use gpui_intelligent_ui::{Error, Program, Stream, Value, evaluate_function as call};
use serde_json::json;

#[test]
fn upstream_syntax() {
    let samples: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("fixtures/upstream.json")).unwrap();
    assert_eq!(samples.len(), 44);
    for (name, source) in samples {
        Program::parse(&source).unwrap_or_else(|err| panic!("{name}: {err}"));
    }
}

#[test]
fn streaming_keeps_partial_lines_out_and_reports_errors() {
    let mut parser = Stream::default();
    assert!(!parser.push("root = Col(").unwrap());
    assert!(parser.preview().is_none());
    assert!(parser.push("[t])\r\nt = Text(\"你").unwrap());
    assert!(parser.preview().is_some());
    parser.push("好\")").unwrap();
    assert!(parser.finish().unwrap().has_root());
    assert!(matches!(Program::parse("foo = 1"), Err(Error::MissingRoot)));
    assert!(matches!(
        Program::parse("root = Text(1)\nbad = [1,"),
        Err(Error::Syntax { line: 2, .. })
    ));
    assert!(matches!(
        Program::parse(&format!("root={}1", "(".repeat(1000))),
        Err(Error::Limit(_))
    ));
}

#[test]
fn numeric_functions_and_limits() {
    assert_eq!(
        call("@Allocate", &[json!(100), json!([1, 1, 1])]).unwrap(),
        json!([33.34, 33.33, 33.33])
    );
    assert_eq!(
        call("Convert", &[json!(32), json!("f"), json!("c")]).unwrap(),
        json!(0)
    );
    assert_eq!(
        call("Round", &[json!([-1.5, 2.3, [2.5]])]).unwrap(),
        json!([-1, 2, [3]])
    );
    assert_eq!(
        call("Format", &[json!(1532.5), json!("currency")]).unwrap(),
        json!("$1,532.50")
    );
    assert_eq!(
        call("Range", &[json!(0), json!(10001)]).unwrap(),
        Value::Null
    );
    assert_eq!(
        call("Range", &[json!(0), json!(1), json!(0)]).unwrap(),
        Value::Null
    );
    assert_eq!(
        call("MixColor", &[json!("#fff"), json!("000000"), json!(0.5)]).unwrap(),
        json!("#808080")
    );
    assert_eq!(
        call("AddMonths", &[json!("2024-01-31"), json!(1)]).unwrap(),
        json!("2024-02-29")
    );
    assert_eq!(
        call("FormatDate", &[json!("2025-02-29")]).unwrap(),
        Value::Null
    );
}

#[test]
fn dashboard_functions() {
    let rows =
        json!([{"d":"2026-10-01","region":"West","x":1},{"d":"2026-10-03","region":"East","x":5}]);
    assert_eq!(
        call(
            "Bucket",
            &[rows.clone(), json!("d"), json!("day"), json!("x")]
        )
        .unwrap(),
        json!([
            {"key":"2026-10-01","value":1},{"key":"2026-10-02","value":0},{"key":"2026-10-03","value":5}
        ])
    );
    assert_eq!(
        call("Pivot", &[rows, json!("d"), json!("region"), json!("x")]).unwrap(),
        json!([{"key":"2026-10-01","West":1,"East":0},{"key":"2026-10-03","West":0,"East":5}])
    );
    assert_eq!(
        call("MovingAvg", &[json!([1, 3, 9]), json!(""), json!(2)]).unwrap(),
        json!([1, 2, 6])
    );
    assert_eq!(
        call("Stats", &[json!([5, 1, 2, 4])]).unwrap()["median"],
        json!(3)
    );
}
