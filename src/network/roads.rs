use super::*;

fn coord(v: &Value) -> Reply<[f64; 2]> {
    let lon = v[0].as_f64().filter(|v| (-180.0..=180.).contains(v));
    let lat = v[1].as_f64().filter(|v| (-90.0..=90.).contains(v));
    match (lon, lat) {
        (Some(x), Some(y)) => Ok([x, y]),
        _ => Err("Invalid map coordinates".into()),
    }
}

fn route(data: &Value) -> Reply<Vec<[f64; 2]>> {
    if data["code"] != "Ok" {
        return Err("Routing service found no road path".into());
    }
    let geometry = &data["routes"][0]["geometry"];
    if geometry["type"] != "LineString" {
        return Err("Expected a GeoJSON road path".into());
    }
    let points = geometry["coordinates"]
        .as_array()
        .filter(|items| (2..=60_000).contains(&items.len()))
        .ok_or("Invalid route length")?;
    points.iter().map(coord).collect()
}

fn roads(data: &Value) -> Reply<MapData> {
    if data.get("remark").is_some() {
        return Err("Street data service returned an incomplete result".into());
    }
    let ways = data["elements"].as_array().ok_or("Invalid street data")?;
    let mut layer = MapData::default();
    let mut total = 0;
    for way in ways {
        let tags = &way["tags"];
        let highway = tags["highway"].as_str();
        let shapes = match highway {
            Some("trunk" | "motorway" | "primary" | "secondary") => &mut layer.major_roads,
            Some(_) => &mut layer.streets,
            None if tags["leisure"] == "park" => &mut layer.parks,
            None => continue,
        };
        let points = way["geometry"]
            .as_array()
            .ok_or("Missing street geometry")?;
        total += points.len();
        if total > 60_000 {
            return Err("Map area has too many road coordinates".into());
        }
        let coords = points
            .iter()
            .map(|p| {
                let lon = p["lon"].as_f64().filter(|v| (-180.0..=180.).contains(v));
                let lat = p["lat"].as_f64().filter(|v| (-90.0..=90.).contains(v));
                Ok([
                    lon.ok_or("Invalid street longitude")?,
                    lat.ok_or("Invalid street latitude")?,
                ])
            })
            .collect::<Reply<Vec<_>>>()?;
        shapes.push(coords);
    }
    if total == 0 {
        return Err("No street data for this area".into());
    }
    layer.validate().map_err(|e| e.to_string())?;
    Ok(layer)
}

fn routing_url(base: &Url, profile: &str, stops: &[[f64; 2]]) -> Reply<Url> {
    let mut url = base.clone();
    let coords = stops
        .iter()
        .map(|[x, y]| format!("{x:.6},{y:.6}"))
        .collect::<Vec<_>>()
        .join(";");
    url.path_segments_mut()
        .map_err(|_| "Invalid routing endpoint")?
        .pop_if_empty()
        .extend(["route", "v1", profile, &coords]);
    url.query_pairs_mut().extend_pairs([
        ("geometries", "geojson"),
        ("overview", "simplified"),
        ("steps", "false"),
    ]);
    Ok(url)
}

fn street_url(endpoint: &Url, stops: &[[f64; 2]]) -> Reply<Url> {
    let (mut west, mut south, mut east, mut north) = (180f64, 90f64, -180f64, -90f64);
    for &[x, y] in stops {
        west = west.min(x);
        east = east.max(x);
        south = south.min(y);
        north = north.max(y);
    }
    let span = (east - west).max(north - south);
    // Keep the amount of work predictable on public interpreters. A cross-city
    // road path can still be requested without downloading a whole region.
    if span > 0.35 {
        return Err("Area too large for local street data".into());
    }
    let pad = (span * 0.15).max(0.004);
    let bbox = format!(
        "{:.6},{:.6},{:.6},{:.6}",
        (south - pad).max(-90.),
        (west - pad).max(-180.),
        (north + pad).min(90.),
        (east + pad).min(180.)
    );
    let kinds = if span < 0.025 {
        "motorway|trunk|primary|secondary|tertiary|residential|unclassified|pedestrian"
    } else if span < 0.12 {
        "motorway|trunk|primary|secondary|tertiary"
    } else {
        "motorway|trunk|primary|secondary"
    };
    let parks = if span < 0.06 {
        format!(r#"way["leisure"="park"]({bbox});"#)
    } else {
        String::new()
    };
    let q = format!(
        r#"[out:json][timeout:12];(way["highway"~"^({kinds})$"]({bbox});{parks});out geom;"#
    );
    let mut url = endpoint.clone();
    url.query_pairs_mut().append_pair("data", &q);
    Ok(url)
}

impl Network {
    /// Fetch independent basemap and route layers. If one provider fails, the
    /// successful layer remains visible with an explicit user-facing notice.
    pub async fn map(&self, request: MapRequest) -> Reply<Arc<MapData>> {
        if !(1..=256).contains(&request.locations.len())
            || request
                .locations
                .iter()
                .any(|[x, y]| !(-180.0..=180.).contains(x) || !(-90.0..=90.).contains(y))
        {
            return Err("Invalid locations".into());
        }
        self.background(move |client| {
            let mut layer = MapData::default();
            let mut errors = vec![];
            let stops = &request.locations;
            if let Some(endpoint) = &client.overpass {
                match street_url(endpoint, stops)
                    .and_then(|url| client.json(url))
                    .and_then(|data| roads(&data))
                {
                    Ok(data) => layer = data,
                    Err(e) => errors.push(format!("Street map · {e}")),
                }
            }
            if request.route
                && stops.len() > 1
                && let Some((base, profile)) = &client.osrm
            {
                match routing_url(base, profile, stops)
                    .and_then(|url| client.json(url))
                    .and_then(|data| route(&data))
                {
                    Ok(path) => layer.route = path,
                    Err(e) => errors.push(format!("Route · {e}")),
                }
            }
            if layer.streets.is_empty()
                && layer.major_roads.is_empty()
                && layer.parks.is_empty()
                && layer.route.is_empty()
            {
                return Err(if errors.is_empty() {
                    "No map source enabled for this request".into()
                } else {
                    errors.join(" · ")
                });
            }
            layer.attribution = Some("© OpenStreetMap contributors".into());
            if !errors.is_empty() {
                layer.notice = Some(errors.join(" · "));
            }
            layer.validate().map_err(|e| e.to_string())?;
            Ok(Arc::new(layer))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn routes_preserve_order_and_fail_explicitly() {
        let base = endpoint("https://roads.example/osrm").unwrap();
        let stops = [[120.1, 30.1], [120.2, 30.2]];
        let url = routing_url(&base, "bike", &stops).unwrap();
        assert_eq!(
            url.path(),
            "/osrm/route/v1/bike/120.100000,30.100000;120.200000,30.200000"
        );
        assert!(url.query().unwrap().contains("geojson"));
        let response =
            json!({"code":"Ok","routes":[{"geometry":{"type":"LineString","coordinates":stops}}]});
        assert_eq!(route(&response).unwrap(), stops);
        assert!(route(&json!({"code":"NoRoute"})).is_err());
        assert!(route(&json!({"code":"Ok","routes":[{"geometry":{"type":"LineString","coordinates":[[0,0],[1,123]]}}]})).is_err());
    }

    #[test]
    fn overpass_is_scoped_and_rejects_incomplete_geometry() {
        let base = endpoint("https://maps.example/api/interpreter").unwrap();
        assert!(street_url(&base, &[[179.9, 0.], [-179.9, 0.]]).is_err());
        let url = street_url(&base, &[[119., 30.]]).unwrap();
        assert!(
            url.query_pairs().any(
                |(k, v)| k == "data" && v.contains("29.996000,118.996000,30.004000,119.004000")
            )
        );
        let data = json!({"elements":[{"tags":{"highway":"primary"},"geometry":[{"lon":2.0,"lat":1.0},{"lon":3.0,"lat":1.0}]}]});
        assert_eq!(roads(&data).unwrap().major_roads[0], [[2., 1.], [3., 1.]]);
        assert!(roads(&json!({"remark":"timeout","elements":[]})).is_err());
    }
}
