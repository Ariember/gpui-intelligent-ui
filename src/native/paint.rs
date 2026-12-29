//! Shared native drawing operations, in logical pixels local to the canvas.
use gpui::{
    App, Bounds, FontWeight, Hsla, PathBuilder, Pixels, Point, TextAlign, Window, fill, point, px,
    size,
};

pub(super) struct Paint<'a> {
    pub window: &'a mut Window,
    pub cx: &'a mut App,
    pub bounds: Bounds<Pixels>,
}

impl Paint<'_> {
    pub fn width(&self) -> f32 {
        self.bounds.size.width.as_f32()
    }
    pub fn height(&self) -> f32 {
        self.bounds.size.height.as_f32()
    }
    pub fn point(&self, x: f32, y: f32) -> Point<Pixels> {
        self.bounds.origin + point(px(x), px(y))
    }
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Hsla) {
        if w <= 0. || h <= 0. || ![x, y, w, h].iter().all(|x| x.is_finite()) {
            return;
        }
        let rect = Bounds::new(self.point(x, y), size(px(w), px(h)));
        self.window
            .paint_quad(fill(rect, color).corner_radii(px(radius.min(w / 2.).min(h / 2.))));
    }
    pub fn dot(&mut self, x: f32, y: f32, r: f32, color: Hsla) {
        self.rect(x - r, y - r, 2. * r, 2. * r, r, color);
    }
    pub fn path(&mut self, builder: PathBuilder, color: Hsla) {
        match builder.build() {
            Ok(path) => self.window.paint_path(path, color),
            Err(_) => eprintln!("GPUI could not tessellate an OpenUI shape"),
        }
    }
    pub fn poly(&mut self, points: &[(f32, f32)], color: Hsla, stroke: f32, closed: bool) {
        if points.len() < 2 || points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
            return;
        }
        let mut path = if stroke > 0. {
            PathBuilder::stroke(px(stroke))
        } else {
            PathBuilder::fill()
        };
        path.move_to(self.point(points[0].0, points[0].1));
        for &(x, y) in &points[1..] {
            path.line_to(self.point(x, y));
        }
        if closed {
            path.close();
        }
        self.path(path, color);
    }
    pub fn text(
        &mut self,
        s: &str,
        position: (f32, f32),
        font_size: f32,
        color: Hsla,
        anchor: f32,
        weight: FontWeight,
    ) {
        if s.is_empty() {
            return;
        }
        let font_size = font_size * self.window.rem_size().as_f32() / 16.;
        let text = s.replace(['\n', '\r'], " ");
        let mut run = self.window.text_style().to_run(text.len());
        run.color = color;
        run.font.weight = weight;
        let line = self
            .window
            .text_system()
            .shape_line(text.into(), px(font_size), &[run], None);
        let x = position.0 - line.width().as_f32() * anchor;
        let origin = self.point(x, position.1 - font_size * 0.65);
        if line
            .paint(
                origin,
                px(font_size * 1.3),
                TextAlign::Left,
                None,
                self.window,
                self.cx,
            )
            .is_err()
        {
            eprintln!("GPUI could not paint an OpenUI canvas label");
        }
    }
}
