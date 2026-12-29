mod map;
mod video;
pub(in crate::native) use map::Camera;
pub(in crate::native) use map::MapReply;
pub use map::{MapData, MapRequest};

use super::{paint::Paint, *};
use gpui::{Image, ObjectFit, StyledImage, canvas, img};
use std::time::Instant;

const MAX_IMAGE_REQUESTS: usize = 32;

/// Resolve drawing and media assets through GPUI once per content hash.
/// Track pending and failed states separately for hosts taking snapshots.
struct Raster;
impl gpui::Asset for Raster {
    type Source = Arc<Image>;
    type Output = Result<Arc<gpui::RenderImage>>;
    fn load(
        source: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            source
                .to_image_data(renderer)
                .map_err(|_| Error::Invalid("image decoding failed"))
        }
    }
}

impl Frame<'_, '_> {
    pub(super) fn raster(
        &mut self,
        source: Arc<Image>,
        fit: ObjectFit,
        invalid: &'static str,
    ) -> AnyElement {
        match self.window.use_asset::<Raster>(&source, self.cx) {
            Some(Ok(image)) => img(image)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(fit)
                .into_any_element(),
            Some(Err(_)) => label(invalid, 12., self.p.danger).into_any_element(),
            None => {
                self.ui.pending_assets = true;
                label("…", 12., self.p.muted).into_any_element()
            }
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum ImageRequest {
    Url(String),
    Search(String),
}

impl ImageRequest {
    fn from_node(n: &Node) -> Option<Self> {
        match n.kind {
            C::Image if n.string(0).len() <= 8192 => {
                match crate::runtime::open_url(n.string(0)).ok()? {
                    Effect::OpenUrl { url } => Some(Self::Url(url)),
                    _ => None,
                }
            }
            C::SearchImage if !n.string(0).trim().is_empty() && n.string(0).len() <= 512 => {
                Some(Self::Search(n.text(0)))
            }
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct ImageAsset {
    pub image: Arc<Image>,
    pub source_url: Option<String>,
}

impl ImageAsset {
    pub fn new(image: Arc<Image>) -> Self {
        Self {
            image,
            source_url: None,
        }
    }
    pub fn source(mut self, url: impl Into<String>) -> Self {
        self.source_url = Some(url.into());
        self
    }
}

pub(super) enum Photo {
    Loading,
    Ready(ImageAsset),
    Failed(String),
}

impl IntelligentUi {
    /// Opt into receiving image requests. An untrusted URL must still pass
    /// the host's network policy before any retrieval.
    pub fn with_image_requests(mut self, enabled: bool) -> Self {
        self.image_requests = enabled;
        self
    }

    pub fn resolve_image(
        &mut self,
        request: &ImageRequest,
        response: std::result::Result<Arc<Image>, String>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.resolve_image_asset(request, response.map(ImageAsset::new), cx)
    }

    pub fn resolve_image_asset(
        &mut self,
        request: &ImageRequest,
        response: std::result::Result<ImageAsset, String>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some(slot) = self.images.get_mut(request) else {
            return Err(Error::Invalid("image request expired"));
        };
        *slot = match response {
            Ok(img) => Photo::Ready(img),
            Err(message) => Photo::Failed(message),
        };
        cx.notify();
        Ok(())
    }

    pub(super) fn image_events(&mut self, cx: &mut Context<Self>) {
        if !self.image_requests || self.document.partial {
            self.images.clear();
            return;
        }
        let mut active = HashSet::new();
        let mut requests = Vec::new();
        self.document.root.visit(&mut |n| {
            if active.len() < MAX_IMAGE_REQUESTS
                && let Some(request) = ImageRequest::from_node(n)
                && active.insert(request.clone())
            {
                requests.push(request);
            }
        });
        self.images.retain(|req, _| active.contains(req));
        for request in requests {
            if let std::collections::hash_map::Entry::Vacant(slot) =
                self.images.entry(request.clone())
            {
                slot.insert(Photo::Loading);
                self.request_image(request, cx);
            }
        }
    }
}

impl Frame<'_, '_> {
    pub(super) fn media(&mut self, n: &Node, key: &str) -> AnyElement {
        let p = self.p;
        let lang = self.lang;
        match n.kind {
            C::Map => self.map(n, key),
            C::Icon => {
                let size = match n.string(1) {
                    "sm" => 15.,
                    "lg" => 24.,
                    "xl" => 32.,
                    _ => 19.,
                };
                icon(n.string(0), size, p.color(n.string(2)).unwrap_or(p.ink))
            }
            C::Image | C::SearchImage => {
                let i = if n.kind == C::Image { 2 } else { 1 };
                let alt = n.text(i - 1);
                let ratio = n.number(i, 1.5).clamp(0.2, 5.) as f32;
                let mut base = col()
                    .relative()
                    .w_full()
                    .aspect_ratio(ratio)
                    .overflow_hidden()
                    .rounded(radius(n.value(i + 1), 12.))
                    .bg(p.surface)
                    .justify_center()
                    .items_center()
                    .gap(px(6.));
                let request = ImageRequest::from_node(n);
                let status = request.as_ref().and_then(|req| self.ui.images.get(req));
                if let Some(Photo::Ready(photo)) = status {
                    let fit = if n.string(i + 2) == "contain" {
                        ObjectFit::Contain
                    } else {
                        ObjectFit::Cover
                    };
                    let url = photo.source_url.clone();
                    base = base.child(self.raster(
                        photo.image.clone(),
                        fit,
                        lang.pick("Invalid image", "图片无效"),
                    ));
                    if let Some(url) = url {
                        let title = lang.pick("Source", "来源");
                        base = base.child(
                            self.clickable(
                                label(title, 11., p.ink)
                                    .bg(p.canvas.opacity(0.9))
                                    .rounded_sm()
                                    .px_1()
                                    .absolute()
                                    .right_2()
                                    .bottom_2(),
                                &format!("{key}.credit"),
                                title,
                                move |ui, _, cx| ui.link(&url, cx),
                            ),
                        );
                    }
                } else {
                    let caption = match status {
                        Some(Photo::Loading) => lang.pick("Loading…", "加载中…").to_owned(),
                        Some(Photo::Failed(message)) => message.clone(),
                        _ if request.is_none() => lang
                            .pick("Invalid image request", "图片请求无效")
                            .to_owned(),
                        _ if self.ui.image_requests && !self.ui.document.partial => lang
                            .pick("Image request limit reached", "图片请求已达上限")
                            .to_owned(),
                        _ => alt.clone(),
                    };
                    base = base.child(icon("image", 22., p.faint)).child(
                        label(caption, 12., p.muted)
                            .text_center()
                            .line_clamp(2)
                            .px_1(),
                    );
                    if matches!(status, Some(Photo::Failed(_)))
                        && let Some(req) = request
                    {
                        let title = lang.pick("Retry", "重试");
                        base = base.child(self.clickable(
                            label(title, 12., p.info).px_1(),
                            &format!("{key}.retry"),
                            title,
                            move |ui, _, cx| {
                                ui.images.remove(&req);
                                ui.retain_services();
                                cx.notify();
                            },
                        ));
                    }
                }
                base.id(SharedString::from(key.to_owned()))
                    .role(Role::Image)
                    .aria_label(alt)
                    .into_any_element()
            }
            C::YouTube => {
                let Some(url) = video::watch_url(n.string(0)) else {
                    return label(
                        lang.pick("Invalid YouTube ID", "视频 ID 无效"),
                        13.,
                        p.danger,
                    )
                    .into_any_element();
                };
                let title = if n.string(1).is_empty() {
                    "YouTube".to_owned()
                } else {
                    n.text(1)
                };
                let base = row()
                    .p_3()
                    .gap_3()
                    .border_1()
                    .border_color(p.border)
                    .rounded_lg()
                    .child(icon("circle-play", 23., p.danger))
                    .child(label(title.clone(), 14., p.ink))
                    .child(div().flex_1())
                    .child(icon("external-link", 16., p.muted));
                self.clickable(base, key, &title, move |this, _, cx| this.link(&url, cx))
                    .into_any_element()
            }
            C::Celebration => {
                self.active_celebrations.insert(key.to_owned());
                if !n.bool(0) {
                    self.ui.celebrations.remove(key);
                    return div().absolute().into_any_element();
                }
                let started = *self
                    .ui
                    .celebrations
                    .entry(key.into())
                    .or_insert_with(|| Some(Instant::now()));
                let elapsed = started.map_or(2., |s| s.elapsed().as_secs_f32());
                if self.ui.options.reduce_motion || elapsed >= 1.6 {
                    return div().absolute().into_any_element();
                }
                self.window.request_animation_frame();
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        let mut pen = Paint { window, cx, bounds };
                        for i in 0..60 {
                            let a = (i * 137 % 180) as f32 * std::f32::consts::PI / 180.;
                            let speed = 100. + (i * 181 % 150) as f32;
                            let x = pen.width() / 2. + elapsed * speed * a.cos();
                            let y = -25. - elapsed * speed * a.sin() + 175. * elapsed * elapsed;
                            pen.rect(
                                x,
                                y,
                                4. + (i % 3) as f32,
                                7.,
                                1.,
                                p.chart[i % 6].opacity((1.6 - elapsed).min(1.)),
                            );
                        }
                    },
                )
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(1.))
                .into_any_element()
            }
            _ => unreachable!(),
        }
    }
}
