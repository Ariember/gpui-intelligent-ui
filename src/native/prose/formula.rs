//! Native TeX layout. The GPUI asset cache shares the expensive glyph work
//! across redraws and discards it with the views that reference the formula.
use super::*;
use gpui::{Asset, Image, ImageFormat, RenderImage, img};
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::{color::Color, math_style::MathStyle};

struct Formula;
#[derive(Clone)]
struct Raster {
    image: Arc<RenderImage>,
    size: [f32; 2],
}

impl Asset for Formula {
    type Source = (String, bool, Hsla);
    type Output = Result<Raster>;

    fn load(
        (src, inline, ink): Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let (svg, size) = typeset(&src, inline, ink)?;
            let image = Image::from_bytes(ImageFormat::Svg, svg.into_bytes())
                .to_image_data(renderer)
                .map_err(|_| Error::Invalid("formula image"))?;
            Ok(Raster { image, size })
        }
    }
}

fn typeset(tex: &str, inline: bool, ink: Hsla) -> Result<(String, [f32; 2])> {
    if tex.len() > 4096 || tex.chars().filter(|c| *c == '\\').count() > 512 {
        return Err(Error::Limit("formula size"));
    }
    let ast = ratex_parser::parse(tex).map_err(|_| Error::Invalid("formula syntax"))?;
    let rgb = ink.to_rgb();
    let style = if inline {
        MathStyle::Text
    } else {
        MathStyle::Display
    };
    let options = LayoutOptions::default()
        .with_style(style)
        .with_color(Color::new(rgb.r, rgb.g, rgb.b, rgb.a));
    let body = layout(&ast, &options);
    validate_layout(&body).map_err(|_| Error::Limit("formula layout"))?;
    let list = to_display_list(&body);
    let em = if inline { 16. } else { 20. };
    let padding = if inline { 1.5 } else { 4. };
    let w = list.width * em + 2. * padding;
    let h = (list.height + list.depth) * em + 2. * padding;
    if !(1.0..=3500.).contains(&w)
        || !(1.0..=1024.).contains(&h)
        || w * h > 1_000_000.
        || list.items.len() > 2048
    {
        return Err(Error::Limit("formula dimensions"));
    }
    // RaTeX's SVG dimensions are in points. 1.5 pt per logical pixel gives
    // a 2x raster in GPUI's 96 dpi SVG renderer for crisp high-DPI display.
    let svg = render_to_svg_with_color_syntax(
        &list,
        &SvgOptions {
            font_size: em * 1.5,
            padding: padding * 1.5,
            stroke_width: 1.2,
            embed_glyphs: true,
            ..SvgOptions::default()
        },
        SvgColorSyntax::Rgb,
    );
    if svg.len() > 4 * 1024 * 1024 {
        return Err(Error::Limit("formula glyphs"));
    }
    Ok((svg, [w as f32, h as f32]))
}

impl Frame<'_, '_> {
    pub(super) fn formula(&mut self, tex: String, inline: bool, key: &str) -> AnyElement {
        let source = (tex, inline, self.p.ink);
        let id = SharedString::from(key.to_owned());
        let asset = self.window.use_asset::<Formula>(&source, self.cx);
        self.ui.pending_assets |= asset.is_none();
        let formula = match asset {
            Some(Ok(raster)) => div()
                .w(px(raster.size[0]))
                .min_w(px(raster.size[0] * 0.70))
                .flex_shrink_1()
                .h(px(raster.size[1]))
                .id((id.clone(), 0usize))
                .role(Role::Image)
                .aria_label(source.0)
                .child(
                    img(raster.image)
                        .size_full()
                        .object_fit(gpui::ObjectFit::Contain),
                )
                .into_any_element(),
            Some(Err(_)) => col()
                .gap_1()
                .child(label(
                    self.lang
                        .pick("Unsupported or invalid formula", "公式无效或超出支持范围"),
                    12.,
                    self.p.warning,
                ))
                .child(label(source.0, 14., self.p.ink).font_family("Cambria Math"))
                .into_any_element(),
            None => div()
                .min_h(px(if inline { 20. } else { 36. }))
                .child(label("…", 14., self.p.muted))
                .into_any_element(),
        };
        if inline {
            formula
        } else {
            row()
                .id(id)
                .relative()
                .w_full()
                .py_2()
                .overflow_x_scroll()
                .child(div().flex_1())
                .child(formula)
                .child(div().flex_1())
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_fraction_scripts_matrix_integral_and_alignment_have_vector_glyphs() {
        for tex in [
            r"\frac{\sigma^2}{\sqrt{n}} + x_i^2",
            r"\int_{0}^{\infty}e^{-x^2}\,dx=\frac{\sqrt{\pi}}{2}",
            r"\begin{pmatrix}a&b\\c&d\end{pmatrix}",
            r"\sum_{k=1}^n k = \frac{n(n+1)}2",
            r"\begin{aligned}f(x)&=x^2\\ f'(x)&=2x\end{aligned}",
            r"\left\langle \vec{x},\vec{y}\right\rangle",
        ] {
            let (svg, [w, h]) =
                typeset(tex, false, Palette::light().ink).unwrap_or_else(|e| panic!("{tex}: {e}"));
            assert!(
                w > 20. && h > 15. && svg.contains("<path") && !svg.contains("<text"),
                "{tex} {w}x{h}"
            );
        }
        for invalid in [r"\frac{1}", r"\unknown{x}", r"{a", r"x^^2", &"{".repeat(30)] {
            assert!(
                typeset(invalid, false, Palette::light().ink).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn inline_layout_is_smaller_and_theme_is_part_of_the_output() {
        let tex = r"\sum_{k=0}^n k";
        let dark = typeset(tex, true, Palette::dark().ink).unwrap();
        let light = typeset(tex, true, Palette::light().ink).unwrap();
        assert_ne!(light.0, dark.0);
        assert!(typeset(tex, false, Palette::dark().ink).unwrap().1[1] > dark.1[1]);
        assert_eq!(
            typeset(&"x".repeat(4097), false, Palette::light().ink),
            Err(Error::Limit("formula size"))
        );
    }
}
