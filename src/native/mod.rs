//! Host-embeddable GPUI view. Call gpui_component::init once in the application.
mod block;
mod controls;
mod details;
mod host;
pub use host::{HostEvent, SubmissionId, SubmissionState, ViewOptions};
mod layout;
mod media;
mod paint;
mod plot;
mod popup;
mod prose;
mod resources;
mod services;
mod streets;
pub use services::Services;
pub use streets::StreetNetwork;
mod svg;
mod switch;
mod table;
mod theme;
pub use block::{AnswerBlock, BlockEvent};
pub use media::{ImageAsset, ImageRequest, MapData, MapRequest};
pub use switch::Switch;
pub use theme::Palette;

use crate::{
    Arg, Component as C, Document, Effect, Error, Node, Prepared, Program, Query, QueryStatus,
    Result, Runtime, Value, functions::display,
};
use gpui::{
    AnyElement, App, Context, Div, EventEmitter, FontWeight, Hsla, Role, SharedString, Stateful,
    Window, div, prelude::*, px,
};
use gpui_component::ActiveTheme;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};
use theme::{icon, length, radius, spacing};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    Chinese,
}

impl Language {
    pub(crate) fn pick(self, en: &'static str, zh: &'static str) -> &'static str {
        if self == Self::Chinese { zh } else { en }
    }
}

/// Subscribe once per message with Context::subscribe. No action is performed
/// by the library outside the view: the host accepts or rejects each effect.
#[derive(Debug, Clone)]
pub enum UiEvent {
    Changed,
    Effect(Effect),
    Query(Query),
    Image(ImageRequest),
    Map(MapRequest),
    Error(Error),
}

type Renderer = dyn Fn(&Node, &mut Window, &mut App) -> Option<AnyElement>;

/// A reactive GPUI entity, typically stored alongside the message ID.
pub struct IntelligentUi {
    runtime: Runtime,
    document: Document,
    options: ViewOptions,
    host_frame: bool,
    capabilities: crate::Capabilities,
    submission: SubmissionState,
    last_size: Option<gpui::Size<gpui::Pixels>>,
    renderer: Option<Rc<Renderer>>,
    error: Option<Error>,
    errors: BTreeMap<String, String>,
    fields: HashMap<String, controls::Field>,
    tables: HashMap<String, table::TableState>,
    expanded: HashSet<String>,
    selection: HashMap<String, String>,
    widths: HashMap<String, f32>,
    timers: HashMap<String, controls::Countdown>,
    jobs: services::Jobs,
    pending_assets: bool,
    images: HashMap<ImageRequest, media::Photo>,
    resources: HashMap<String, std::result::Result<Arc<gpui::Image>, String>>,
    image_requests: bool,
    map_requests: bool,
    maps: Vec<(MapRequest, media::MapReply)>,
    cameras: HashMap<String, media::Camera>,
    celebrations: HashMap<String, Option<std::time::Instant>>,
}

impl EventEmitter<UiEvent> for IntelligentUi {}

impl IntelligentUi {
    pub fn parse(source: &str) -> Result<Self> {
        Self::new(Runtime::parse(source)?)
    }
    pub fn new(runtime: Runtime) -> Result<Self> {
        Ok(Self::from_prepared(runtime.prepare()?))
    }

    /// Mount an already evaluated first frame on the foreground thread.
    pub fn from_prepared(mut prepared: Prepared) -> Self {
        // A host may mount a cloned runtime in several messages.
        prepared.runtime.revision = crate::Revision::next();
        Self {
            runtime: prepared.runtime,
            document: prepared.document,
            options: ViewOptions::default(),
            host_frame: false,
            capabilities: crate::Capabilities::default(),
            submission: SubmissionState::Idle,
            last_size: None,
            renderer: None,
            error: None,
            errors: BTreeMap::new(),
            fields: HashMap::new(),
            tables: HashMap::new(),
            expanded: HashSet::new(),
            selection: HashMap::new(),
            widths: HashMap::new(),
            timers: HashMap::new(),
            jobs: services::Jobs::default(),
            pending_assets: false,
            images: HashMap::new(),
            resources: HashMap::new(),
            image_requests: false,
            map_requests: false,
            maps: Vec::new(),
            cameras: HashMap::new(),
            celebrations: HashMap::new(),
        }
    }

    pub fn with_language(mut self, language: Language) -> Self {
        self.options.language = language;
        self
    }
    pub fn with_palette(mut self, palette: Palette) -> Self {
        self.options.palette = Some(palette);
        self
    }
    pub fn with_motion(mut self, enabled: bool) -> Self {
        self.options.reduce_motion = !enabled;
        self
    }

    /// Share an enclosing panel's border and padding with the root card.
    /// Enabled by default for AnswerBlock, disabled for standalone views.
    pub fn with_host_frame(mut self, framed: bool) -> Self {
        self.host_frame = framed;
        self
    }

    /// Supply a native element from the host for any node, e.g. a cached photo,
    /// map or formula. Return None to use the default GPUI implementation.
    pub fn with_renderer(
        mut self,
        renderer: impl Fn(&Node, &mut Window, &mut App) -> Option<AnyElement> + 'static,
    ) -> Self {
        self.renderer = Some(Rc::new(renderer));
        self
    }

    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }
    pub fn document(&self) -> &Document {
        &self.document
    }
    /// True while this frame awaits a service or GPUI's asynchronous rasterizer.
    /// Completed failures have their own display state and are not pending.
    pub fn is_loading(&self) -> bool {
        self.document.partial
            || self.pending_assets
            || self
                .document
                .queries
                .iter()
                .any(|(_, s)| *s == QueryStatus::Pending)
            || self
                .images
                .values()
                .any(|photo| matches!(photo, media::Photo::Loading))
            || self
                .maps
                .iter()
                .any(|(_, m)| matches!(m, media::MapReply::Loading))
    }
    pub fn set_palette(&mut self, palette: Option<Palette>, cx: &mut Context<Self>) {
        self.options.palette = palette;
        cx.notify();
    }

    pub fn update_program(&mut self, program: Program, cx: &mut Context<Self>) -> Result<()> {
        let mut next = self.runtime.clone();
        next.update_program(program)?;
        self.replace(next, false, cx)
    }

    /// Simulate an edit and send UiEvent::Changed. For host synchronization use apply_patch.
    pub fn set(&mut self, key: &str, value: Value, cx: &mut Context<Self>) -> Result<()> {
        let mut next = self.runtime.clone();
        next.set(key, value)?;
        self.replace(next, true, cx)
    }

    pub fn resolve(
        &mut self,
        query: &Query,
        result: std::result::Result<Value, String>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut next = self.runtime.clone();
        next.resolve(query, result)?;
        self.replace(next, false, cx)
    }

    fn replace(&mut self, runtime: Runtime, changed: bool, cx: &mut Context<Self>) -> Result<()> {
        self.install(runtime.prepare()?, changed, cx);
        Ok(())
    }

    fn install(&mut self, prepared: Prepared, changed: bool, cx: &mut Context<Self>) {
        let Prepared {
            mut runtime,
            document,
        } = prepared;
        if self.runtime.state() != runtime.state()
            || !Arc::ptr_eq(&self.runtime.program, &runtime.program)
        {
            self.cancel_pending();
        }
        runtime.retain_active(&document);
        self.error = None;
        self.errors
            .retain(|k, _| self.runtime.state().get(k) == runtime.state().get(k));
        self.runtime = runtime;
        self.document = document;
        self.retain_services();
        if changed {
            cx.emit(UiEvent::Changed);
        }
        cx.notify();
    }

    fn report(&mut self, error: Error, cx: &mut Context<Self>) {
        if let Error::Validation(fields) = &error {
            self.errors = fields.clone();
        } else {
            self.error = Some(error.clone());
        }
        cx.emit(UiEvent::Error(error));
        cx.notify();
    }

    fn change(&mut self, key: &str, value: Value, cx: &mut Context<Self>) {
        if self.locked() || self.runtime.state().get(key) == Some(&value) {
            return;
        }
        if let Err(err) = self.set(key, value, cx) {
            self.report(err, cx);
        }
    }

    fn activate(&mut self, node: &Node, form: Option<&Node>, cx: &mut Context<Self>) {
        if self.locked() || self.composing(cx) {
            return;
        }
        if let Arg::Action(action) = node.arg(1)
            && action.is_submission()
        {
            if let Err(err) = self.submit(node, form, cx) {
                self.report(err, cx);
            }
            return;
        }
        let mut draft = self.runtime.clone();
        let result = draft.activate(node, form).and_then(|effects| {
            // A partially typed number has no JSON numeric value. It must
            // block submission even for an otherwise optional field.
            for effect in &effects {
                if let Effect::ToAssistant { form, .. } = effect {
                    self.check_numbers(form)?;
                }
            }
            let changed = draft.state() != self.runtime.state();
            self.replace(draft, changed, cx)?;
            if let Arg::Action(action) = node.arg(1) {
                let written: HashSet<_> = action.targets().collect();
                self.fields
                    .retain(|_, field| !written.contains(field.binding.as_str()));
                for key in written {
                    self.errors.remove(key);
                    self.timers.remove(key);
                }
            }
            for effect in effects {
                cx.emit(UiEvent::Effect(effect));
            }
            Ok(())
        });
        if let Err(err) = result {
            self.report(err, cx);
        }
    }

    fn link(&mut self, url: &str, cx: &mut Context<Self>) {
        if self.locked() || self.composing(cx) {
            return;
        }
        match crate::runtime::open_url(url) {
            Ok(effect) => cx.emit(UiEvent::Effect(effect)),
            Err(err) => self.report(err, cx),
        }
    }

    fn toggle(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(key) {
            self.expanded.insert(key.to_owned());
        }
        cx.notify();
    }
}

struct Frame<'a, 'b> {
    ui: &'a mut IntelligentUi,
    window: &'a mut Window,
    cx: &'a mut Context<'b, IntelligentUi>,
    p: Palette,
    lang: Language,
    card_background: Option<Hsla>,
    form: Option<Arc<Node>>,
    disabled: bool,
    active_fields: HashSet<String>,
    active_tables: HashSet<String>,
    active_timers: HashSet<String>,
    active_maps: Vec<MapRequest>,
    active_cameras: HashSet<String>,
    active_celebrations: HashSet<String>,
}

fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn row() -> Div {
    div().flex().flex_row().items_center().min_w_0()
}
fn font(size: f32) -> gpui::Rems {
    gpui::rems(size / 16.)
}
fn label(text: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    div()
        .min_w_0()
        .text_size(font(size))
        .line_height(font((size * 1.42).ceil()))
        .text_color(color)
        .child(text.into())
}

fn tabular() -> gpui::FontFeatures {
    static DIGITS: std::sync::LazyLock<gpui::FontFeatures> =
        std::sync::LazyLock::new(|| gpui::FontFeatures(Arc::new(vec![("tnum".into(), 1)])));
    DIGITS.clone()
}

fn badge(text: String, color: Hsla, glyph: &str) -> Div {
    row()
        .gap(px(4.))
        .rounded(px(6.))
        .bg(color.opacity(0.10))
        .px(px(7.))
        .py(px(2.))
        .when(!glyph.is_empty(), |v| v.child(icon(glyph, 13., color)))
        .child(label(text, 12., color).font_weight(FontWeight::MEDIUM))
}

fn choice_mark(p: Palette, checked: bool, multi: bool) -> Div {
    row()
        .size(px(17.))
        .flex_shrink_0()
        .justify_center()
        .rounded(px(if multi { 5. } else { 9. }))
        .border_1()
        .border_color(if checked { p.info } else { p.faint })
        .when(checked, |v| {
            if multi {
                v.bg(p.info).child(icon("check", 13., p.canvas))
            } else {
                v.child(div().rounded_full().size(px(9.)).bg(p.info))
            }
        })
}

const CONTROL_HEIGHT: f32 = 36.;
const CONTROL_RADIUS: f32 = 8.;

fn text_field<T: Styled>(field: T, p: Palette) -> T {
    field
        .min_h(px(CONTROL_HEIGHT))
        .rounded(px(CONTROL_RADIUS))
        .border_color(p.border)
        .bg(p.ink.opacity(0.025))
        .text_color(p.ink)
        .text_size(font(13.))
}

fn active_palette(cx: &App) -> Palette {
    if cx.theme().is_dark() {
        Palette::dark()
    } else {
        Palette::light()
    }
}

fn interactive(button: Stateful<Div>, accent: Hsla) -> Stateful<Div> {
    button
        .tab_index(0)
        .cursor_pointer()
        .hover(|s| s.opacity(0.88))
        .active(|s| s.opacity(0.72))
        .focus_visible(|s| {
            s.shadow(vec![
                gpui::BoxShadow::new(px(0.), px(0.), accent.opacity(0.8)).spread_radius(px(2.)),
            ])
        })
}

impl Render for IntelligentUi {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.pending_assets = false;
        self.query_events(cx);
        self.image_events(cx);
        let p = self.options.palette.unwrap_or_else(|| active_palette(cx));
        let lang = self.options.language;
        let mut body = col()
            .id(("intelligent-ui", cx.entity_id()))
            .tab_group()
            .w_full()
            .gap(px(10.))
            .text_size(font(14.))
            .line_height(font(21.))
            .text_color(p.ink);
        if let Some(status) = self.status(p) {
            body = body.child(status);
        }
        if let Some(err) = &self.error {
            body = body.child(label(err.to_string(), 13., p.danger));
        }
        for (index, (query, status)) in self.document.queries.iter().enumerate() {
            let failed = matches!(status, QueryStatus::Failed(_));
            let status = match status {
                QueryStatus::Pending => lang.pick("Waiting for data", "正在等待数据").to_owned(),
                QueryStatus::Failed(msg) => {
                    format!("{} · {msg}", lang.pick("Query failed", "查询失败"))
                }
                QueryStatus::Ready => continue,
            };
            let mut line = row()
                .gap_2()
                .bg(p.warning.opacity(0.09))
                .p_2()
                .rounded_md()
                .child(label(format!("{} · {status}", query.tool), 13., p.warning).flex_1());
            if failed && !self.locked() {
                let query = query.clone();
                let title = lang.pick("Retry", "重试");
                line = line.child(
                    label(title, 13., p.info)
                        .id(("query-retry", index))
                        .debug_selector(move || format!("query-retry-{index}"))
                        .role(Role::Button)
                        .aria_label(title)
                        .cursor_pointer()
                        .tab_index(0)
                        .on_click(cx.listener(move |ui, _, _, cx| {
                            cx.stop_propagation();
                            if ui.locked() {
                                return;
                            }
                            if let Err(err) = ui.refresh(&query, cx) {
                                ui.report(err, cx);
                            }
                        })),
                );
            }
            body = body.child(line);
        }
        if !self.document.partial && !self.document.warnings.is_empty() {
            body = body.child(label(
                format!(
                    "{} · {}",
                    lang.pick("Invalid arguments", "参数无效"),
                    self.document.warnings.join(", ")
                ),
                13.,
                p.warning,
            ));
        }
        let root = self.document.root.clone();
        let mut frame = Frame {
            card_background: self.host_frame.then_some(p.canvas),
            ui: self,
            window,
            cx,
            p,
            lang,
            form: None,
            disabled: false,
            active_fields: HashSet::new(),
            active_tables: HashSet::new(),
            active_timers: HashSet::new(),
            active_maps: Vec::new(),
            active_cameras: HashSet::new(),
            active_celebrations: HashSet::new(),
        };
        let rendered = frame.node(&root, "root");
        frame
            .ui
            .tables
            .retain(|key, _| frame.active_tables.contains(key));
        frame
            .ui
            .fields
            .retain(|key, _| frame.active_fields.contains(key));
        frame
            .ui
            .timers
            .retain(|key, _| frame.active_timers.contains(key));
        frame
            .ui
            .celebrations
            .retain(|key, _| frame.active_celebrations.contains(key));
        frame
            .ui
            .maps
            .retain(|(req, _)| frame.active_maps.contains(req));
        frame.ui.retain_services();
        frame
            .ui
            .cameras
            .retain(|key, _| frame.active_cameras.contains(key));
        col().w_full().child(host::Surface {
            child: body.flex_shrink_0().child(rendered).into_any_element(),
            owner: cx.weak_entity(),
            previous: self.last_size,
            rem: px(16. * self.options.factor()),
        })
    }
}

impl Frame<'_, '_> {
    fn locked(&self) -> bool {
        self.disabled || self.ui.locked()
    }

    fn clickable(
        &self,
        base: Div,
        key: &str,
        title: &str,
        handler: impl Fn(&mut IntelligentUi, &mut Window, &mut Context<IntelligentUi>) + 'static,
    ) -> Stateful<Div> {
        let button = base
            .debug_selector(|| key.to_owned())
            .id(SharedString::from(key.to_owned()))
            .role(Role::Button)
            .aria_label(title.to_owned());
        if self.locked() {
            return button.opacity(0.6);
        }
        let revision = self.ui.revision();
        interactive(button, self.p.info).on_click(self.cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            if this.locked() || this.revision() != revision {
                return;
            }
            handler(this, window, cx);
        }))
    }

    fn node(&mut self, n: &Node, key: &str) -> AnyElement {
        if let Some(renderer) = &self.ui.renderer
            && let Some(element) = renderer(n, self.window, self.cx)
        {
            return element;
        }
        use C::*;
        match n.kind {
            Disabled => {
                let prev = self.disabled;
                self.disabled |= n.bool(0);
                let children = self.content(n.arg(1), key);
                self.disabled = prev;
                col().gap_2().children(children).into_any_element()
            }
            Col | Row | Card | Box | Grid | Carousel | Form | Popover | Divider | Spacer
            | Flashcard => self.layout(n, key),
            Title | Text | Caption | Label | Badge | Link | List | ListItem | Markdown | Quote
            | Code | Math => self.prose(n, key),
            Button | IconButton | Pressable | Input | TextArea | Select | SegmentedControl
            | Slider | Checkbox | RadioGroup | DatePicker | Timer | Tabs | Switch
            | CheckboxGroup => self.control(n, key),
            Metric | Progress | Timeline | Steps | KeyValue | Callout | Gallery | ImageCompare
            | FileLink => self.details(n, key),
            HtmlView => label(
                self.lang
                    .pick("Unsupported HTML content", "原生视图不支持此内容"),
                12.,
                self.p.muted,
            )
            .into_any_element(),
            Image | SearchImage | Icon | YouTube | Celebration | Map => self.media(n, key),
            Table | Chart => {
                let data = if n.kind == Table {
                    self.table(n, key)
                } else {
                    self.chart(n, key)
                };
                self.field_error(n.binding.as_deref().unwrap_or_default(), data)
            }
            Svg => self.drawing(n, key),
            MapMarker | Circle | Ellipse | Rect | Line | Path | Polyline | Polygon | SvgText
            | G => label(
                format!(
                    "{} · {}",
                    n.kind.name(),
                    self.lang.pick("Missing parent", "缺少父组件")
                ),
                12.,
                self.p.warning,
            )
            .into_any_element(),
        }
    }

    fn content(&mut self, arg: &Arg, key: &str) -> Vec<AnyElement> {
        let mut out = Vec::new();
        match arg {
            Arg::Node(child) => out.push(self.node(child, key)),
            Arg::List(items) => {
                for (i, child) in items.iter().enumerate() {
                    out.extend(self.content(child, &format!("{key}.{i}")));
                }
            }
            Arg::Data(Value::Array(items)) => {
                for item in items {
                    if !item.is_null() {
                        out.push(div().child(display(item)).into_any_element());
                    }
                }
            }
            Arg::Data(value) if !value.is_null() => {
                out.push(div().child(display(value)).into_any_element())
            }
            _ => {}
        }
        out
    }
}
