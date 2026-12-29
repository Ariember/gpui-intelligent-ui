use gpui_intelligent_ui::{Error, Runtime, SYSTEM_PROMPT, Value, evaluate_function};
use serde_json::json;
use std::collections::BTreeSet;

/// Test the published spelling, parser, positional arguments and evaluated result
/// together. Keep this table exhaustive when extending the model-facing prompt.
#[test]
fn all_documented_functions_have_observable_results() {
    let cases = [
        (r#"@Count([0,1])"#, json!(2)),
        (r#"@First([2,3])"#, json!(2)),
        (r#"@Last([2,3])"#, json!(3)),
        (r#"@Sum([2,3,4])"#, json!(9)),
        (r#"@Avg([2,3,4])"#, json!(3)),
        (r#"@Min([5,2,4])"#, json!(2)),
        (r#"@Max([5,2,4])"#, json!(5)),
        (r#"@Sort(["20",2,30],"","desc")"#, json!([30, "20", 2])),
        (
            r#"@Filter([{name:"杭州"},{name:"北京"}],"name","contains","州").name"#,
            json!(["杭州"]),
        ),
        (r#"@Round([2.125,-1.5],2)"#, json!([2.13, -1.5])),
        (r#"@Abs(-1)"#, json!(1)),
        (r#"@Floor(-1.1)"#, json!(-2)),
        (r#"@Ceil(-1.1)"#, json!(-1)),
        (r#"@Each([2,3],"n",n*n)"#, json!([4, 9])),
        (r#"@Append([1],2)"#, json!([1, 2])),
        (r#"@Prepend([1],2)"#, json!([2, 1])),
        (r#"@Concat([1],[2,3])"#, json!([1, 2, 3])),
        (r#"@Remove([{id:2},{id:3}],"id","3").id"#, json!([2])),
        (r#"@RemoveAt([1,2],-1)"#, json!([1])),
        (
            r#"@Update([{id:1},{id:2}],"id",2,"active",true)"#,
            json!([{"id":1},{"id":2,"active":true}]),
        ),
        (r#"@Toggle(["a","b"],"b")"#, json!(["a"])),
        (r#"@Includes([{id:1}],{id:"1"})"#, json!(true)),
        (
            r#"@Find([{p:[{city:"杭州"}]}],"p.0.city","杭州").p[0].city"#,
            json!("杭州"),
        ),
        (r#"@IndexOf([3,5],6)"#, json!(-1)),
        (r#"@Take([1,2,3],-2)"#, json!([2, 3])),
        (r#"@Slice("西湖骑行",1,3)"#, json!("湖骑")),
        (
            r#"@Unique([1,1,"1",false,"false",null,""])"#,
            json!([1, false, "false", null, ""]),
        ),
        (r#"@Reverse([1,2])"#, json!([2, 1])),
        (r#"@Range(0,1,0.2)"#, json!([0, 0.2, 0.4, 0.6, 0.8])),
        (r#"@Pick([7])"#, json!(7)),
        (r#"@Shuffle([3])"#, json!([3])),
        (r#"@Flatten([[1],[2,[3]],4])"#, json!([1, 2, [3], 4])),
        (r#"@Chunk([1,2,3],2)"#, json!([[1, 2], [3]])),
        (r#"@Pow(2,5)"#, json!(32)),
        (r#"@Sqrt(49)"#, json!(7)),
        (r#"@Random(2,2,true)"#, json!(2)),
        (r#"@Clamp(2,4,9)"#, json!(4)),
        (r#"@Percent(2,8)"#, json!(25)),
        (r#"@Lerp(2,8,0.5)"#, json!(5)),
        (r#"@Allocate(10,[1,1,1],0)"#, json!([4, 3, 3])),
        (r#"@Payment(3000,0,3)"#, json!(1000)),
        (r#"@Convert(1,"km","m")"#, json!(1000)),
        (r#"@Format(1523,"currency",2,"EUR")"#, json!("€1,523.00")),
        (
            r#"@Join([{label:"甲"},{label:"乙"}],"、","label")"#,
            json!("甲、乙"),
        ),
        (r#"@Plural(2,"child","children")"#, json!("2 children")),
        (r#"@Pad(7,3)"#, json!("007")),
        (r#"@Upper("Gpui")"#, json!("GPUI")),
        (r#"@Lower("Gpui")"#, json!("gpui")),
        (r#"@Trim("  西湖  ")"#, json!("西湖")),
        (r#"@Capitalize("native ui")"#, json!("Native Ui")),
        (r#"@Split("red, blue,,")"#, json!(["red", "blue"])),
        (r#"@Replace("a/b/c","/","·")"#, json!("a·b·c")),
        (r#"@Duration(3671,"clock")"#, json!("1:01:11")),
        (r#"@Default(0,5)"#, json!(0)),
        (r##"@MixColor("#000","#fff",0.5)"##, json!("#808080")),
        (r#"@Now().length"#, json!(24)),
        (r#"@Today().length"#, json!(10)),
        (
            r#"@FormatDate("2026-10-09","long")"#,
            json!("Friday, October 9, 2026"),
        ),
        (r#"@AddDays("2024-02-28",1)"#, json!("2024-02-29")),
        (r#"@AddMonths("2024-03-31",-1)"#, json!("2024-02-29")),
        (r#"@DaysBetween("2024-02-28","2024-03-01")"#, json!(2)),
        (r#"@MonthsBetween("2024-01-31","2024-03-30")"#, json!(1)),
        (r#"@StartOf("2027-01-01","week")"#, json!("2026-12-28")),
        (
            r#"@GroupBy([{k:"A",v:2},{k:"A",v:6}],"k","v","avg")"#,
            json!([{"key":"A","value":4}]),
        ),
        (
            r#"@Pivot([{day:"Tue",type:"a",v:2}],"day","type","v")"#,
            json!([{"key":"Tue","a":2}]),
        ),
        (r#"@Top([1,5,3],"",2)"#, json!([5, 3])),
        (r#"@Between([1,2,3,4],"",2,3)"#, json!([2, 3])),
        (
            r#"@Bucket([{d:"2026-01-14"}],"d","month")"#,
            json!([{"key":"2026-01","value":1}]),
        ),
        (r#"@Cumulative([2,3,1],"")"#, json!([2, 5, 6])),
        (r#"@MovingAvg([1,3,5],"",2)"#, json!([1, 2, 4])),
        (r#"@Change(120,100)"#, json!(20)),
        (
            r#"@Histogram([1,2,3,4],2,0,4)"#,
            json!([{"key":"0","value":1},{"key":"2","value":3}]),
        ),
        (
            r#"@Stats([1,3])"#,
            json!({"count":2,"min":1,"max":3,"mean":2,"median":2,"stdev":1}),
        ),
    ];
    let mut covered = BTreeSet::new();
    for (expr, expected) in cases {
        let source = format!("root=Text(result)\nresult={expr}");
        let runtime = Runtime::parse(&source).unwrap_or_else(|e| panic!("{expr}: {e}"));
        let doc = runtime.render().unwrap_or_else(|e| panic!("{expr}: {e}"));
        assert_eq!(doc.root.value(0), &expected, "{expr}");
        assert!(doc.warnings.is_empty(), "{expr}: {:?}", doc.warnings);
        covered.insert(expr.split_once('(').unwrap().0);
    }
    let declared = SYSTEM_PROMPT
        .lines()
        .filter(|line| line.starts_with('@'))
        .filter_map(|s| s.split_once('(').map(|pair| pair.0))
        .collect::<BTreeSet<_>>();
    assert_eq!(covered, declared);
    assert_eq!(covered.len(), 73);
}

#[test]
fn sort_mixed_columns_is_transitive_and_stable() {
    let input = (0..500)
        .flat_map(|_| [json!("1a"), json!("10"), json!(2)])
        .collect();
    let ordered = evaluate_function("Sort", &[Value::Array(input), json!("")]).unwrap();
    assert!(ordered.as_array().unwrap()[..500].iter().all(|v| v == 2));
    assert_eq!(ordered[500], "10");
    assert_eq!(ordered[1000], "1a");
}

#[test]
fn public_data_api_has_the_same_input_limits_as_programs() {
    let values = Value::Array(vec![json!(7); 10_001]);
    assert!(matches!(
        evaluate_function("Sum", &[values]),
        Err(Error::Limit(_))
    ));
    let mut nested = Value::Null;
    for _ in 0..70 {
        nested = Value::Array(vec![nested]);
    }
    assert!(matches!(
        evaluate_function("Abs", &[nested]),
        Err(Error::Limit(_))
    ));
}
