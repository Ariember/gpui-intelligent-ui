use chrono::{Days, NaiveDate};
use gpui_intelligent_ui::{ImageRequest, MapData, MapRequest, Query, Value};
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

pub struct Sample {
    pub id: String,
    pub name: String,
    pub icon: &'static str,
    pub group: &'static str,
    pub source: String,
}

pub fn samples() -> Vec<Sample> {
    let mut out = vec![];
    for (id, name, icon, source) in [
        (
            "dashboard",
            "运营仪表盘",
            "chart-no-axes-combined",
            include_str!("../programs/dashboard.oui"),
        ),
        (
            "table",
            "库存与多选",
            "table-2",
            include_str!("../programs/table.oui"),
        ),
        (
            "tool",
            "导出与重试",
            "send",
            include_str!("../programs/tool.oui"),
        ),
        (
            "timeline",
            "发布进度",
            "list-checks",
            include_str!("../programs/timeline.oui"),
        ),
        (
            "compare",
            "图片对比",
            "images",
            include_str!("../programs/compare.oui"),
        ),
        (
            "studio",
            "组合工作台",
            "panels-top-left",
            include_str!("../programs/studio.oui"),
        ),
    ] {
        out.push(Sample {
            id: id.into(),
            name: name.into(),
            icon,
            source: source.into(),
            group: "原生交互",
        });
    }
    for (id, name, icon, source) in [
        (
            "lake",
            "西湖骑行计划",
            "bike",
            include_str!("../programs/lake.oui"),
        ),
        (
            "savings-cn",
            "复利计算器",
            "chart-no-axes-combined",
            include_str!("../programs/savings.oui"),
        ),
        (
            "packing",
            "旅行清单",
            "list-checks",
            include_str!("../programs/packing.oui"),
        ),
        (
            "workshop",
            "工作坊报名",
            "calendar-days",
            include_str!("../programs/form.oui"),
        ),
        (
            "rotation",
            "旋转与矩阵",
            "rotate-cw",
            include_str!("../programs/rotation.oui"),
        ),
    ] {
        out.push(Sample {
            id: id.into(),
            name: name.into(),
            icon,
            group: "互动示例",
            source: source.into(),
        });
    }
    let mut upstream: BTreeMap<String, String> =
        serde_json::from_str(include_str!("../../tests/fixtures/upstream.json"))
            .expect("validated OpenUI samples");
    for (id, name, icon) in [
        ("analytics", "流量分析", "chart-line"),
        ("sales", "销售看板", "chart-column"),
        ("support", "工单统计", "headset"),
        ("bill", "聚餐分账", "receipt"),
        ("route", "旧金山路线", "map"),
        ("origami", "折纸步骤", "origami"),
        ("spanish", "西语闪卡", "languages"),
        ("garden", "花园布局", "sprout"),
        ("roast", "用餐计划", "cooking-pot"),
        ("bicycle", "自行车传动", "cog"),
        ("bikeRepair", "装车步骤", "wrench"),
        ("clt", "中心极限定理", "sigma"),
        ("gdp", "经济模型", "landmark"),
        ("monty", "三门问题", "door-open"),
        ("room", "配色方案", "palette"),
        ("phones", "手机比较", "smartphone"),
        ("wardrobe", "衣橱搭配", "shirt"),
        ("roadtrip", "自驾路线", "car"),
        ("drones", "无人机市场", "plane"),
        ("savings", "储蓄预测", "wallet"),
    ] {
        out.push(Sample {
            id: id.into(),
            name: name.into(),
            icon,
            group: "上游案例",
            source: upstream.remove(id).expect("fixture ID"),
        });
    }
    for (id, source) in upstream {
        if matches!(id.as_str(), "component-html" | "arcade") {
            continue;
        }
        let name = id.trim_start_matches("component-").to_string();
        out.push(Sample {
            id,
            name,
            icon: "component",
            group: "组件与语法",
            source,
        });
    }
    out
}

pub fn local_map(request: &MapRequest) -> Result<Arc<MapData>, String> {
    if request
        .locations
        .iter()
        .any(|[lon, lat]| !(-122.54..=-122.34).contains(lon) || !(37.72..=37.85).contains(lat))
    {
        return Err("Location outside the offline San Francisco map".into());
    }
    static DATA: OnceLock<Arc<MapData>> = OnceLock::new();
    static GRAPH: OnceLock<gpui_intelligent_ui::StreetNetwork> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let data: MapData =
            serde_json::from_str(include_str!("art/sf.json")).expect("bundled geography");
        data.validate().expect("valid offline coordinates");
        Arc::new(data)
    });
    if request.route {
        let graph = GRAPH.get_or_init(|| {
            gpui_intelligent_ui::StreetNetwork::new(data).expect("valid bundled roads")
        });
        // Some landmarks (e.g. within the park) are set back from city streets.
        let route = graph
            .route(&request.locations, 800.)
            .map_err(|e| e.to_string())?;
        let layer = MapData {
            route,
            ..data.as_ref().clone()
        };
        layer.validate().map_err(|e| e.to_string())?;
        return Ok(Arc::new(layer));
    }
    Ok(data.clone())
}

/// This offline host handles a small catalog of San Francisco illustrations.
/// The program never chooses a filesystem path, host, headers or credentials.
pub fn local_image(request: &ImageRequest) -> Result<Arc<gpui::Image>, String> {
    let subject = match request {
        ImageRequest::Search(query) => query.as_str(),
        ImageRequest::Url(url)
            if url
                == "https://upload.wikimedia.org/wikipedia/commons/thumb/b/bf/Golden_Gate_Bridge_as_seen_from_Battery_East.jpg/960px-Golden_Gate_Bridge_as_seen_from_Battery_East.jpg" =>
        {
            "Golden Gate Bridge"
        }
        ImageRequest::Url(_) => return Err("Image unavailable offline".to_owned()),
    };
    let bytes: &[u8] = match subject {
        "Golden Gate Bridge" => include_bytes!("art/bridge.svg"),
        "Painted Ladies Alamo Square" | "Painted Ladies" => include_bytes!("art/houses.svg"),
        "San Francisco cable car" => include_bytes!("art/cable-car.svg"),
        "Alcatraz Island" => include_bytes!("art/island.svg"),
        _ => return Err(format!("{subject} · offline")),
    };
    Ok(Arc::new(gpui::Image::from_bytes(
        gpui::ImageFormat::Svg,
        bytes.to_vec(),
    )))
}

/// Only the gallery answers the two dashboard requests with local sample data.
pub fn demo_data(q: &Query) -> Result<Value, String> {
    let days = q.args["days"]
        .as_str()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(30)
        .clamp(1, 365);
    let end = NaiveDate::from_ymd_opt(2026, 10, 31).unwrap();
    let mut rows = vec![];
    for i in 0..days * 3 {
        let date = (end - Days::new(i / 3)).to_string();
        let j = i as usize;
        let row = match q.tool.as_str() {
            "get_orders" => json!({
                "id":i+1,"date":date,"units":1+i%5,"amount":45+(i*9947)%300,"channel":(["Web","Mobile","Retail"][j%3]),
                "region":(["North","East","South","West"][j%4]),"category":(["Home","Tech","Outdoor"][(j/4)%3]),
                "product":(["Lamp","Chair","Tote","Book","Mouse","Cup","Desk"][j%7])
            }),
            "get_tickets" => json!({
                "id":i+1,"opened":date,"team":(["Billing","Technical","Accounts","Shipping"][j%4]),
                "status":if j.is_multiple_of(5){"open"}else{"solved"},"priority":if j.is_multiple_of(3){"urgent"}else{"normal"},
                "hours":2+(i*47)%70,"csat":3+(i*23)%3,"subject":format!("Demo ticket {}",i+1)
            }),
            _ => return Err("示例没有注册此数据源".into()),
        };
        rows.push(row);
    }
    Ok(json!({"rows":rows}))
}
