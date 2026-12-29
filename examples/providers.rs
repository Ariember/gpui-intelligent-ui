//! Live, opt-in provider checks with fixed public San Francisco landmarks.
//! No model, history or credentials are read. Use an appropriate public User-Agent.
use gpui_intelligent_ui::{ImageRequest, MapRequest, Network};
use std::process::ExitCode;

fn main() -> ExitCode {
    match smol::block_on(run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let agent = std::env::var("OPENUI_PUBLIC_AGENT")
        .unwrap_or_else(|_| "gpui-intelligent-ui/0.1.0 (manual desktop provider check)".into());
    let client = Network::new(&agent).map_err(|e| e.to_string())?;
    match mode.as_str() {
        "photo" | "search" => {
            let client = client
                .wikimedia("en")
                .and_then(|n| n.allow_image_host("upload.wikimedia.org"))
                .map_err(|e| e.to_string())?;
            let request = if mode == "search" {
                ImageRequest::Search("Golden Gate Bridge".into())
            } else {
                ImageRequest::Url("https://upload.wikimedia.org/wikipedia/commons/thumb/b/bf/Golden_Gate_Bridge_as_seen_from_Battery_East.jpg/960px-Golden_Gate_Bridge_as_seen_from_Battery_East.jpg".into())
            };
            let asset = client.image(request.clone()).await?;
            let again = client.image(request).await?;
            if !std::sync::Arc::ptr_eq(&asset.image, &again.image) {
                return Err("Expected photo cache hit".into());
            }
            println!(
                "Decoded {} PNG bytes, cached. Attribution available: {}",
                asset.image.bytes().len(),
                asset.source_url.is_some()
            );
        }
        "streets" | "route" => {
            let base = args
                .next()
                .ok_or("Provide an authorized HTTPS service endpoint")?;
            let routing = mode == "route";
            let client = if routing {
                client.osrm(&base, "driving")
            } else {
                client.overpass(&base)
            }
            .map_err(|e| e.to_string())?;
            let map = client
                .map(MapRequest {
                    locations: if routing {
                        vec![[-122.3937, 37.7955], [-122.4058, 37.8024]]
                    } else {
                        vec![[-122.3937, 37.7955]]
                    },
                    route: routing,
                })
                .await?;
            println!(
                "{} streets, {} parks, {} route points · {}",
                map.streets.len() + map.major_roads.len(),
                map.parks.len(),
                map.route.len(),
                map.attribution.as_deref().unwrap_or_default()
            );
        }
        _ => {
            return Err(
                "Use search, photo, route <OSRM base URL> or streets <Overpass interpreter URL>"
                    .into(),
            );
        }
    }
    Ok(())
}
