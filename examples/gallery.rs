//! Offline OpenUI playground. Both the host shell and the answers are GPUI.
#[path = "gallery/catalog.rs"]
mod catalog;
use catalog::Sample;
use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, FontWeight, Hsla, Role, ScrollHandle, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, size, svg,
};
use gpui_component::{
    Root, Theme, ThemeMode,
    input::{Textarea, TextareaState},
};
#[cfg(test)]
use gpui_intelligent_ui::Runtime;
use gpui_intelligent_ui::{
    Capabilities, Effect, HostEvent, IntelligentUi, Language, Palette, Prepared, UiEvent,
};
use std::{collections::HashMap, path::PathBuf};

fn glyph(name: &str, color: Hsla) -> impl IntoElement {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(16.))
        .flex_shrink_0()
        .text_color(color)
}

struct Gallery {
    samples: Vec<Sample>,
    selected: usize,
    answers: HashMap<usize, Entity<IntelligentUi>>,
    editor: Option<Entity<TextareaState>>,
    dark: bool,
    menu: bool,
    feedback: Option<String>,
    scroll: ScrollHandle,
    preparation: Option<gpui::Task<()>>,
}

impl Gallery {
    fn new(samples: Vec<Sample>, selected: usize, dark: bool, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            samples,
            selected,
            answers: HashMap::new(),
            dark,
            menu: false,
            editor: None,
            feedback: None,
            scroll: ScrollHandle::new(),
            preparation: None,
        };
        this.select(selected, cx);
        this
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        self.editor = None;
        self.menu = false;
        self.feedback = None;
        self.scroll.set_offset(Default::default());
        self.preparation = None;
        if !self.answers.contains_key(&index) {
            let source = self.samples[index].source.clone();
            let parse = cx.background_spawn(async move { Prepared::parse(&source) });
            self.preparation = Some(cx.spawn(async move |weak, cx| {
                let prepared = parse.await;
                if let Some(gallery) = weak.upgrade() {
                    gallery.update(cx, |this, cx| {
                        if this.selected != index {
                            return;
                        }
                        this.preparation = None;
                        match prepared {
                            Ok(frame) => this.mount(index, IntelligentUi::from_prepared(frame), cx),
                            Err(error) => this.feedback = Some(error.to_string()),
                        }
                        cx.notify();
                    });
                }
            }));
        }
        cx.notify();
    }

    fn mount(&mut self, index: usize, view: IntelligentUi, cx: &mut Context<Self>) {
        let sample = &self.samples[index];
        let lang = if sample.group == "互动示例"
            || matches!(sample.id.as_str(), "dashboard" | "tool" | "compare")
        {
            Language::Chinese
        } else {
            Language::English
        };
        let local_map = matches!(sample.id.as_str(), "route" | "component-map" | "primitives");
        let answer = cx.new(|_| {
            let mut services = gpui_intelligent_ui::Services::default()
                .images(|img| async move { catalog::local_image(&img) });
            if local_map {
                services = services.maps(|req| async move { catalog::local_map(&req) });
            }
            let mut view = view
                .with_language(lang)
                .with_services(services)
                .with_capabilities(Capabilities {
                    tool_submit: sample.id == "tool",
                    file_links: sample.id == "timeline",
                    resources: sample.id == "compare",
                    lightbox: sample.id == "compare",
                });
            if sample.id == "compare" {
                for (id, subject) in [
                    ("bridge", "Golden Gate Bridge"),
                    ("houses", "Painted Ladies"),
                    ("island", "Alcatraz Island"),
                    ("cable", "San Francisco cable car"),
                ] {
                    let photo = catalog::local_image(&gpui_intelligent_ui::ImageRequest::Search(
                        subject.into(),
                    ))
                    .expect("bundled image");
                    view = view.with_resource(id, photo).expect("known image id");
                }
            }
            view
        });
        let mut attempted = false;
        cx.subscribe(&answer, move |this, answer, event: &HostEvent, cx| {
            match event {
                HostEvent::Submit { id, submission } => {
                    let reply = if submission.action_id != "export" {
                        Err("示例未授权此操作".into())
                    } else if !attempted {
                        attempted = true;
                        Err("模拟服务暂时不可用，请重试".into())
                    } else {
                        Ok(())
                    };
                    let id = *id;
                    let sender = answer.downgrade();
                    let delay = cx
                        .background_executor()
                        .timer(std::time::Duration::from_millis(600));
                    cx.spawn(async move |_, cx| {
                        delay.await;
                        if let Some(answer) = sender.upgrade() {
                            answer.update(cx, |ui, cx| ui.finish_submission(id, reply, cx));
                        }
                    })
                    .detach();
                }
                HostEvent::OpenFile { resource_id, line } => {
                    this.feedback = Some(format!(
                        "文件定位预览 · {resource_id} · L{}",
                        line.unwrap_or(1)
                    ))
                }
                HostEvent::Lightbox { resource_id } => {
                    this.feedback = Some(format!("灯箱事件预览 · {resource_id}"))
                }
                _ => return,
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&answer, move |this, answer, event: &UiEvent, cx| {
            match event {
                UiEvent::Changed => {
                    this.feedback = None;
                }
                UiEvent::Effect(effect) => {
                    this.feedback = Some(match effect {
                        Effect::CopyToClipboard { text } => {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                            "已复制到剪贴板".into()
                        }
                        Effect::OpenUrl { url } => format!("链接预览 · {url}"),
                        Effect::ToAssistant { message, form, .. } => {
                            format!("本地预览 · {message} · {} 个表单字段", form.len())
                        }
                    });
                }
                UiEvent::Query(q) => {
                    let response = catalog::demo_data(q);
                    if let Err(err) = answer.update(cx, |ui, cx| ui.resolve(q, response, cx)) {
                        this.feedback = Some(err.to_string());
                    }
                }
                UiEvent::Error(error) => this.feedback = Some(error.to_string()),
                UiEvent::Map(_) | UiEvent::Image(_) => {
                    this.feedback = Some("未配置该媒体服务".into())
                }
            }
            cx.notify();
        })
        .detach();
        self.answers.insert(index, answer);
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sample = &mut self.samples[self.selected];
        if let Some(editor) = &self.editor {
            let source = editor.read(cx).value().to_string();
            if source != sample.source {
                sample.source = source;
                self.answers.remove(&self.selected);
            }
            self.select(self.selected, cx);
        } else {
            self.feedback = None;
            self.editor = Some(cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(26)
                    .default_value(sample.source.clone())
            }));
            cx.notify();
        }
    }

    fn palette(&self) -> Palette {
        if self.dark {
            Palette::dark()
        } else {
            Palette::light()
        }
    }

    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let p = self.palette();
        let mut list = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(12.))
            .pb(px(16.))
            .id("samples")
            .overflow_y_scroll();
        let mut group = "";
        for (i, sample) in self.samples.iter().enumerate() {
            if sample.group != group {
                group = sample.group;
                list = list.child(
                    div()
                        .flex_shrink_0()
                        .pt(px(21.))
                        .pb(px(8.))
                        .px(px(11.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.faint)
                        .child(group),
                );
            }
            let active = i == self.selected;
            list = list.child(
                div()
                    .id(("sample", i))
                    .role(Role::Button)
                    .tab_index(0)
                    .aria_label(sample.name.clone())
                    .aria_selected(active)
                    .flex()
                    .items_center()
                    .gap_3()
                    .px(px(11.))
                    .h(px(37.))
                    .flex_shrink_0()
                    .rounded(px(9.))
                    .text_size(px(14.))
                    .text_color(if active { p.ink } else { p.muted })
                    .cursor_pointer()
                    .when(active, |e| {
                        e.bg(p.ink.opacity(0.075)).font_weight(FontWeight::SEMIBOLD)
                    })
                    .hover(|s| s.bg(p.ink.opacity(0.055)))
                    .focus_visible(|s| s.bg(p.info.opacity(0.11)))
                    .child(glyph(sample.icon, if active { p.ink } else { p.muted }))
                    .child(sample.name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.select(i, cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .w(px(211.))
            .h_full()
            .flex_shrink_0()
            .bg(p.surface)
            .border_r_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(21.))
                    .pt(px(23.))
                    .pb(px(3.))
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .size(px(25.))
                            .gap(px(3.))
                            .children((0..4).map(|i| {
                                div()
                                    .rounded(px(if i == 1 { 7. } else { 3. }))
                                    .bg(if i == 1 { p.chart[1] } else { p.ink })
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Intelligent UI"),
                    ),
            )
            .child(list)
            .child(
                div()
                    .px_5()
                    .py_3()
                    .border_t_1()
                    .border_color(p.border)
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(format!("OpenUI 1.0  ·  {} 个示例", self.samples.len())),
            )
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let sample = &self.samples[self.selected];
        let narrow = window.viewport_size().width < px(760.);
        let tiny = window.viewport_size().width < px(500.);
        let button = |name: &'static str, title: &'static str| {
            div()
                .id(name)
                .role(Role::Button)
                .aria_label(title)
                .tab_index(0)
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .h(px(32.))
                .min_w(px(32.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(p.muted)
                .hover(|s| s.bg(p.surface))
                .focus_visible(|s| s.bg(p.info.opacity(0.1)))
                .child(glyph(name, p.muted))
        };
        let mut bar = div()
            .flex()
            .w_full()
            .items_center()
            .gap_1()
            .h(px(58.))
            .flex_shrink_0()
            .px(px(if narrow { 12. } else { 26. }))
            .border_b_1()
            .border_color(p.border);
        if narrow {
            bar = bar.child(
                button("menu", "示例目录").on_click(cx.listener(|this, _, _, cx| {
                    this.menu = !this.menu;
                    cx.notify();
                })),
            );
        } else {
            bar = bar
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(p.muted)
                        .child(sample.group),
                )
                .child(glyph("chevron-right", p.faint));
        }
        let edit = if self.editor.is_some() {
            "运行"
        } else {
            "源码"
        };
        bar = bar
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(p.ink)
                    .font_weight(FontWeight::MEDIUM)
                    .child(sample.name.clone()),
            )
            .child(
                button("rotate-ccw", "重置状态").on_click(cx.listener(|this, _, _, cx| {
                    this.answers.remove(&this.selected);
                    this.select(this.selected, cx);
                })),
            )
            .child(
                button(if self.dark { "sun" } else { "moon" }, "切换主题").on_click(cx.listener(
                    |this, _, window, cx| {
                        this.dark = !this.dark;
                        Theme::change(
                            if this.dark {
                                ThemeMode::Dark
                            } else {
                                ThemeMode::Light
                            },
                            Some(window),
                            cx,
                        );
                        cx.refresh_windows();
                    },
                )),
            )
            .child(
                button(
                    if self.editor.is_some() {
                        "play"
                    } else {
                        "code-xml"
                    },
                    edit,
                )
                .when(!tiny, |el| {
                    el.px_3().border_1().border_color(p.border).child(edit)
                })
                .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx))),
            );
        let mut body = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(858.))
            .min_w_0()
            .flex_shrink_0()
            .gap_3()
            .px(px(if tiny { 17. } else { 36. }))
            .pt(px(if tiny { 20. } else { 33. }))
            .pb(px(48.));
        if let Some(editor) = &self.editor {
            body = body.child(
                Textarea::new(editor)
                    .aria_label("OpenUI Lang")
                    .font_family("Consolas")
                    .text_size(px(13.))
                    .h((window.viewport_size().height - px(180.)).max(px(250.))),
            );
        } else if self.preparation.is_some() {
            body = body.child(div().text_color(p.muted).child("正在准备示例…"));
        } else if let Some(answer) = self.answers.get(&self.selected) {
            if matches!(sample.id.as_str(), "sales" | "support") {
                body = body.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child("本地示例数据 · 未连接外部服务"),
                );
            }
            if matches!(sample.id.as_str(), "route" | "component-map" | "primitives") {
                body = body.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child("离线示例 · 旧金山市 DataSF 地图数据 · 仅供展示，非导航路线"),
                );
            }
            body = body.child(answer.clone());
        }
        let mut main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.canvas)
            .child(bar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .flex_1()
                    .min_h_0()
                    .id("answer-scroll")
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(body),
            );
        if let Some(message) = &self.feedback {
            main = main.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .bg(p.surface)
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.))
                            .line_clamp(3)
                            .child(message.clone()),
                    )
                    .child(button("x", "关闭").on_click(cx.listener(|this, _, _, cx| {
                        this.feedback = None;
                        cx.notify();
                    }))),
            );
        }
        let mut shell = div()
            .relative()
            .flex()
            .size_full()
            .bg(p.canvas)
            .text_color(p.ink)
            .tab_group()
            .when(cfg!(windows), |el| el.font_family("Microsoft YaHei UI"));
        if !narrow {
            shell = shell.child(self.sidebar(cx));
        }
        shell = shell.child(main);
        if narrow && self.menu {
            shell = shell.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .bg(p.ink.opacity(0.12))
                    .occlude()
                    .child(self.sidebar(cx))
                    .child(div().flex_1().h_full().id("dismiss").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.menu = false;
                            cx.notify();
                        },
                    ))),
            );
        }
        shell
    }
}

struct Options {
    program: String,
    dark: bool,
    width: f32,
    height: f32,
    capture: Option<PathBuf>,
    file: Option<PathBuf>,
}
impl Options {
    fn parse() -> Self {
        let mut options = Self {
            program: "dashboard".into(),
            dark: false,
            width: 1120.,
            height: 880.,
            capture: None,
            file: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut next = || {
                args.next()
                    .unwrap_or_else(|| panic!("missing value for {arg}"))
            };
            match arg.as_str() {
                "--dark" => options.dark = true,
                "--width" => options.width = next().parse().expect("width"),
                "--height" => options.height = next().parse().expect("height"),
                "--program" => options.program = next(),
                "--file" => options.file = Some(next().into()),
                "--capture" if cfg!(feature = "visual-tests") => {
                    options.capture = Some(next().into())
                }
                _ => panic!("unknown option: {arg}"),
            }
        }
        options
    }
}

fn main() {
    let options = Options::parse();
    let mut samples = catalog::samples();
    let selected = if let Some(file) = options.file {
        let source = std::fs::read_to_string(file).expect("read .oui");
        samples.insert(
            0,
            Sample {
                id: "file".into(),
                name: "本地文件".into(),
                icon: "file",
                group: "本地",
                source,
            },
        );
        0
    } else {
        samples
            .iter()
            .position(|s| s.id == options.program)
            .expect("unknown program")
    };
    let capture = options.capture.is_some();
    let result = std::rc::Rc::new(std::cell::Cell::new(!capture));
    let exit = result.clone();
    gpui_intelligent_ui::standalone_application().run(move |cx: &mut App| {
        gpui_component::init(cx);
        Theme::change(
            if options.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            None,
            cx,
        );
        let requested = size(px(options.width), px(options.height));
        let initial = if capture {
            size(requested.width - px(1.), requested.height)
        } else {
            requested
        };
        let bounds = Bounds::centered(None, initial, cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let on_capture = exit.clone();
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                show: !capture,
                focus: !capture,
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Intelligent UI · GPUI");
                let view = cx.new(|cx| Gallery::new(samples, selected, options.dark, cx));
                #[cfg(feature = "visual-tests")]
                if let Some(path) = options.capture {
                    // Hidden Windows swap chains start at 1x1 until the first WM_SIZE.
                    let gallery = view.clone();
                    window.resize(requested);
                    window
                        .spawn(cx, async move |cx| {
                            let save: gpui::Result<()> = async {
                                let mut ready = 0;
                                for _ in 0..80 {
                                    cx.background_executor()
                                        .timer(std::time::Duration::from_millis(75))
                                        .await;
                                    let loading = cx.update(|window, cx| {
                                        window.draw(cx).clear(cx);
                                        let state = gallery.read(cx);
                                        state
                                            .answers
                                            .get(&state.selected)
                                            .is_none_or(|ui| ui.read(cx).is_loading())
                                    })?;
                                    ready = if loading { 0 } else { ready + 1 };
                                    if ready >= 4 {
                                        break;
                                    }
                                }
                                if ready < 4 {
                                    return Err(std::io::Error::new(
                                        std::io::ErrorKind::TimedOut,
                                        "GPUI assets did not settle before capture",
                                    )
                                    .into());
                                }
                                let image = cx.update(|window, _| window.render_to_image())??;
                                if image.width() < 100 || image.height() < 100 {
                                    return Err(std::io::Error::other(
                                        "GPUI did not size the capture target",
                                    )
                                    .into());
                                }
                                cx.background_executor()
                                    .spawn(async move { image.save(path) })
                                    .await?;
                                Ok(())
                            }
                            .await;
                            match save {
                                Ok(()) => on_capture.set(true),
                                Err(e) => eprintln!("Capture failed: {e}"),
                            }
                            cx.update(|_, cx| cx.quit()).expect("quit after capture");
                        })
                        .detach();
                }
                #[cfg(not(feature = "visual-tests"))]
                let _ = on_capture;
                cx.new(|cx| Root::new(view, window, cx))
            },
        );
        cx.spawn(async move |cx| {
            if let Err(err) = opening.await {
                eprintln!("Could not open GPUI window: {err:#}");
                exit.set(false);
                cx.update(|cx| cx.quit());
            } else if !capture {
                cx.update(|cx| cx.activate(true));
            }
        })
        .detach();
    });
    if !result.get() {
        std::process::exit(1);
    }
}

#[test]
fn offline_routes_recompute_for_filtered_and_reordered_stops() {
    use gpui_intelligent_ui::MapRequest;
    let route = catalog::samples()
        .into_iter()
        .find(|s| s.id == "route")
        .unwrap();
    let doc = Runtime::parse(&route.source).unwrap().render().unwrap();
    let mut locations = Vec::new();
    doc.root.visit(&mut |node| {
        if node.kind == gpui_intelligent_ui::Component::MapMarker {
            locations.push([
                node.value(2).as_f64().unwrap(),
                node.value(1).as_f64().unwrap(),
            ]);
        }
    });
    assert_eq!(locations.len(), 8);
    let mut request = MapRequest {
        locations,
        route: true,
    };
    let map = catalog::local_map(&request).unwrap();
    map.validate().unwrap();
    assert!(request.locations.iter().all(|p| map.route.contains(p)));
    assert!(map.route.len() > 100);
    request.locations.reverse();
    let reversed = catalog::local_map(&request).unwrap();
    assert_ne!(map.route, reversed.route);
    assert_eq!(reversed.route.first(), request.locations.first());
    request.locations = vec![request.locations[0], request.locations[3]];
    let short = catalog::local_map(&request).unwrap();
    assert!(short.route.len() > 2 && short.route.len() < map.route.len());
    assert_eq!(short.route.last(), request.locations.last());
    request.route = false;
    assert!(catalog::local_map(&request).unwrap().route.is_empty());
}

#[test]
fn every_gallery_program_has_a_renderable_root() {
    for sample in catalog::samples() {
        let mut runtime =
            Runtime::parse(&sample.source).unwrap_or_else(|e| panic!("{}: {e}", sample.id));
        let doc = runtime
            .render()
            .unwrap_or_else(|e| panic!("{}: {e}", sample.id));
        for (query, _) in doc.queries {
            let data = catalog::demo_data(&query).expect("registered demo");
            runtime.resolve(&query, Ok(data)).unwrap();
        }
        let doc = runtime.render().unwrap();
        assert!(doc.warnings.is_empty(), "{}: {:?}", sample.id, doc.warnings);
    }
}
