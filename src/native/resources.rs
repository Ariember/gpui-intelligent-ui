//! Opaque, per-answer assets. No filesystem paths, URLs or network fallback.
use super::*;
use crate::host::check_resource_id;
use gpui::{Image, ObjectFit};

impl IntelligentUi {
    fn put_resource(
        &mut self,
        id: &str,
        image: std::result::Result<Arc<Image>, String>,
    ) -> Result<()> {
        check_resource_id(id)?;
        if !self.resources.contains_key(id) && self.resources.len() >= 32 {
            return Err(Error::Limit("host images"));
        }
        self.resources.insert(id.to_owned(), image);
        Ok(())
    }

    /// Preload an authorized image. Only visible with Capabilities::resources.
    pub fn with_resource(mut self, id: &str, image: Arc<Image>) -> Result<Self> {
        self.put_resource(id, Ok(image))?;
        Ok(self)
    }

    /// Supply the bytes (or a safe error) to this exact message.
    pub fn set_resource(
        &mut self,
        id: &str,
        image: std::result::Result<Arc<Image>, String>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.put_resource(id, image)?;
        cx.notify();
        Ok(())
    }
}

impl Frame<'_, '_> {
    pub(super) fn resources(&mut self, n: &Node, key: &str) -> AnyElement {
        let p = self.p;
        if n.kind == C::FileLink {
            let id = n.text(1);
            let line = n.value(2).as_u64().map(|v| v as u32);
            let title = n.text(0);
            let enabled = self.ui.capabilities.file_links;
            let color = if enabled { p.info } else { p.muted };
            let base = row()
                .gap_2()
                .child(icon("file-text", 15., color))
                .child(label(title.clone(), 13., color).when(enabled, |v| v.underline()))
                .when_some(line, |v, num| {
                    v.child(label(format!("L{num}"), 12., p.muted))
                });
            if !enabled {
                return base.into_any_element();
            }
            return self
                .clickable(base, key, &title, move |ui, _, cx| {
                    if ui.capabilities.file_links {
                        cx.emit(HostEvent::OpenFile {
                            resource_id: id.clone(),
                            line,
                        });
                    }
                })
                .into_any_element();
        }
        let items = n.value(0).as_array().map(Vec::as_slice).unwrap_or_default();
        if items.is_empty() {
            return label(self.lang.pick("No images", "暂无图片"), 13., p.muted).into_any_element();
        }
        let compare = n.kind == C::ImageCompare;
        let (w, probe) = self.measured(key);
        let mut out = col().relative().gap_2().child(probe);
        let mode = self
            .ui
            .selection
            .get(key)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let mut columns = ((w / 170.).floor() as u16)
            .clamp(1, if compare { 2 } else { 4 })
            .min(items.len() as u16);
        if compare {
            let mut toolbar = row().gap_1().flex_wrap();
            for (i, title) in [
                self.lang.pick("Both", "并排"),
                self.lang.pick("Before", "之前"),
                self.lang.pick("After", "之后"),
            ]
            .into_iter()
            .enumerate()
            {
                let active = mode == i;
                let id = key.to_owned();
                let base = label(title, 12., if active { p.info } else { p.muted })
                    .py_1()
                    .px_3()
                    .rounded_md()
                    .when(active, |v| v.bg(p.info.opacity(0.1)));
                toolbar = toolbar.child(
                    self.clickable(base, &format!("{key}.mode.{i}"), title, move |ui, _, cx| {
                        ui.selection.insert(id.clone(), i.to_string());
                        cx.notify();
                    })
                    .aria_selected(active),
                );
            }
            out = out.child(toolbar);
            if mode != 0 {
                columns = 1;
            }
        }
        let height = n
            .number(1, if compare { 220. } else { 135. })
            .clamp(80., 600.) as f32;
        let mut grid = div().grid().grid_cols(columns).gap(px(10.)).w_full();
        for (i, item) in items.iter().enumerate() {
            if compare && mode != 0 && mode != i + 1 {
                continue;
            }
            let id = item["id"].as_str().unwrap_or_default().to_owned();
            let caption = item["caption"].as_str().unwrap_or(&id).to_owned();
            let enabled = self.ui.capabilities.resources;
            let image = enabled
                .then(|| self.ui.resources.get(&id))
                .flatten()
                .cloned();
            let mut base = col()
                .relative()
                .justify_center()
                .items_center()
                .w_full()
                .h(px(height))
                .rounded(px(11.))
                .overflow_hidden()
                .bg(p.surface);
            let mut open = false;
            match image {
                Some(Ok(source)) => {
                    open = self.ui.capabilities.lightbox;
                    base = base.child(self.raster(
                        source,
                        ObjectFit::Contain,
                        self.lang.pick("Invalid image", "图片无效"),
                    ));
                    if open {
                        base = base.child(
                            div()
                                .absolute()
                                .top_2()
                                .right_2()
                                .bg(p.canvas.opacity(0.94))
                                .rounded_md()
                                .p(px(5.))
                                .child(icon("maximize-2", 14., p.ink)),
                        );
                    }
                }
                Some(Err(message)) => {
                    base = base.child(label(message, 12., p.danger).p_2());
                }
                None => {
                    let message = if enabled {
                        self.ui.pending_assets = true;
                        self.lang.pick("Waiting for image", "等待图片")
                    } else {
                        self.lang.pick("Image unavailable", "图片未启用")
                    };
                    base = base
                        .gap_2()
                        .child(icon("image", 18., p.muted))
                        .child(label(message, 12., p.muted));
                }
            }
            let tile = if open {
                self.clickable(
                    base,
                    &format!("{key}.image.{i}"),
                    &caption,
                    move |ui, _, cx| {
                        if ui.capabilities.resources
                            && ui.capabilities.lightbox
                            && matches!(ui.resources.get(&id), Some(Ok(_)))
                        {
                            cx.emit(HostEvent::Lightbox {
                                resource_id: id.clone(),
                            });
                        }
                    },
                )
                .into_any_element()
            } else {
                base.into_any_element()
            };
            grid = grid.child(
                col()
                    .gap_1()
                    .child(tile)
                    .child(label(caption, 12., p.muted)),
            );
        }
        out.child(grid).into_any_element()
    }
}
