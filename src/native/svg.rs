//! Only the OpenUI drawing vocabulary reaches GPUI's native SVG renderer.
//! Attributes are serialized from validated numbers, matrices and colours.
//! No external references, arbitrary attributes, or raw markup are accepted.
use super::*;
use gpui::{Image, ImageFormat, ObjectFit};
use std::fmt::Write as _;
use svgtypes::{PathParser, PathSegment, Transform};

fn paint(out: &mut String, attr: &str, ink: Option<Hsla>) {
    if let Some(ink) = ink {
        let color = ink.to_rgb();
        let rgb = u32::from(color) >> 8;
        let _ = write!(out, " {attr}=\"#{rgb:06x}\" {attr}-opacity=\"{}\"", color.a);
    } else {
        let _ = write!(out, " {attr}=\"none\"");
    }
}

fn path_valid(path: &str) -> bool {
    if path.len() > 65536
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" \t\r\n+-.,".contains(&b))
    {
        return false;
    }
    let mut segments = PathParser::from(path);
    if !matches!(segments.next(), Some(Ok(PathSegment::MoveTo { .. }))) {
        return false;
    }
    segments.enumerate().all(|(i, s)| i < 4096 && s.is_ok())
}

fn shape(out: &mut String, n: &Node, p: Palette) -> Result<()> {
    if out.len() > 1024 * 1024 {
        return Err(Error::Limit("SVG size"));
    }
    let num = |i| n.number(i, 0.).clamp(-1e6, 1e6);
    let alpha = |i| n.number(i, 1.).clamp(0., 1.);
    let (x, y) = (num(0), num(1));
    let (index, tag) = match n.kind {
        C::G => {
            let group = n.string(1);
            let t = if group.trim().is_empty() {
                Transform::default()
            } else {
                let Ok(t) = group.parse::<Transform>() else {
                    return Ok(());
                };
                t
            };
            let Transform { a, b, c, d, e, f } = t;
            if ![a, b, c, d, e, f].iter().all(|q| q.abs() < 1e6) {
                return Ok(());
            }
            let _ = write!(
                out,
                r#"<g transform="matrix({a} {b} {c} {d} {e} {f})" opacity="{}">"#,
                alpha(2)
            );
            for child in n.nodes(0) {
                shape(out, child, p)?;
            }
            out.push_str("</g>");
            return Ok(());
        }
        C::SvgText => {
            let anchor = match n.string(5) {
                "middle" => "middle",
                "end" => "end",
                _ => "start",
            };
            let weight = match n.string(6) {
                "semibold" => 600,
                "medium" => 500,
                _ => 400,
            };
            let size = n.number(3, 12.).clamp(0.5, 1024.);
            let _ = write!(
                out,
                r#"<text x="{y}" y="{}" font-size="{size}" font-weight="{weight}" text-anchor="{anchor}""#,
                num(2)
            );
            paint(out, "fill", p.color(n.string(4)).or(Some(p.ink)));
            out.push('>');
            for ch in n.string(0).chars() {
                match ch {
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '&' => out.push_str("&amp;"),
                    '\n' | '\r' | '\t' => out.push(' '),
                    c if !c.is_control() => out.push(c),
                    _ => {}
                }
            }
            out.push_str("</text>");
            return Ok(());
        }
        C::Rect if num(2) > 0. && num(3) > 0. => (
            4,
            format!(
                r#"<rect x="{x}" y="{y}" width="{}" height="{}" rx="{}""#,
                num(2),
                num(3),
                num(8).max(0.)
            ),
        ),
        C::Circle if num(2) > 0. => (3, format!(r#"<circle cx="{x}" cy="{y}" r="{}""#, num(2))),
        C::Ellipse if num(2) > 0. && num(3) > 0. => (
            4,
            format!(
                r#"<ellipse cx="{x}" cy="{y}" rx="{}" ry="{}""#,
                num(2),
                num(3)
            ),
        ),
        C::Line => (
            4,
            format!(r#"<line x1="{x}" y1="{y}" x2="{}" y2="{}""#, num(2), num(3)),
        ),
        C::Path if path_valid(n.string(0)) => (1, format!(r#"<path d="{}""#, n.string(0))),
        C::Polygon | C::Polyline => {
            let points = n.string(0);
            if points.len() > 65536
                || !points
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b" \t\r\n+-.eE,".contains(&b))
            {
                return Ok(());
            }
            let element = if n.kind == C::Polygon {
                "polygon"
            } else {
                "polyline"
            };
            (1, format!(r#"<{element} points="{points}""#))
        }
        _ => return Ok(()),
    };
    let (fill, stroke, s) = if n.kind == C::Line {
        (None, p.color(n.string(index)).or(Some(p.ink)), index)
    } else {
        let stroke = p.color(n.string(index + 1));
        let fill = p.color(n.string(index)).or_else(|| {
            (n.value(index).is_null()
                && stroke.is_none()
                && !matches!(n.kind, C::Path | C::Polyline))
            .then_some(p.ink)
        });
        (fill, stroke, index + 1)
    };
    out.push_str(&tag);
    paint(out, "fill", fill);
    paint(out, "stroke", stroke);
    let sw = n.number(s + 1, 2.).clamp(0., 1e4);
    let _ = write!(out, r#" stroke-width="{sw}" opacity="{}"/>"#, alpha(s + 2));
    Ok(())
}

fn viewport(n: &Node) -> Result<[f64; 4]> {
    let mut values = n
        .string(1)
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty());
    let mut view = [0.; 4];
    for v in &mut view {
        *v = values
            .next()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.abs() <= 1e6)
            .ok_or(Error::Invalid("SVG viewBox"))?;
    }
    if values.next().is_some() || view[2] < 1e-4 || view[3] < 1e-4 {
        return Err(Error::Invalid("SVG viewBox"));
    }
    Ok(view)
}

fn encode(n: &Node, p: Palette, [x, y, w, h]: [f64; 4], width: f32) -> Result<String> {
    let target = (width as f64 * 2.).clamp(64., 2560.);
    let scale = (target / w)
        .min(2048. / h)
        .min((2_000_000. / (w * h)).sqrt());
    let (tw, th) = ((scale * w).round().max(1.), (scale * h).round().max(1.));
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x} {y} {w} {h}" width="{tw}" height="{th}" font-family="Segoe UI, Microsoft YaHei UI, sans-serif">"#
    );
    for child in n.nodes(0) {
        shape(&mut out, child, p)?;
    }
    if out.len() > 1024 * 1024 {
        return Err(Error::Limit("SVG size"));
    }
    out.push_str("</svg>");
    Ok(out)
}

impl Frame<'_, '_> {
    pub(super) fn drawing(&mut self, n: &Node, key: &str) -> AnyElement {
        let p = self.p;
        let (width, probe) = self.measured(key);
        let asset = viewport(n).and_then(|view| {
            let width = if let Some(h) = n.value(4).as_f64() {
                width.min((h * view[2] / view[3]) as f32)
            } else {
                width
            };
            Ok((view, encode(n, p, view, width)?))
        });
        let ([_, _, w, h], svg) = match asset {
            Ok(data) => data,
            Err(err) => {
                return label(
                    format!("{} · {err}", self.lang.pick("Invalid drawing", "图形无效")),
                    12.,
                    p.danger,
                )
                .into_any_element();
            }
        };
        let mut base = div().relative().min_w_0().max_w_full().overflow_hidden();
        base = if let Some(w) = length(n.value(3)) {
            base.w(w)
        } else {
            base.w_full()
        };
        if let Some(h) = length(n.value(4)) {
            base = base.h(h);
        } else {
            base = base.aspect_ratio((w / h).clamp(0.08, 32.) as f32);
        }
        let fallback = self.lang.pick("Unable to draw SVG", "SVG 绘制失败");
        base.id(SharedString::from(key.to_owned()))
            .role(Role::Image)
            .aria_label(n.text(2))
            .child(probe)
            .child(self.raster(
                Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())),
                ObjectFit::Contain,
                fallback,
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn xml(src: &str) -> String {
        let doc = Runtime::parse(src).unwrap().render().unwrap();
        encode(
            &doc.root,
            Palette::light(),
            viewport(&doc.root).unwrap(),
            600.,
        )
        .unwrap()
    }
    #[test]
    fn labels_share_group_transform_and_cannot_add_markup() {
        let svg = xml(
            r#"root=Svg([G([SvgText("a & b </text><image>",3,8,14,"info","middle","semibold"),Rect(0,0,8,12,"warning",null,null,0.4,2)],"rotate(90 8 8)",0.5)],"0 0 20 20")"#,
        );
        assert!(svg.contains("matrix(") && svg.contains("opacity=\"0.5\""));
        assert!(svg.contains("text-anchor=\"middle\"") && svg.contains("font-weight=\"600\""));
        assert!(
            !svg.contains("<image>") && svg.contains("&lt;/text&gt;") && svg.contains("a &amp; b")
        );
        assert!(svg.contains("rx=\"2\""));
    }
    #[test]
    fn groups_include_every_generated_child() {
        let svg =
            xml(r#"root=Svg([G([Line(0,0,0,1),@Each(@Range(1,4),"i",Line(i,0,i,1))])],"0 0 4 1")"#);
        assert_eq!(svg.matches("<line ").count(), 4);
    }

    #[test]
    fn svg_input_cannot_smuggle_external_attributes() {
        let svg = xml(
            r#"root=Svg([G([Circle(10,10,8)],"scale(1 2 3)"),Path("M0 0\"/><image/>"),Polyline("<bad>"),Path("M0 0 Q2 1 2 2 A3 3 0 0 1 9 9 Z","success")],"0 0 10 10")"#,
        );
        assert!(!svg.contains("<image") && !svg.contains("<bad>") && !svg.contains("<circle"));
        assert_eq!(svg.matches("<path").count(), 1);
    }
}
