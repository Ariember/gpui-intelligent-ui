use crate::Value;
use gpui::{
    AnyElement, AssetSource, Hsla, IntoElement, Length, Pixels, Styled, px, relative, rgb, rgba,
    svg,
};
use gpui_kit_assets::AllAssets;

/// OpenUI semantic roles. Override any field to match the embedding workbench.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub canvas: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub surface: Hsla,
    pub border: Hsla,
    pub info: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub purple: Hsla,
    pub pink: Hsla,
    pub chart: [Hsla; 6],
}

impl Palette {
    pub fn light() -> Self {
        Self {
            canvas: rgb(0xffffff).into(),
            ink: rgb(0x171819).into(),
            muted: rgb(0x62656a).into(),
            faint: rgb(0x81858c).into(),
            surface: rgb(0xf5f6f7).into(),
            border: rgb(0xe4e5e8).into(),
            info: rgb(0x0869cf).into(),
            success: rgb(0x00805d).into(),
            warning: rgb(0x8a5300).into(),
            danger: rgb(0xc1322c).into(),
            purple: rgb(0x7040c1).into(),
            pink: rgb(0xb7377c).into(),
            chart: [0x0285ff, 0x00a67d, 0x8b5cf6, 0xf4a340, 0xe46d91, 0x4b9ca6]
                .map(|c| rgb(c).into()),
        }
    }
    pub fn dark() -> Self {
        Self {
            canvas: rgb(0x1c1d1f).into(),
            ink: rgb(0xf4f5f6).into(),
            muted: rgb(0xb4b8c0).into(),
            faint: rgb(0x969aa4).into(),
            surface: rgb(0x282a2e).into(),
            border: rgb(0x3c4046).into(),
            info: rgb(0x71b9ff).into(),
            success: rgb(0x5bcf9c).into(),
            warning: rgb(0xf0b84f).into(),
            danger: rgb(0xff7d74).into(),
            purple: rgb(0xb49cff).into(),
            pink: rgb(0xf28cc0).into(),
            chart: [0x3d9dff, 0x22bf91, 0xa07cff, 0xf6ae55, 0xec84a3, 0x5fb3bd]
                .map(|c| rgb(c).into()),
        }
    }
    pub fn color(self, name: &str) -> Option<Hsla> {
        Some(match name {
            "ink" | "primary" => self.ink,
            "muted" | "neutral" => self.muted,
            "faint" => self.faint,
            "surface" => self.surface,
            "canvas" => self.canvas,
            "border" => self.border,
            "info" => self.info,
            "success" => self.success,
            "warning" => self.warning,
            "danger" => self.danger,
            "purple" => self.purple,
            "pink" => self.pink,
            "transparent" => rgba(0).into(),
            _ if name.starts_with("chart") => {
                let i = name[5..].parse::<usize>().ok()?.checked_sub(1)?;
                *self.chart.get(i)?
            }
            _ => {
                let c = name.parse::<svgtypes::Color>().ok()?;
                rgba(u32::from_be_bytes([c.red, c.green, c.blue, c.alpha])).into()
            }
        })
    }
    pub(super) fn background(self, name: &str) -> Option<Hsla> {
        self.color(name).map(|v| match name {
            "info" | "success" | "warning" | "danger" | "purple" | "pink" | "neutral" => {
                v.opacity(0.12)
            }
            _ => v,
        })
    }
}

pub(super) fn radius(v: &Value, default: f32) -> Pixels {
    px(match v.as_str() {
        Some("sm") => 6.,
        Some("md") => 10.,
        Some("lg") => 12.,
        Some("xl") => 16.,
        Some("full") => 999.,
        _ => v.as_f64().map_or(default, |n| n.clamp(0., 999.) as f32),
    })
}

pub(super) fn length(v: &Value) -> Option<Length> {
    if let Some(s) = v.as_str()
        && let Some(pct) = s.strip_suffix('%')
    {
        let value = pct.trim().parse::<f32>().ok()?;
        return value
            .is_finite()
            .then(|| relative(value.clamp(0., 100.) / 100.).into());
    }
    let value = v
        .as_f64()
        .or_else(|| v.as_str()?.trim_end_matches("px").parse().ok())?;
    value
        .is_finite()
        .then(|| px(value.clamp(0., 4096.) as f32).into())
}

pub(super) fn spacing(v: &Value, default: f32) -> Pixels {
    px(v.as_f64().map_or(default, |n| n.clamp(0., 32.) as f32 * 4.))
}

pub(super) fn icon(name: &str, size: f32, color: Hsla) -> AnyElement {
    let name = match name {
        "check-circle" => "circle-check",
        "check-circle-2" => "circle-check-big",
        "alert-circle" => "circle-alert",
        "alert-triangle" => "triangle-alert",
        "help-circle" => "circle-help",
        "x-circle" => "circle-x",
        "bar-chart-3" => "chart-column",
        "trash-2" => "trash",
        other => other,
    };
    let valid = name.len() <= 64
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
    let asset = valid
        .then(|| AllAssets.load(&format!("icons/{name}.svg")).ok().flatten())
        .flatten();
    if let Some(data) = asset {
        svg()
            .data(&data)
            .size(px(size))
            .flex_shrink_0()
            .text_color(color)
            .into_any_element()
    } else {
        use gpui::ParentElement;
        gpui::div()
            .size(px(size))
            .text_size(px(size * 0.8))
            .text_center()
            .text_color(color)
            .child("◇")
            .into_any_element()
    }
}
