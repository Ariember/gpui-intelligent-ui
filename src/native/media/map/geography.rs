use super::*;
use gpui::{PathBuilder, rgb};
use serde::{Deserialize, Serialize};

/// The visible stops of a map. All coordinate pairs are [longitude, latitude]
/// in decimal degrees, as in GeoJSON. The DSL's MapMarker takes latitude first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapRequest {
    pub locations: Vec<[f64; 2]>,
    pub route: bool,
}

/// Optional geographic context supplied by the host. Each land or park entry
/// is a polygon exterior, each road is a polyline. An empty route leaves the
/// straight-line overview in place. The host owns the source and permissions.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MapData {
    pub land: Vec<Vec<[f64; 2]>>,
    pub parks: Vec<Vec<[f64; 2]>>,
    pub streets: Vec<Vec<[f64; 2]>>,
    pub major_roads: Vec<Vec<[f64; 2]>>,
    pub route: Vec<[f64; 2]>,
    /// Optional map provider credit and details of a partial result.
    pub attribution: Option<String>,
    pub notice: Option<String>,
}

#[derive(Clone)]
pub(in crate::native) enum MapReply {
    Disabled,
    Loading,
    Ready(Arc<MapData>),
    Failed(String),
}

impl IntelligentUi {
    /// Emit map requests as events. Disabled by default. No tiles or routes are
    /// fetched by the library.
    pub fn with_map_requests(mut self, enabled: bool) -> Self {
        self.map_requests = enabled;
        self
    }

    pub fn resolve_map(
        &mut self,
        request: &MapRequest,
        response: std::result::Result<Arc<MapData>, String>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some((_, reply)) = self.maps.iter_mut().find(|(r, _)| r == request) else {
            return Err(Error::Invalid("map request expired"));
        };
        *reply = match response {
            Ok(data) => {
                if let Err(error) = data.validate() {
                    *reply = MapReply::Failed(error.to_string());
                    cx.notify();
                    return Err(error);
                }
                MapReply::Ready(data)
            }
            Err(message) => MapReply::Failed(message),
        };
        cx.notify();
        Ok(())
    }
}

impl Frame<'_, '_> {
    pub(super) fn map_reply(&mut self, request: MapRequest) -> MapReply {
        if !self.ui.map_requests || self.ui.document.partial {
            return MapReply::Disabled;
        }
        if !self.active_maps.contains(&request) {
            if self.active_maps.len() >= 8 {
                return MapReply::Failed(
                    self.lang
                        .pick("Map request limit reached", "地图请求已达上限")
                        .to_owned(),
                );
            }
            self.active_maps.push(request.clone());
        }
        if let Some((_, reply)) = self.ui.maps.iter().find(|(r, _)| r == &request) {
            return reply.clone();
        }
        self.ui.maps.push((request.clone(), MapReply::Loading));
        self.ui.request_map(request, self.cx);
        MapReply::Loading
    }
}

fn mercator([lon, lat]: [f64; 2], origin: f64) -> [f64; 2] {
    let x = ((lon - origin + 180.).rem_euclid(360.) - 180.).to_radians();
    let y = -lat.clamp(-85.0511, 85.0511).to_radians().tan().asinh();
    [x, y]
}

#[derive(Clone, Copy)]
pub(super) struct Projection {
    origin: f64,
    center: [f64; 2],
    scale: [f64; 2],
}

impl Projection {
    pub(super) fn adjusted(mut self, camera: &super::Camera) -> Self {
        for i in 0..2 {
            self.scale[i] *= camera.zoom;
            self.center[i] -= camera.offset[i] / self.scale[i];
        }
        self
    }

    pub(super) fn fit(stops: &[[f64; 2]], route: &[[f64; 2]], w: f32, h: f32) -> Self {
        let origin = stops[0][0];
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for &coord in stops.iter().chain(route) {
            let point = mercator(coord, origin);
            for i in 0..2 {
                low[i] = low[i].min(point[i]);
                high[i] = high[i].max(point[i]);
            }
        }
        let w = w.max(1.) as f64;
        let h = h.max(1.) as f64;
        // A single pin still gets a neighborhood-scale frame.
        let min_span = 0.005f64.to_radians();
        let scale =
            (w / (high[0] - low[0]).max(min_span)).min(h / (high[1] - low[1]).max(min_span));
        Self {
            origin,
            center: [(low[0] + high[0]) / 2., (low[1] + high[1]) / 2.],
            scale: [scale / w, scale / h],
        }
    }

    pub(super) fn position(self, coord: [f64; 2]) -> (f32, f32) {
        let [x, y] = mercator(coord, self.origin);
        (
            (0.5 + (x - self.center[0]) * self.scale[0]) as f32,
            (0.5 + (y - self.center[1]) * self.scale[1]) as f32,
        )
    }

    pub(super) fn pixel(self, coord: [f64; 2], w: f32, h: f32) -> (f32, f32) {
        let (x, y) = self.position(coord);
        (30. + x * (w - 60.), 30. + y * (h - 60.))
    }
}

impl MapData {
    pub fn validate(&self) -> Result<()> {
        let mut remaining = 60_000usize;
        let mut check = |path: &[[f64; 2]], min| {
            remaining = remaining
                .checked_sub(path.len())
                .ok_or(Error::Limit("map coordinates"))?;
            if path.len() < min
                || path.iter().any(|[lon, lat]| {
                    !(-180.0..=180.).contains(lon) || !(-90.0..=90.).contains(lat)
                })
            {
                return Err(Error::Invalid("invalid geographic path"));
            }
            Ok(())
        };
        for polygon in self.land.iter().chain(&self.parks) {
            check(polygon, 3)?;
        }
        for road in self.streets.iter().chain(&self.major_roads) {
            check(road, 2)?;
        }
        if !self.route.is_empty() {
            check(&self.route, 2)?;
        }
        Ok(())
    }

    pub(super) fn has_base(&self) -> bool {
        !self.land.is_empty()
            || !self.parks.is_empty()
            || !self.streets.is_empty()
            || !self.major_roads.is_empty()
    }

    pub(super) fn paint(&self, pen: &mut Paint<'_>, view: Projection, palette: Palette) {
        let dark = palette.canvas.l < 0.5;
        let color = |light, night| Hsla::from(rgb(if dark { night } else { light }));
        let (w, h) = (pen.width(), pen.height());
        if !self.land.is_empty() {
            pen.rect(0., 0., w, h, 0., color(0xbddeed, 0x1e384d));
        }
        for (paths, tint, stroke) in [
            (&self.land, color(0xeae8df, 0x343b42), 0.),
            (&self.parks, color(0xbedcb8, 0x325247), 0.),
            (&self.streets, color(0xffffff, 0x495159), 0.9),
            (&self.major_roads, color(0xf9f9f5, 0x626b70), 2.1),
        ] {
            // Batch the street network into a single stroke per road class.
            let mut batch = PathBuilder::stroke(px(stroke));
            let mut any = false;
            let mut points = Vec::new();
            for path in paths {
                points.clear();
                points.extend(path.iter().map(|&p| view.pixel(p, w, h)));
                if points.iter().all(|p| p.0 < -3.)
                    || points.iter().all(|p| p.0 > w + 3.)
                    || points.iter().all(|p| p.1 < -3.)
                    || points.iter().all(|p| p.1 > h + 3.)
                {
                    continue;
                }
                if stroke == 0. {
                    pen.poly(&points, tint, 0., true);
                } else if let Some(&(x, y)) = points.first() {
                    batch.move_to(pen.point(x, y));
                    for &(x, y) in &points[1..] {
                        batch.line_to(pen.point(x, y));
                    }
                    any = true;
                }
            }
            if any {
                pen.path(batch, tint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_wraps_the_date_line_and_fits_the_supplied_path() {
        let stops = [[179.8, 0.], [-179.8, 0.]];
        let route = [[179.9, 0.1], [-179.9, 0.1]];
        let view = Projection::fit(&stops, &route, 400., 240.);
        assert!(view.position(stops[0]).0 < 0.01);
        assert!(view.position(stops[1]).0 > 0.99);
        assert!(view.position(route[0]).1 < view.position(stops[0]).1);
        assert!((0.0..1.0).contains(&view.position(route[1]).1));
        let center = Projection::fit(&stops[..1], &[], 400., 240.);
        assert_eq!(center.position(stops[0]), (0.5, 0.5));
        let broken = MapData {
            route: vec![[9., 91.], [9., 42.]],
            ..MapData::default()
        };
        assert!(broken.validate().is_err());
    }
}
