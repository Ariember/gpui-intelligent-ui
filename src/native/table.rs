//! Table state is local to one mounted view. Operations project source indices;
//! row bindings and embedded component keys always use the original identity.
use super::*;
use crate::functions::{formatted, numeric};
use gpui::{Entity, Subscription};
use gpui_component::input::{Input, InputEvent, InputState};
use std::cmp::Ordering;

#[derive(Default)]
pub(super) struct TableState {
    sort: Option<(usize, bool)>,
    page: usize,
    filter: Option<usize>,
    search: Option<Search>,
}

struct Search {
    state: Entity<InputState>,
    placeholder: String,
    _changes: Subscription,
}

struct Column<'a> {
    key: &'a str,
    title: &'a str,
    spec: &'a Value,
    numeric: bool,
}

impl Column<'_> {
    fn text(&self, value: &Value) -> String {
        if value.is_null() {
            return "—".into();
        }
        let mut text = if let Some(number) = numeric(value)
            && let Some(kind) = self.spec["format"].as_str()
            && let Some(text) = formatted(
                number,
                kind,
                self.spec["decimals"].as_f64(),
                self.spec["currency"].as_str(),
            ) {
            text
        } else {
            display(value)
        };
        if let Some(unit) = self.spec["unit"].as_str() {
            text.push_str(unit);
        }
        text
    }
}

struct Data<'a> {
    node: &'a Node,
    columns: Vec<Column<'a>>,
    len: usize,
}

impl<'a> Data<'a> {
    fn new(node: &'a Node, specs: &'a [Value]) -> Self {
        let len = node
            .value(1)
            .as_array()
            .map_or_else(|| node.arg(1).list().len(), Vec::len);
        let columns = specs
            .iter()
            .map(|spec| {
                let key = spec
                    .as_str()
                    .or_else(|| spec["key"].as_str())
                    .unwrap_or_default();
                let title = spec["label"].as_str().unwrap_or(key);
                Column {
                    key,
                    title,
                    spec,
                    numeric: false,
                }
            })
            .collect();
        let mut data = Self { node, columns, len };
        for (j, spec) in specs.iter().enumerate() {
            data.columns[j].numeric = spec["numeric"].as_bool().unwrap_or_else(|| {
                matches!(
                    spec["format"].as_str(),
                    Some("currency" | "number" | "percent" | "compact")
                ) || (0..len.min(32)).any(|i| data.value(i, j).is_number())
            });
        }
        data
    }

    fn mixed(&self, i: usize, j: usize) -> Option<&Arg> {
        self.node.arg(1).list().get(i)?.list().get(j)
    }

    fn value(&self, i: usize, j: usize) -> &Value {
        let row = if let Some(rows) = self.node.value(1).as_array() {
            &rows[i]
        } else if let Some(arg) = self.mixed(i, j) {
            return arg.data();
        } else {
            self.node.arg(1).list()[i].data()
        };
        if row.is_object() {
            &row[self.columns[j].key]
        } else {
            &row[j]
        }
    }

    fn index(&self, key: &Value) -> Option<usize> {
        self.columns.iter().position(|c| key == c.key)
    }

    fn projected(&self, state: &TableState, query: &str) -> Vec<usize> {
        let opts = self.node.value(2);
        let filter = state
            .filter
            .and_then(|idx| opts["filters"].get(idx))
            .and_then(|v| Some((self.index(&v["key"])?, &v["value"])));
        let needle = query.trim().to_lowercase();
        let mut rows = (0..self.len)
            .filter(|&i| {
                filter.is_none_or(|(j, expected)| self.value(i, j) == expected)
                    && (needle.is_empty()
                        || self.columns.iter().enumerate().any(|(j, c)| {
                            display(self.value(i, j)).to_lowercase().contains(&needle)
                                || c.text(self.value(i, j)).to_lowercase().contains(&needle)
                        }))
            })
            .collect::<Vec<_>>();
        let default = &opts["defaultSort"];
        let sort = state
            .sort
            .or_else(|| Some((self.index(&default["key"])?, default["desc"] == true)));
        if let Some((j, desc)) = sort
            && let Some(col) = self.columns.get(j)
        {
            if col.numeric {
                let values = (0..self.len)
                    .map(|i| numeric(self.value(i, j)))
                    .collect::<Vec<_>>();
                rows.sort_by(|&a, &b| match (values[a], values[b]) {
                    (Some(a), Some(b)) if desc => b.total_cmp(&a),
                    (Some(a), Some(b)) => a.total_cmp(&b),
                    (None, Some(_)) => Ordering::Greater,
                    (Some(_), None) => Ordering::Less,
                    _ => Ordering::Equal,
                });
            } else {
                let text = (0..self.len)
                    .map(|i| display(self.value(i, j)).to_lowercase())
                    .collect::<Vec<_>>();
                rows.sort_by(|&a, &b| {
                    if desc {
                        text[b].cmp(&text[a])
                    } else {
                        text[a].cmp(&text[b])
                    }
                });
            }
        }
        rows
    }
}

impl Frame<'_, '_> {
    fn table_search(&mut self, key: &str, placeholder: &str) -> (AnyElement, String) {
        let disabled = self.locked();
        let table = self.ui.tables.get_mut(key).unwrap();
        let search = table.search.get_or_insert_with(|| {
            let state = self
                .cx
                .new(|cx| InputState::new(self.window, cx).placeholder(placeholder.to_owned()));
            let id = key.to_owned();
            let changes = self
                .cx
                .subscribe(&state, move |ui, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Some(table) = ui.tables.get_mut(&id)
                    {
                        table.page = 0;
                        cx.notify();
                    }
                });
            Search {
                state,
                placeholder: placeholder.to_owned(),
                _changes: changes,
            }
        });
        if search.placeholder != placeholder {
            search.placeholder = placeholder.to_owned();
            search.state.update(self.cx, |input, cx| {
                input.set_placeholder(placeholder.to_owned(), self.window, cx)
            });
        }
        let query = search.state.read(self.cx).value().to_string();
        let element = div()
            .w_full()
            .debug_selector(|| format!("{key}.search"))
            .child(
                Input::new(&search.state)
                    .aria_label(placeholder.to_owned())
                    .disabled(disabled),
            );
        (element.into_any_element(), query)
    }

    pub(super) fn table(&mut self, n: &Node, key: &str) -> AnyElement {
        let p = self.p;
        let specs = n.value(0).as_array().map(Vec::as_slice).unwrap_or_default();
        if specs.is_empty() {
            return label(self.lang.pick("No columns", "暂无列"), 13., p.muted).into_any_element();
        }
        if specs.len() > 64 {
            return label(
                self.lang.pick("Too many columns", "列数过多"),
                13.,
                p.danger,
            )
            .into_any_element();
        }
        let data = Data::new(n, specs);
        let opts = n.value(2);
        self.active_tables.insert(key.to_owned());
        self.ui.tables.entry(key.to_owned()).or_default();
        let (width, probe) = self.measured(key);
        let min_width = data.columns.len() as f32 * 112. * self.ui.options.factor();
        let mut out = col().relative().w_full().gap(px(10.)).child(probe);
        let mut query = String::new();
        if opts["searchable"] == true {
            let placeholder = opts["searchPlaceholder"]
                .as_str()
                .unwrap_or(self.lang.pick("Search rows…", "搜索表格…"));
            let (input, text) = self.table_search(key, placeholder);
            query = text;
            out = out.child(input);
        }
        let state = &self.ui.tables[key];
        if let Some(filters) = opts["filters"].as_array().filter(|v| !v.is_empty()) {
            let mut chips = row().gap_2().flex_wrap();
            let all = self.lang.pick("All", "全部");
            for (i, title) in std::iter::once(all)
                .chain(
                    filters
                        .iter()
                        .map(|v| v["label"].as_str().unwrap_or_default()),
                )
                .enumerate()
            {
                let target = i.checked_sub(1);
                let selected = state.filter == target;
                let id = key.to_owned();
                let chip = label(
                    title.to_owned(),
                    12.,
                    if selected { p.info } else { p.muted },
                )
                .bg(if selected {
                    p.info.opacity(0.1)
                } else {
                    p.surface
                })
                .rounded_full()
                .px(px(11.))
                .py(px(5.));
                chips = chips.child(
                    self.clickable(
                        chip,
                        &format!("{key}.filter.{i}"),
                        title,
                        move |ui, _, cx| {
                            if let Some(s) = ui.tables.get_mut(&id) {
                                s.filter = target;
                                s.page = 0;
                                cx.notify();
                            }
                        },
                    )
                    .aria_selected(selected),
                );
            }
            out = out.child(chips);
        }
        let order = data.projected(state, &query);
        let len = order.len();
        let page_size = opts["pageSize"].as_u64().unwrap_or(20).clamp(1, 100) as usize;
        let page = state.page.min(len.saturating_sub(1) / page_size);
        let range = page * page_size..len.min((page + 1) * page_size);
        let default = &opts["defaultSort"];
        let sort = state
            .sort
            .or_else(|| Some((data.index(&default["key"])?, default["desc"] == true)));
        let grid = || {
            div()
                .grid()
                .grid_cols(specs.len() as u16)
                .gap(px(12.))
                .px(px(13.))
                .py(px(10.))
        };
        let mut header = grid().bg(p.surface);
        for (j, col) in data.columns.iter().enumerate() {
            let mut heading = row()
                .gap_1()
                .when(col.numeric, |el| el.justify_end())
                .child(label(col.title.to_owned(), 12., p.muted).font_weight(FontWeight::SEMIBOLD));
            if col.spec["sortable"] == false || opts["sortable"] == false {
                header = header.child(heading);
                continue;
            }
            let sorted = sort.filter(|(idx, _)| *idx == j);
            let glyph = match sorted {
                Some((_, true)) => "arrow-down",
                Some(_) => "arrow-up",
                _ => "chevrons-up-down",
            };
            heading = heading.child(icon(
                glyph,
                13.,
                if sorted.is_some() { p.info } else { p.faint },
            ));
            let id = key.to_owned();
            header = header.child(self.clickable(
                heading,
                &format!("{key}.sort.{j}"),
                col.title,
                move |ui, _, cx| {
                    if let Some(state) = ui.tables.get_mut(&id) {
                        state.sort = Some((j, sorted.is_some_and(|(_, desc)| !desc)));
                        state.page = 0;
                        cx.notify();
                    }
                },
            ));
        }
        if width < min_width {
            out = out.child(label(
                self.lang.pick(
                    "Scroll horizontally for more columns →",
                    "左右滚动查看更多列 →",
                ),
                12.,
                p.muted,
            ));
        }
        let mut table = col().w_full().min_w(px(min_width)).child(header);
        let multi = opts["selectable"] == "multi";
        let ids = if n.binding.is_some() || opts["idKey"].is_string() || opts["rowIds"].is_array() {
            crate::host::selection_ids(n).ok()
        } else {
            None
        };
        let selected = |id: &str| {
            if multi {
                n.value(3)
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item == id))
            } else {
                n.string(3) == id
            }
        };
        for &i in &order[range.clone()] {
            let id = ids.as_ref().and_then(|ids| ids.get(i));
            let checked = id.is_some_and(|id| selected(id));
            let row_key = id.map_or_else(|| format!("{key}.r{i}"), |id| format!("{key}.row.{id}"));
            let mut line = grid()
                .items_center()
                .border_t_1()
                .border_color(p.border)
                .when(checked, |v| v.bg(p.info.opacity(0.08)))
                .when(n.binding.is_none(), |el| {
                    el.hover(|v| v.bg(p.info.opacity(0.055)))
                });
            for (j, col) in data.columns.iter().enumerate() {
                let mut cell = row()
                    .gap_2()
                    .when(col.numeric, |el| el.justify_end().text_right());
                if j == 0 && n.binding.is_some() {
                    cell = cell.child(
                        row()
                            .size(px(16.))
                            .flex_shrink_0()
                            .justify_center()
                            .rounded(px(if multi { 4. } else { 8. }))
                            .border_1()
                            .border_color(if checked { p.info } else { p.faint })
                            .when(checked, |v| {
                                v.bg(p.info).child(icon("check", 13., p.canvas))
                            }),
                    );
                }
                if let Some(arg) = data.mixed(i, j).filter(|arg| !matches!(arg, Arg::Data(_))) {
                    cell = cell.children(self.content(arg, &format!("{row_key}.c{j}")));
                } else {
                    let value = data.value(i, j);
                    let text = col.text(value);
                    let badge = &col.spec["badges"][display(value)];
                    if col.spec["format"] == "status" || !badge.is_null() {
                        let color = badge.as_str().and_then(|s| p.color(s)).unwrap_or(p.muted);
                        cell = cell.child(
                            label(text, 12., color)
                                .font_weight(FontWeight::MEDIUM)
                                .rounded_full()
                                .px(px(8.))
                                .py(px(2.))
                                .bg(color.opacity(0.1)),
                        );
                    } else {
                        cell = cell.child(
                            label(text, 13., p.ink)
                                .when(col.spec["mono"] == true, |v| v.font_family("Consolas")),
                        );
                    }
                }
                line = line.child(cell);
            }
            if let (Some(binding), Some(id)) = (&n.binding, id) {
                let binding = binding.clone();
                let id = id.clone();
                let title = format!("{} {id}", self.lang.pick("Select", "选择"));
                table = table.child(
                    self.clickable(line, &row_key, &title, move |ui, _, cx| {
                        ui.select_value(&binding, &id, multi, cx);
                    })
                    .aria_selected(checked),
                );
            } else {
                table = table.child(line);
            }
        }
        let mut surface = col()
            .w_full()
            .border_1()
            .border_color(p.border)
            .rounded(px(11.))
            .overflow_hidden()
            .child(
                div()
                    .id(SharedString::from(format!("{key}.scroll")))
                    .w_full()
                    .overflow_x_scroll()
                    .child(table),
            );
        if len == 0 {
            let title = if data.len == 0 {
                self.lang.pick("No rows", "暂无数据")
            } else {
                self.lang.pick("No matching rows", "没有匹配的行")
            };
            surface = surface.child(label(title, 13., p.muted).text_center().p_3());
        }
        if len > page_size || n.binding.is_some() {
            let mut nav = row()
                .border_t_1()
                .border_color(p.border)
                .p_2()
                .gap_2()
                .flex_wrap();
            if n.binding.is_some() {
                let count = ids.iter().flatten().filter(|id| selected(id)).count();
                nav = nav.child(label(
                    format!("{} {count}", self.lang.pick("Selected", "已选")),
                    12.,
                    p.info,
                ));
            }
            nav = nav.child(div().flex_1()).child(label(
                format!("{}–{} / {len}", (range.start + 1).min(len), range.end),
                12.,
                p.muted,
            ));
            if len > page_size {
                for (back, idx) in [(true, page.saturating_sub(1)), (false, page + 1)] {
                    let (name, title) = if back {
                        ("chevron-left", self.lang.pick("Previous page", "上一页"))
                    } else {
                        ("chevron-right", self.lang.pick("Next page", "下一页"))
                    };
                    let button = div()
                        .p_1()
                        .rounded_md()
                        .bg(p.surface)
                        .child(icon(name, 16., p.ink));
                    if idx != page && idx * page_size < len {
                        let id = key.to_owned();
                        nav = nav.child(self.clickable(
                            button,
                            &format!("{key}.{name}"),
                            title,
                            move |ui, _, cx| {
                                if let Some(state) = ui.tables.get_mut(&id) {
                                    state.page = idx;
                                    cx.notify();
                                }
                            },
                        ));
                    } else {
                        nav = nav.child(button.opacity(0.35));
                    }
                }
            }
            surface = surface.child(nav);
        }
        out.child(surface).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projections_keep_source_indices_and_equal_key_order() {
        let doc=Runtime::parse(r#"root=Table(["name",{key:"cost",numeric:true}],[["Z",2],["a",10],["A",2],["C",null]],{filters:[{key:"cost",value:2}]})"#).unwrap().render().unwrap();
        let data = Data::new(&doc.root, doc.root.value(0).as_array().unwrap());
        let mut state = TableState {
            sort: Some((1, true)),
            ..Default::default()
        };
        assert_eq!(data.projected(&state, ""), vec![1, 0, 2, 3]);
        state.sort = Some((0, false));
        assert_eq!(data.projected(&state, ""), vec![1, 2, 3, 0]);
        state.filter = Some(0);
        assert_eq!(data.projected(&state, "a"), vec![2]);
    }
}
