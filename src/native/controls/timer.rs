use super::*;
use std::time::Duration;

pub(in crate::native) struct Countdown {
    preset: u64,
    current: u64,
    task: Option<gpui::Task<()>>,
}

impl IntelligentUi {
    pub(in crate::native) fn pause_timers(&mut self) {
        for timer in self.timers.values_mut() {
            timer.task = None;
        }
    }
    fn toggle_countdown(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(timer) = self.timers.get_mut(key) else {
            return;
        };
        if timer.task.take().is_some() || timer.current == 0 {
            cx.notify();
            return;
        }
        let initial = timer.current;
        let executor = cx.background_executor().clone();
        let start = executor.now();
        let key = key.to_owned();
        timer.task = Some(cx.spawn(async move |weak, cx| {
            loop {
                executor.timer(Duration::from_secs(1)).await;
                let left = initial.saturating_sub(executor.now().duration_since(start).as_secs());
                let keep = weak.update(cx, |this, cx| {
                    if this.locked() {
                        return false;
                    }
                    let Some(timer) = this.timers.get_mut(&key) else {
                        return false;
                    };
                    timer.current = left;
                    if left == 0 {
                        timer.task = None;
                    }
                    this.change(&key, Value::from(left), cx);
                    left > 0
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        }));
        cx.notify();
    }
}

impl Frame<'_, '_> {
    pub(super) fn timer(&mut self, n: &Node, key: &str, binding: &str) -> AnyElement {
        self.active_timers.insert(binding.to_owned());
        let p = self.p;
        let seconds = n.number(0, 0.).max(0.).round() as u64;
        let disabled = self.locked();
        let timer = self
            .ui
            .timers
            .entry(binding.to_owned())
            .or_insert_with(|| Countdown {
                preset: seconds,
                current: seconds,
                task: None,
            });
        if disabled {
            timer.task = None;
        }
        if timer.current != seconds {
            timer.task = None;
            timer.current = seconds;
            timer.preset = seconds;
        }
        let running = timer.task.is_some();
        let time = if seconds >= 3600 {
            format!(
                "{}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            )
        } else {
            format!("{:02}:{:02}", seconds / 60, seconds % 60)
        };
        let (title, image) = if running {
            (self.lang.pick("Pause", "暂停"), "pause")
        } else {
            (self.lang.pick("Start", "开始"), "play")
        };
        let base = row()
            .gap_2()
            .rounded(px(CONTROL_RADIUS))
            .min_h(px(CONTROL_HEIGHT))
            .bg(p.ink)
            .px_3()
            .py_2()
            .child(icon(image, 14., p.canvas))
            .child(label(title, 13., p.canvas));
        let id = binding.to_owned();
        let start = if seconds > 0 {
            self.clickable(base, key, title, move |this, _, cx| {
                this.toggle_countdown(&id, cx)
            })
            .into_any_element()
        } else {
            base.opacity(0.45).into_any_element()
        };
        let id = binding.to_owned();
        let reset = self.clickable(
            row()
                .size(px(CONTROL_HEIGHT))
                .justify_center()
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(p.border)
                .child(icon("rotate-ccw", 17., p.ink)),
            &format!("{key}.reset"),
            self.lang.pick("Reset", "重置"),
            move |this, _, cx| {
                if let Some(timer) = this.timers.get_mut(&id) {
                    timer.task = None;
                    let preset = timer.preset;
                    this.change(&id, Value::from(preset), cx);
                }
            },
        );
        row()
            .gap_2()
            .flex_wrap()
            .child(
                col()
                    .gap_1()
                    .flex_1()
                    .child(label(n.text(1), 13., p.muted))
                    .child(
                        label(time, 28., p.ink)
                            .font_weight(FontWeight::SEMIBOLD)
                            .font_features(tabular()),
                    ),
            )
            .child(start)
            .child(reset)
            .into_any_element()
    }
}
