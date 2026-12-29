//! Offline illustrative routing over explicitly provided road geometry.
//! This graph has no traffic, turn restrictions, one-way or access data.
use super::MapData;
use crate::{Error, Result};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

type Point = [f64; 2];

fn valid([x, y]: Point) -> bool {
    (-180.0..=180.).contains(&x) && (-90.0..=90.).contains(&y)
}

fn metres(a: Point, b: Point) -> f64 {
    let dlat = (b[1] - a[1]).to_radians() * 0.5;
    let dlon = (b[0] - a[0]).to_radians() * 0.5;
    let h =
        dlat.sin().powi(2) + a[1].to_radians().cos() * b[1].to_radians().cos() * dlon.sin().powi(2);
    12_742_000. * h.sqrt().min(1.).asin()
}

/// Undirected street network. Shared line vertices identify junctions.
/// Coordinates are GeoJSON longitude, latitude pairs.
pub struct StreetNetwork {
    vertices: Vec<Point>,
    edges: Vec<Vec<(usize, u64)>>,
}

impl StreetNetwork {
    pub fn new(data: &MapData) -> Result<Self> {
        data.validate()?;
        let mut ids = HashMap::new();
        let mut vertices = Vec::new();
        let mut edges = Vec::<Vec<(usize, u64)>>::new();
        for road in data.streets.iter().chain(&data.major_roads) {
            let mut prev: Option<usize> = None;
            for &p in road {
                // Match endpoints at 1e-6 degrees, about 11 cm at the equator.
                let key = p.map(|v| (v * 1e6).round() as i32);
                let id = *ids.entry(key).or_insert_with(|| {
                    vertices.push(p);
                    edges.push(vec![]);
                    vertices.len() - 1
                });
                if let Some(other) = prev
                    && other != id
                {
                    let mm = (metres(vertices[other], p) * 1000.).round().max(1.) as u64;
                    edges[id].push((other, mm));
                    edges[other].push((id, mm));
                }
                prev = Some(id);
            }
        }
        if edges.iter().all(Vec::is_empty) {
            return Err(Error::Invalid("street network is empty"));
        }
        Ok(Self { vertices, edges })
    }

    fn nearest(&self, stop: Point, max_distance: f64) -> Result<usize> {
        if !valid(stop) {
            return Err(Error::Invalid("invalid stop coordinates"));
        }
        self.vertices
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.edges[*i].is_empty())
            .map(|(id, &p)| (id, metres(stop, p)))
            .filter(|&(_, d)| d <= max_distance)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|v| v.0)
            .ok_or(Error::Invalid("stop outside the street network"))
    }

    fn path(&self, from: usize, to: usize) -> Result<Vec<usize>> {
        let mut dist = vec![u64::MAX; self.vertices.len()];
        let mut previous = vec![usize::MAX; self.vertices.len()];
        let mut queue = BinaryHeap::new();
        queue.push(Reverse((0u64, from)));
        dist[from] = 0;
        while let Some(Reverse((c, id))) = queue.pop() {
            if c != dist[id] {
                continue;
            }
            if id == to {
                let mut path = vec![id];
                let mut cursor = id;
                while cursor != from {
                    cursor = previous[cursor];
                    path.push(cursor);
                }
                path.reverse();
                return Ok(path);
            }
            for &(next, weight) in &self.edges[id] {
                let candidate = c + weight;
                if candidate < dist[next] {
                    previous[next] = id;
                    dist[next] = candidate;
                    queue.push(Reverse((candidate, next)));
                }
            }
        }
        Err(Error::Invalid("no connected street path between stops"))
    }

    /// Shortest path between successive stops. Each stop is connected to its
    /// closest vertex within the supplied distance in metres. Disconnected
    /// streets and distant stops produce errors, never fabricated road paths.
    pub fn route(&self, stops: &[Point], max_snap_metres: f64) -> Result<Vec<Point>> {
        if !(2..=256).contains(&stops.len()) || !max_snap_metres.is_finite() || max_snap_metres < 0.
        {
            return Err(Error::Invalid("invalid stop count or snap distance"));
        }
        let mut from = self.nearest(stops[0], max_snap_metres)?;
        let mut result = vec![stops[0]];
        for &stop in &stops[1..] {
            let to = self.nearest(stop, max_snap_metres)?;
            let segment = self.path(from, to)?;
            for p in segment.into_iter().map(|i| self.vertices[i]).chain([stop]) {
                if result.last() != Some(&p) {
                    result.push(p);
                }
                if result.len() > 60_000 {
                    return Err(Error::Limit("route coordinates"));
                }
            }
            from = to;
        }
        if result.len() == 1 {
            result.push(stops[0]);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn road_graph_respects_stop_order_shortest_paths_and_disconnections() {
        let a = [1., 0.];
        let b = [1.01, 0.];
        let c = [1.02, 0.];
        let island = [2., 2.];
        let streets = vec![
            vec![a, [1.01, 0.02], c],
            vec![a, b],
            vec![c, b],
            vec![island, [2., 2.1]],
        ];
        let graph = StreetNetwork::new(&MapData {
            streets,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(graph.route(&[a, c, a], 5.).unwrap(), [a, b, c, b, a]);
        assert!(graph.route(&[a, island], 5.).is_err());
        assert!(graph.route(&[[1.1, 0.], c], 10.).is_err());
        assert!(graph.route(&[[1., f64::NAN], c], 50.).is_err());
    }
}
