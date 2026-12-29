mod formula;
use super::*;
use gpui::{
    FontStyle, HighlightStyle, InteractiveText, StrikethroughStyle, StyledText, UnderlineStyle,
};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Default)]
struct Rich {
    text: String,
    runs: Vec<(Range<usize>, HighlightStyle)>,
    links: Vec<(Range<usize>, String)>,
}

impl Rich {
    fn push(&mut self, part: &str, style: HighlightStyle) {
        let start = self.text.len();
        self.text.push_str(part);
        if style != HighlightStyle::default() && self.text.len() > start {
            self.runs.push((start..self.text.len(), style));
        }
    }

    fn element(self, key: &str, cx: &Context<IntelligentUi>) -> AnyElement {
        let styled = StyledText::new(self.text).with_highlights(self.runs);
        if self.links.is_empty() {
            return styled.into_any_element();
        }
        let (ranges, urls): (Vec<_>, Vec<_>) = self.links.into_iter().unzip();
        let weak = cx.weak_entity();
        InteractiveText::new(SharedString::from(key.to_owned()), styled)
            .on_click(ranges, move |index, _, cx| {
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |this, cx| {
                        cx.stop_propagation();
                        this.link(&urls[index], cx);
                    });
                }
            })
            .into_any_element()
    }
}

impl Frame<'_, '_> {
    fn markdown(&mut self, source: &str, key: &str, block: bool) -> AnyElement {
        let p = self.p;
        let opts = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES;
        let mut out = col().gap(px(8.));
        let mut rich = Rich::default();
        let mut style = HighlightStyle::default();
        let mut link = None;
        let mut list = Vec::new();
        let mut heading = None;
        let mut quote = false;
        let mut code = false;
        let mut table = None;
        let mut cells = Vec::new();
        let mut serial = 0;
        for event in Parser::new_ext(source, opts) {
            match event {
                Event::Start(Tag::Strong) => style.font_weight = Some(FontWeight::BOLD),
                Event::End(TagEnd::Strong) => style.font_weight = None,
                Event::Start(Tag::Emphasis) => style.font_style = Some(FontStyle::Italic),
                Event::End(TagEnd::Emphasis) => style.font_style = None,
                Event::Start(Tag::Strikethrough) => {
                    style.strikethrough = Some(StrikethroughStyle {
                        thickness: px(1.),
                        ..Default::default()
                    })
                }
                Event::End(TagEnd::Strikethrough) => style.strikethrough = None,
                Event::Start(Tag::Link { dest_url, .. })
                    if crate::runtime::open_url(&dest_url).is_ok() && !self.ui.document.partial =>
                {
                    link = Some((rich.text.len(), dest_url.into_string()));
                    style.color = Some(p.info);
                    style.underline = Some(UnderlineStyle {
                        thickness: px(1.),
                        ..Default::default()
                    });
                }
                Event::End(TagEnd::Link) => {
                    if let Some((at, url)) = link.take() {
                        rich.links.push((at..rich.text.len(), url));
                    }
                    style.underline = None;
                    style.color = None;
                }
                Event::Text(text) | Event::InlineHtml(text) | Event::Html(text) => {
                    rich.push(&text, style)
                }
                Event::Code(text) => rich.push(
                    &text,
                    HighlightStyle {
                        background_color: Some(p.ink.opacity(0.08)),
                        font_weight: Some(FontWeight::MEDIUM),
                        ..style
                    },
                ),
                Event::HardBreak | Event::SoftBreak => rich.push("\n", style),
                Event::Start(Tag::Heading { level, .. }) => heading = Some(level as u8),
                Event::Start(Tag::BlockQuote(_)) => quote = true,
                Event::End(TagEnd::BlockQuote(_)) => quote = false,
                Event::Start(Tag::CodeBlock(_)) => code = true,
                Event::Start(Tag::List(first)) => list.push(first),
                Event::End(TagEnd::List(_)) => {
                    list.pop();
                }
                Event::Start(Tag::Item) => {
                    let marker = match list.last_mut() {
                        Some(Some(i)) => {
                            let value = format!("{i}. ");
                            *i = i.saturating_add(1);
                            value
                        }
                        _ => "•  ".to_owned(),
                    };
                    rich.push(&marker, style);
                }
                Event::Rule => out = out.child(div().w_full().h(px(1.)).bg(p.border)),
                Event::Start(Tag::Table(_)) => table = Some((vec![], vec![])),
                Event::End(TagEnd::TableCell) => {
                    cells.push(Value::String(std::mem::take(&mut rich).text));
                }
                Event::End(TagEnd::TableHead) => {
                    if let Some((cols, _)) = &mut table {
                        *cols = std::mem::take(&mut cells);
                    }
                }
                Event::End(TagEnd::TableRow) => {
                    if let Some((_, rows)) = &mut table {
                        rows.push(Value::Array(std::mem::take(&mut cells)));
                    }
                }
                Event::End(TagEnd::Table) => {
                    if let Some((cols, rows)) = table.take() {
                        let table = Node {
                            kind: C::Table,
                            args: vec![
                                Arg::Data(Value::Array(cols)),
                                Arg::Data(Value::Array(rows)),
                            ],
                            binding: None,
                        };
                        out = out.child(self.table(&table, &format!("{key}.table{serial}")));
                        serial += 1;
                    }
                }
                Event::End(
                    TagEnd::Paragraph
                    | TagEnd::Heading(_)
                    | TagEnd::Item
                    | TagEnd::CodeBlock
                    | TagEnd::HtmlBlock,
                ) if !rich.text.is_empty() => {
                    let mut paragraph = div().min_w_0();
                    if let Some(level) = heading.take()
                        && block
                    {
                        let size = match level {
                            1 => 23.,
                            2 => 19.,
                            _ => 16.,
                        };
                        paragraph = paragraph
                            .text_size(px(size))
                            .line_height(px(size + 8.))
                            .font_weight(FontWeight::SEMIBOLD);
                    }
                    if quote {
                        paragraph = paragraph
                            .pl_3()
                            .border_l_2()
                            .border_color(p.border)
                            .text_color(p.muted);
                    }
                    if code {
                        paragraph = paragraph
                            .bg(p.surface)
                            .rounded_md()
                            .p_3()
                            .font_family("Consolas")
                            .text_size(px(13.));
                        code = false;
                    }
                    if list.len() > 1 {
                        paragraph = paragraph.pl(px(12. * (list.len() - 1) as f32));
                    }
                    out = out.child(paragraph.child(
                        std::mem::take(&mut rich).element(&format!("{key}.{serial}"), self.cx),
                    ));
                    serial += 1;
                }
                _ => {}
            }
        }
        if !rich.text.is_empty() {
            out = out.child(rich.element(&format!("{key}.{serial}"), self.cx));
        }
        out.into_any_element()
    }

    pub(super) fn prose(&mut self, n: &Node, key: &str) -> AnyElement {
        let p = self.p;
        let text = n.text(0);
        match n.kind {
            C::Title => {
                let size = match n.string(1) {
                    "sm" => 15.,
                    "lg" => 21.,
                    "xl" => 26.,
                    "2xl" => 32.,
                    "3xl" => 40.,
                    _ => 17.,
                };
                label(text, size, p.color(n.string(2)).unwrap_or(p.ink))
                    .font_weight(FontWeight::SEMIBOLD)
                    .into_any_element()
            }
            C::Caption => {
                label(text, 12., p.color(n.string(1)).unwrap_or(p.muted)).into_any_element()
            }
            C::Label => label(text, 13., p.ink)
                .font_weight(FontWeight::MEDIUM)
                .into_any_element(),
            C::Text => {
                let size = match n.string(1) {
                    "xs" => 12.,
                    "sm" => 13.,
                    "lg" => 17.,
                    _ => 14.,
                };
                let color = p.color(n.string(2)).unwrap_or(p.ink);
                let weight = match n.string(3) {
                    "semibold" => FontWeight::SEMIBOLD,
                    "medium" => FontWeight::MEDIUM,
                    _ => FontWeight::NORMAL,
                };
                let mut el = div()
                    .min_w_0()
                    .text_size(px(size))
                    .line_height(px((size * 1.5).ceil()))
                    .text_color(color)
                    .font_weight(weight)
                    .when(n.bool(4), |e| e.italic())
                    .when(n.bool(6), |e| {
                        e.font_features(gpui::FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
                    })
                    .when(n.bool(5), |e| e.line_through());
                if let Some(max) = n.value(7).as_u64() {
                    el = el.line_clamp(max.clamp(1, 100) as usize);
                }
                if matches!(n.arg(0), Arg::List(_) | Arg::Data(Value::Array(_))) {
                    el = el
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_wrap()
                        .gap(px(3.))
                        .children(self.content(n.arg(0), key));
                } else if text.contains(['*', '[', '\x60', '~']) {
                    el = el.child(self.markdown(&text, key, false));
                } else {
                    el = el.child(text);
                }
                el.into_any_element()
            }
            C::Badge => {
                let color = p.color(n.string(1)).unwrap_or(p.muted);
                let mut pill = row()
                    .gap(px(4.))
                    .rounded_full()
                    .bg(color.opacity(0.11))
                    .px(px(9.))
                    .py(px(3.));
                if !n.string(2).is_empty() {
                    pill = pill.child(icon(n.string(2), 13., color));
                }
                row()
                    .child(pill.child(label(text, 12., color).font_weight(FontWeight::MEDIUM)))
                    .into_any_element()
            }
            C::Link => {
                let url = n.text(1);
                if crate::runtime::open_url(&url).is_err() {
                    return label(text, 14., p.muted).into_any_element();
                }
                self.clickable(
                    label(text.clone(), 14., p.info).underline(),
                    key,
                    &text,
                    move |this, _, cx| this.link(&url, cx),
                )
                .role(Role::Link)
                .into_any_element()
            }
            C::Quote => col()
                .gap_1()
                .pl(px(14.))
                .border_l_2()
                .border_color(p.faint)
                .child(label(text, 15., p.ink).italic())
                .when(!n.string(1).is_empty(), |el| {
                    el.child(label(n.text(1), 12., p.muted))
                })
                .into_any_element(),
            C::Markdown => self.markdown(&text, key, true),
            C::Code => {
                let node = n.clone();
                let title = self.lang.pick("Copy", "复制");
                let copy = self.clickable(
                    row()
                        .gap_1()
                        .p_1()
                        .rounded_md()
                        .child(icon("copy", 14., p.muted))
                        .child(label(title, 12., p.muted)),
                    &format!("{key}.copy"),
                    title,
                    move |this, _, cx| this.activate(&node, None, cx),
                );
                col()
                    .gap_2()
                    .bg(p.surface)
                    .rounded(px(12.))
                    .p(px(13.))
                    .child(
                        row()
                            .justify_between()
                            .child(label(n.text(1), 12., p.muted))
                            .child(copy),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("{key}.scroll")))
                            .overflow_x_scroll()
                            .w_full()
                            .child(
                                label(text, 13., p.ink)
                                    .font_family("Consolas")
                                    .whitespace_nowrap(),
                            ),
                    )
                    .into_any_element()
            }
            C::Math => self.formula(text, n.bool(1), key),
            C::ListItem => self.list_item(n, key),
            C::List => {
                let items = match n.arg(0) {
                    Arg::List(items) => items.clone(),
                    Arg::Data(Value::Array(items)) => {
                        items.iter().cloned().map(Arg::Data).collect()
                    }
                    _ => vec![],
                };
                let mut list = col();
                for (i, item) in items.iter().enumerate() {
                    let marker = item
                        .node()
                        .map(|node| node.text(2))
                        .filter(|v| !v.is_empty())
                        .unwrap_or_else(|| match n.string(1) {
                            "none" => String::new(),
                            "number" => format!("{}.", i + 1),
                            _ => "•".into(),
                        });
                    let mut line = row().gap(px(10.)).items_stretch();
                    if !marker.is_empty() {
                        let mut side = col()
                            .items_center()
                            .min_w(px(14.))
                            .child(label(marker, 13., p.muted).font_weight(FontWeight::MEDIUM));
                        if n.bool(2) && i + 1 < items.len() {
                            side = side.child(div().w(px(1.)).flex_1().my_1().bg(p.border));
                        }
                        line = line.child(side);
                    }
                    line = line.child(
                        col()
                            .flex_1()
                            .pb(px(if n.bool(2) { 18. } else { 7. }))
                            .children(self.content(item, &format!("{key}.{i}"))),
                    );
                    list = list.child(line);
                }
                list.into_any_element()
            }
            _ => unreachable!(),
        }
    }

    fn list_item(&mut self, n: &Node, key: &str) -> AnyElement {
        let mut item = col()
            .gap(px(4.))
            .child(label(n.text(0), 14., self.p.ink).font_weight(FontWeight::MEDIUM));
        if !n.string(1).is_empty() {
            item = item.child(label(n.text(1), 13., self.p.muted));
        }
        item.children(self.content(n.arg(3), key))
            .into_any_element()
    }
}
