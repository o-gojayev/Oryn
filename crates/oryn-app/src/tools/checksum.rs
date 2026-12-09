use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use gpui_kit::component::input::InputState;
use oryn_core::format::{fmt_size, plural};
use oryn_core::tools::checksum::{
    Algo, Status, Sums, check, create_list, hash_file, is_list, list_path, matches, read_list,
};
use parking_lot::Mutex;

use super::*;
use crate::icons::file_icon;
use crate::theme::{mono_font, palette};

type Snapshot = (PathBuf, u64, Option<Result<Sums, String>>);
type Listing = Option<Result<(Algo, Vec<String>), String>>;

struct Item {
    path: PathBuf,
    size: u64,
    sums: Option<Result<Sums, String>>,
}

pub struct ChecksumTool {
    items: Arc<Mutex<Vec<Item>>>,
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    expected: Entity<InputState>,
    busy: bool,
    task: Option<Task<()>>,
    copied: Option<String>,
    dir: PathBuf,
    targets: Vec<PathBuf>,
    algo: Algo,
    made: Option<Result<String, String>>,
    list: Option<PathBuf>,
    listing: Arc<Mutex<Listing>>,
    checked: Arc<Mutex<Vec<Status>>>,
    pub focus: FocusHandle,
}

fn not_downloaded(path: &std::path::Path) -> bool {
    oryn_core::cloud::listing_state(path) == oryn_core::cloud::CloudState::Placeholder
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl EventEmitter<ToolEvent> for ChecksumTool {}

impl ChecksumTool {
    pub fn new(ctx: &ToolContext, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let expected = input("Paste a checksum to verify", window, cx, |_, _, cx| {
            cx.notify()
        });
        cx.observe(&expected, |_, _, cx| cx.notify()).detach();
        let items: Vec<Item> = ctx
            .targets
            .iter()
            .filter(|p| p.is_file())
            .map(|p| Item {
                path: p.clone(),
                size: p.metadata().map(|m| m.len()).unwrap_or(0),
                sums: None,
            })
            .collect();
        let total = items
            .iter()
            .filter(|i| !not_downloaded(&i.path))
            .map(|i| i.size)
            .sum();
        let list = match ctx.targets.as_slice() {
            [one] if one.is_file() && is_list(&name_of(one)) => Some(one.clone()),
            _ => None,
        };
        let mut tool = Self {
            items: Arc::new(Mutex::new(items)),
            done: Arc::default(),
            total: Arc::new(AtomicU64::new(total)),
            cancel: Arc::default(),
            expected,
            busy: false,
            task: None,
            copied: None,
            dir: ctx.dir.clone(),
            targets: ctx.targets.clone(),
            algo: Algo::Sha256,
            made: None,
            list,
            listing: Arc::default(),
            checked: Arc::default(),
            focus: cx.focus_handle(),
        };
        match tool.list.clone() {
            Some(list) => tool.verify(list, cx),
            None => tool.start(cx),
        }
        tool
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.items.lock().is_empty() {
            return;
        }
        let items = self.items.clone();
        let done = self.done.clone();
        let cancel = self.cancel.clone();
        self.busy = true;
        self.task = Some(run_bg(
            cx,
            move || {
                let n = items.lock().len();
                for i in 0..n {
                    let path = items.lock()[i].path.clone();
                    if not_downloaded(&path) {
                        items.lock()[i].sums = Some(Err("Not downloaded".to_string()));
                        continue;
                    }
                    let res = match hash_file(&path, &Algo::ALL, &done, &cancel) {
                        Ok(Some(s)) => Ok(s),
                        Ok(None) => return,
                        Err(e) => Err(e.to_string()),
                    };
                    items.lock()[i].sums = Some(res);
                }
            },
            |t, _, _| t.busy = false,
        ));
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let out = list_path(&self.dir, &self.targets, self.algo);
        let targets = self.targets.clone();
        let algo = self.algo;
        let (done, total, cancel) = (self.done.clone(), self.total.clone(), self.cancel.clone());
        done.store(0, Ordering::Relaxed);
        total.store(0, Ordering::Relaxed);
        self.busy = true;
        self.made = None;
        self.task = Some(run_bg(
            cx,
            move || {
                create_list(&out, &targets, algo, &done, &total, &cancel)
                    .map(|n| format!("Saved {} with {}.", name_of(&out), plural(n, "file")))
                    .map_err(|e| e.to_string())
            },
            |t, made, cx| {
                t.busy = false;
                if made.is_ok() {
                    cx.emit(ToolEvent::Changed);
                }
                t.made = Some(made);
            },
        ));
    }

    fn verify(&mut self, list: PathBuf, cx: &mut Context<Self>) {
        let listing = self.listing.clone();
        let checked = self.checked.clone();
        let done = self.done.clone();
        let cancel = self.cancel.clone();
        self.busy = true;
        self.task = Some(run_bg(
            cx,
            move || {
                let base = list.parent().unwrap_or(Path::new(""));
                let (algo, lines) = match read_list(&list) {
                    Ok(read) => read,
                    Err(e) => {
                        *listing.lock() = Some(Err(e.to_string()));
                        return;
                    }
                };
                let names = lines.iter().map(|l| l.name.clone()).collect();
                *listing.lock() = Some(Ok((algo, names)));
                for line in &lines {
                    let status = check(base, line, algo, &done, &cancel);
                    checked.lock().extend(status);
                }
            },
            |t, _, _| t.busy = false,
        ));
    }

    fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.copied = Some(text);
        cx.notify();
    }

    fn hash_row(
        &self,
        ix: usize,
        algo: Algo,
        sum: &str,
        hit: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let text = sum.to_string();
        let copied = self.copied.as_deref() == Some(sum);
        let label = if algo.not_secure() {
            format!(
                "Copy {}, for matching old checksums only, not secure",
                algo.label()
            )
        } else {
            format!("Copy {}", algo.label())
        };
        div()
            .id((algo.ext(), ix))
            .role(Role::Button)
            .aria_label(label)
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(5.0))
            .cursor_pointer()
            .when(hit, |d| d.bg(with_alpha(p.tone(0x34c759), 0.16)))
            .hover(|s| s.bg(p.ink(0.05)))
            .on_click(cx.listener(move |this, _, _, cx| this.copy(text.clone(), cx)))
            .child(
                div()
                    .w(px(60.0))
                    .flex_none()
                    .text_size(px(11.0))
                    .text_color(if hit { p.tone(0x34c759) } else { p.text_muted })
                    .child(algo.label()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(mono_font())
                    .text_size(px(12.0))
                    .text_color(p.text_strong)
                    .child(sum.to_string()),
            )
            .when(algo.not_secure(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(11.0))
                        .text_color(p.tone(0xff9f0a))
                        .child("Not secure"),
                )
            })
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.0))
                    .text_color(p.text_muted)
                    .child(if copied { "Copied" } else { "Copy" }),
            )
    }

    fn create_row(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.text_muted)
                    .child("Checksum file"),
            )
            .children(Algo::ALL.into_iter().enumerate().map(|(ix, algo)| {
                chip(("checksum-algo", ix), algo.label(), self.algo == algo, p)
                    .debug_selector(move || format!("checksum-algo-{}", algo.ext()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.algo = algo;
                        cx.notify();
                    }))
            }))
            .child(div().flex_1())
            .when(!self.busy, |d| {
                d.child(
                    button("checksum-create", "Create checksum file", Tone::Primary, p)
                        .debug_selector(|| "checksum-create".into())
                        .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                )
            })
    }

    fn render_verify(&self, list: &Path, p: &Palette) -> Div {
        let listing = self.listing.lock().clone();
        let checked = self.checked.lock().clone();
        let name = name_of(list);
        let subtitle = match &listing {
            Some(Ok((algo, _))) => format!("{} checksums listed in {name}.", algo.label()),
            _ => format!("Checking the files listed in {name}."),
        };
        let (names, error) = match listing {
            Some(Ok((_, names))) => (names, None),
            Some(Err(e)) => (Vec::new(), Some(e)),
            None => (Vec::new(), None),
        };
        let mut counts = [0usize; 5];
        let mut rows = Vec::new();
        for (ix, (file, status)) in names.into_iter().zip(checked).enumerate() {
            let (slot, word, color) = match &status {
                Status::Ok => (0, "OK", p.tone(0x34c759)),
                Status::Failed => (1, "FAILED", p.tone(0xff6961)),
                Status::Missing => (2, "MISSING", p.tone(0xff9f0a)),
                Status::Unreadable(_) => (3, "UNREADABLE", p.tone(0xff6961)),
                Status::Invalid => (4, "INVALID LINE", p.text_muted),
            };
            counts[slot] += 1;
            let text = match status {
                Status::Unreadable(e) => format!("{file} ({e})"),
                _ => file,
            };
            rows.push(
                div()
                    .debug_selector(move || format!("checksum-check-{ix}"))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .py(px(5.0))
                    .border_b_1()
                    .border_color(p.ink(0.06))
                    .child(
                        div()
                            .w(px(96.0))
                            .flex_none()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color)
                            .child(word),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(p.text_strong)
                            .child(text),
                    ),
            );
        }
        let words = ["OK", "failed", "missing", "unreadable", "invalid lines"];
        let summary = counts
            .iter()
            .zip(words)
            .filter(|(n, _)| **n > 0)
            .map(|(n, w)| format!("{n} {w}"))
            .collect::<Vec<_>>()
            .join(", ");
        let all_ok = counts[0] == rows.len();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(header("Checksums", subtitle, p))
            .child(
                list_box(p).child(
                    div()
                        .id("checked")
                        .flex_1()
                        .overflow_y_scroll()
                        .children(rows),
                ),
            )
            .children(
                error.map(|e| {
                    status_line(e, true, p).debug_selector(|| "checksum-list-error".into())
                }),
            )
            .when(!self.busy && !summary.is_empty(), |d| {
                d.child(
                    status_line(summary, !all_ok, p)
                        .debug_selector(|| "checksum-summary".into())
                        .when(all_ok, |s| s.text_color(p.tone(0x34c759))),
                )
            })
    }
}

impl Focusable for ChecksumTool {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

#[cfg(test)]
impl ChecksumTool {
    pub fn outcomes(&self) -> Vec<(String, Option<Result<String, String>>)> {
        self.items
            .lock()
            .iter()
            .map(|i| {
                let name = i.path.file_name().unwrap().to_string_lossy().into_owned();
                let sum = i.sums.clone().map(|r| r.map(|s| s[0].1.clone()));
                (name, sum)
            })
            .collect()
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    pub fn made(&self) -> Option<Result<String, String>> {
        self.made.clone()
    }

    pub fn checked(&self) -> Vec<(String, Status)> {
        let names = match self.listing.lock().clone() {
            Some(Ok((_, names))) => names,
            _ => Vec::new(),
        };
        names.into_iter().zip(self.checked.lock().clone()).collect()
    }
}

impl Drop for ChecksumTool {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Render for ChecksumTool {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if let Some(list) = self.list.clone() {
            return div()
                .track_focus(&self.focus)
                .size_full()
                .child(self.render_verify(&list, &p));
        }
        let expected = value(&self.expected, cx);
        let done = self.done.load(Ordering::Relaxed);
        let total = self.total.load(Ordering::Relaxed);
        let fraction = if total == 0 {
            1.0
        } else {
            done as f32 / total as f32
        };
        let rows: Vec<Snapshot> = self
            .items
            .lock()
            .iter()
            .map(|i| (i.path.clone(), i.size, i.sums.clone()))
            .collect();
        let verdict = rows.iter().find_map(|(_, _, s)| match s {
            Some(Ok(s)) => matches(s, &expected).filter(|m| !m.is_empty()),
            _ => None,
        });
        let any_done = rows.iter().any(|(_, _, s)| matches!(s, Some(Ok(_))));
        let cards = rows
            .into_iter()
            .enumerate()
            .map(|(ix, (path, size, sums))| {
                let name = name_of(&path);
                let body = match &sums {
                    None => div()
                        .px(px(8.0))
                        .text_size(px(12.0))
                        .text_color(p.text_muted)
                        .child("Hashing\u{2026}"),
                    Some(Err(e)) => div()
                        .px(px(8.0))
                        .text_size(px(12.0))
                        .text_color(p.tone(0xff6961))
                        .child(e.clone()),
                    Some(Ok(s)) => {
                        let m = matches(s, &expected);
                        div().flex().flex_col().children(
                            s.iter()
                                .map(|(algo, sum)| {
                                    self.hash_row(ix, *algo, sum, m == Some(algo.label()), &p, cx)
                                })
                                .collect::<Vec<_>>(),
                        )
                    }
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .p(px(10.0))
                    .border_b_1()
                    .border_color(p.ink(0.06))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(file_icon(&name, false, false, &p))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(13.0))
                                    .text_color(p.text_strong)
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(p.text_muted)
                                    .child(fmt_size(Some(size))),
                            ),
                    )
                    .child(body)
            })
            .collect::<Vec<_>>();
        let empty_state = self.items.lock().is_empty();
        let hint = if self.targets.is_empty() {
            "Select one or more files in the pane, then open Checksums."
        } else {
            "Folders have no checksum of their own. Create a checksum file to list their files."
        };
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(header(
                "Checksums",
                "SHA-256, SHA-512, BLAKE3, SHA-1 and MD5 for the selected files. Click a value to copy it.",
                &p,
            ))
            .child(
                div()
                    .debug_selector(|| "checksum-field".into())
                    .flex()
                    .gap(px(8.0))
                    .child(field(&self.expected, &p)),
            )
            .when(!self.targets.is_empty(), |d| d.child(self.create_row(&p, cx)))
            .when_some(self.made.clone(), |d, made| {
                let (text, error) = made.map_or_else(|e| (e, true), |s| (s, false));
                d.child(status_line(text, error, &p).debug_selector(|| "checksum-made".into()))
            })
            .when(self.busy, |d| {
                d.child(
                    div()
                        .h(px(4.0))
                        .w_full()
                        .rounded_full()
                        .bg(p.ink(0.08))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .bg(p.accent)
                                .w(relative(fraction.clamp(0.02, 1.0))),
                        ),
                )
            })
            .child(if empty_state {
                list_box(&p).child(empty("hash", hint, &p))
            } else {
                list_box(&p).child(
                    div()
                        .id("sums")
                        .flex_1()
                        .overflow_y_scroll()
                        .children(cards),
                )
            })
            .when(!empty_state, |d| {
                d.child(status_line(
                    "MD5 and SHA-1 are for matching old checksums only. They are not secure.",
                    false,
                    &p,
                ))
            })
            .when(!expected.trim().is_empty() && any_done, |d| {
                d.child(match verdict {
                    Some(algo) => status_line(
                        format!("Match. The {algo} checksum is the same."),
                        false,
                        &p,
                    )
                    .debug_selector(|| "checksum-verdict".into())
                    .text_color(p.tone(0x34c759)),
                    None if self.busy => status_line("Still hashing\u{2026}", false, &p),
                    None => status_line(
                        "No match. The file differs from the checksum you pasted.",
                        true,
                        &p,
                    ),
                })
            })
    }
}
