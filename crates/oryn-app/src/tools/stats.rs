use std::time::Duration;

use oryn_core::format::fmt_size;
use oryn_core::stats::{Sampler, Snapshot, Volume, percent, uptime_text};

use super::*;
use crate::theme::palette;

const TICK: Duration = Duration::from_secs(1);
const WARN: u32 = 0xff9f0a;

pub struct StatsTool {
    sampler: Option<Sampler>,
    snapshot: Option<Snapshot>,
    busy: bool,
    error: Option<String>,
    task: Option<Task<()>>,
    ticker: Option<Task<()>>,
    pub focus: FocusHandle,
}

impl EventEmitter<ToolEvent> for StatsTool {}

impl StatsTool {
    pub fn new(_: &ToolContext, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut tool = Self {
            sampler: None,
            snapshot: None,
            busy: false,
            error: None,
            task: None,
            ticker: None,
            focus: cx.focus_handle(),
        };
        match Sampler::new() {
            Ok(sampler) => tool.sampler = Some(sampler),
            Err(e) => tool.error = Some(e.to_string()),
        }
        tool.tick(cx);
        tool.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                match this.update(cx, |tool, cx| tool.tick(cx)) {
                    Ok(true) => continue,
                    _ => break,
                }
            }
        }));
        tool
    }

    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        if self.busy {
            return true;
        }
        let Some(mut sampler) = self.sampler.take() else {
            return false;
        };
        self.busy = true;
        self.task = Some(run_bg(
            cx,
            move || {
                let snapshot = sampler.sample();
                (sampler, snapshot)
            },
            |t, (sampler, snapshot), _| {
                t.sampler = Some(sampler);
                t.snapshot = Some(snapshot);
                t.busy = false;
            },
        ));
        true
    }

    #[cfg(test)]
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }

    #[cfg(test)]
    pub fn set_snapshot(&mut self, snapshot: Snapshot) {
        self.snapshot = Some(snapshot);
    }

    #[cfg(test)]
    pub fn lose_sampler(&mut self, reason: &str) {
        self.sampler = None;
        self.error = Some(reason.to_string());
    }

    #[cfg(test)]
    pub fn tick_for_test(&mut self, cx: &mut Context<Self>) -> bool {
        self.tick(cx)
    }
}

impl Focusable for StatsTool {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn bar(pct: f32, p: &Palette) -> Div {
    let fill = if pct > 90.0 { hex(WARN) } else { p.accent };
    div()
        .h(px(8.0))
        .w_full()
        .rounded_full()
        .bg(white_alpha(0.06))
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(fill)
                .w(relative((pct / 100.0).clamp(0.0, 1.0))),
        )
}

fn readout(label: impl Into<SharedString>, value: String, p: &Palette) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .text_size(px(12.0))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(p.text_strong)
                .child(label.into()),
        )
        .child(div().flex_none().text_color(p.text_muted).child(value))
}

fn meter(label: impl Into<SharedString>, value: String, pct: f32, p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(readout(label, value, p))
        .child(bar(pct, p))
}

fn section(id: &'static str, title: &'static str, p: &Palette, body: Vec<Div>) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_muted)
                .child(title.to_uppercase()),
        )
        .children(body)
}

pub fn volume_label(v: &Volume) -> String {
    if v.removable {
        format!("{} (removable)", v.name)
    } else {
        v.name.clone()
    }
}

fn volume_meter(v: &Volume, p: &Palette) -> Div {
    let used = v.total.saturating_sub(v.free);
    let label = volume_label(v);
    let value = format!(
        "{} / {}  ({:.0}%)",
        fmt_size(Some(used)),
        fmt_size(Some(v.total)),
        percent(used, v.total)
    );
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .truncate()
                .text_size(px(10.5))
                .text_color(p.text_muted)
                .child(v.mount.display().to_string()),
        )
        .child(meter(label, value, percent(used, v.total), p))
}

impl Render for StatsTool {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let subtitle = match &self.snapshot {
            Some(s) => format!("Up {}", uptime_text(s.uptime_secs)),
            None => String::new(),
        };
        let body: AnyElement = match &self.snapshot {
            None => empty(
                "activity",
                self.error
                    .clone()
                    .unwrap_or_else(|| "Reading the system\u{2026}".into()),
                &p,
            )
            .into_any_element(),
            Some(s) => {
                let cores: Vec<Div> = s
                    .cores
                    .iter()
                    .enumerate()
                    .map(|(ix, c)| {
                        div().w(px(160.0)).child(meter(
                            format!("Core {}", ix + 1),
                            format!("{c:.0}%"),
                            *c,
                            &p,
                        ))
                    })
                    .collect();
                let cpu = section(
                    "stats-cpu",
                    "CPU",
                    &p,
                    vec![
                        meter("Total", format!("{:.0}%", s.cpu), s.cpu, &p),
                        div().flex().flex_wrap().gap(px(12.0)).children(cores),
                    ],
                );
                let mut memory = vec![meter(
                    "Memory",
                    format!(
                        "{} / {}  ({:.0}%)",
                        fmt_size(Some(s.mem_used)),
                        fmt_size(Some(s.mem_total)),
                        percent(s.mem_used, s.mem_total)
                    ),
                    percent(s.mem_used, s.mem_total),
                    &p,
                )];
                if s.swap_total > 0 {
                    memory.push(meter(
                        "Swap",
                        format!(
                            "{} / {}  ({:.0}%)",
                            fmt_size(Some(s.swap_used)),
                            fmt_size(Some(s.swap_total)),
                            percent(s.swap_used, s.swap_total)
                        ),
                        percent(s.swap_used, s.swap_total),
                        &p,
                    ));
                }
                let memory = section("stats-memory", "Memory", &p, memory);
                let disks = section(
                    "stats-disks",
                    "Volumes",
                    &p,
                    s.disks.iter().map(|v| volume_meter(v, &p)).collect(),
                );
                div()
                    .id("stats-body")
                    .flex_1()
                    .overflow_y_scroll()
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(18.0))
                    .child(cpu)
                    .child(memory)
                    .child(disks)
                    .into_any_element()
            }
        };
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(header("System Stats", subtitle, &p))
            .child(list_box(&p).child(body))
    }
}
