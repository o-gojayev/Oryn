use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use gpui_kit::component::input::InputState;
use oryn_core::format::{fmt_size, plural};
use oryn_core::tools::checksum::{
    Algo, Status, Sums, check_list, create_list, hash_file, is_list, list_path, matches,
    not_downloaded, read_list,
};
use parking_lot::Mutex;

use super::*;
use crate::icons::file_icon;
use crate::theme::{mono_font, palette};

type Snapshot = (PathBuf, u64, Option<Result<Sums, String>>);
const WORDS: [&str; 5] = ["OK", "failed", "missing", "unreadable", "invalid lines"];

#[derive(Default)]
struct Checked {
    algo: Option<Algo>,
    names: Vec<String>,
    statuses: Vec<Status>,
    counts: [usize; 5],
}

fn slot(status: &Status) -> usize {
    match status {
        Status::Ok => 0,
        Status::Failed => 1,
        Status::Missing => 2,
        Status::Unreadable(_) => 3,
        Status::Invalid => 4,
    }
}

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
    hashed: Vec<Algo>,
    creating: bool,
    made: Option<Result<String, String>>,
    list: Option<PathBuf>,
    list_error: Option<String>,
    checked: Arc<Mutex<Checked>>,
    pub focus: FocusHandle,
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
        cx.observe(&expected, |this, _, cx| {
            this.rehash(cx);
            cx.notify()
        })
        .detach();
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
            hashed: Vec::new(),
            creating: false,
            made: None,
            list,
            list_error: None,
            checked: Arc::default(),
            focus: cx.focus_handle(),
        };
        match tool.list.clone() {
            Some(list) => tool.verify(list, cx),
            None => tool.rehash(cx),
        }
        tool
    }

    fn wanted(&self, cx: &App) -> Vec<Algo> {
        let pasted = match value(&self.expected, cx).trim().len() {
            32 => Some(Algo::Md5),
            40 => Some(Algo::Sha1),
            _ => None,
        };
        Algo::ALL
            .into_iter()
            .filter(|a| !a.not_secure() || *a == self.algo || Some(*a) == pasted)
            .collect()
    }

    fn rehash(&mut self, cx: &mut Context<Self>) {
        let wanted = self.wanted(cx);
        if self.list.is_some() || self.creating || wanted == self.hashed {
            return;
        }
        self.hashed = wanted;
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::default();
        self.done.store(0, Ordering::Relaxed);
        for item in self.items.lock().iter_mut() {
            item.sums = None;
        }
        self.start(cx);
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.items.lock().is_empty() {
            return;
        }
        let algos = self.hashed.clone();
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
                    let res = match hash_file(&path, &algos, &done, &cancel) {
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
        self.creating = true;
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
                t.creating = false;
                if made.is_ok() {
                    cx.emit(ToolEvent::Changed);
                }
                t.made = Some(made);
                t.rehash(cx);
            },
        ));
    }

    fn verify(&mut self, list: PathBuf, cx: &mut Context<Self>) {
        let checked = self.checked.clone();
        let done = self.done.clone();
        let cancel = self.cancel.clone();
        self.busy = true;
        self.task = Some(run_bg(
            cx,
            move || {
                let base = list.parent().unwrap_or(Path::new(""));
                let (algos, lines) = read_list(&list).map_err(|e| e.to_string())?;
                {
                    let mut c = checked.lock();
                    c.names = lines.iter().map(|l| l.name.clone()).collect();
                    c.algo = algos.first().copied();
                }
                check_list(base, &algos, &lines, &done, &cancel, |algo, status| {
                    let mut c = checked.lock();
                    c.algo = Some(algo);
                    c.counts[slot(&status)] += 1;
                    c.statuses.push(status);
                });
                Ok(())
            },
            |t, read: Result<(), String>, cx| {
                t.busy = false;
                if let Err(e) = read {
                    t.list = None;
                    t.list_error = Some(e);
                    t.rehash(cx);
                }
            },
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
                        this.rehash(cx);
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

    fn check_row(&self, ix: usize, c: &Checked, p: &Palette) -> Div {
        let status = &c.statuses[ix];
        let (word, color) = match status {
            Status::Ok => ("OK", p.tone(0x34c759)),
            Status::Failed => ("FAILED", p.tone(0xff6961)),
            Status::Missing => ("MISSING", p.tone(0xff9f0a)),
            Status::Unreadable(_) => ("UNREADABLE", p.tone(0xff6961)),
            Status::Invalid => ("INVALID LINE", p.text_muted),
        };
        let file = &c.names[ix];
        let text = match status {
            Status::Unreadable(e) => format!("{file} ({e})"),
            _ => file.clone(),
        };
        div()
            .debug_selector(move || format!("checksum-check-{ix}"))
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(10.0))
            .h(px(26.0))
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
            )
    }

    fn render_verify(&self, list: &Path, p: &Palette, cx: &mut Context<Self>) -> Div {
        let (algo, n, counts) = {
            let c = self.checked.lock();
            (c.algo, c.statuses.len(), c.counts)
        };
        let name = name_of(list);
        let subtitle = match algo {
            Some(algo) => format!("{} checksums listed in {name}.", algo.label()),
            None => format!("Checking the files listed in {name}."),
        };
        let summary = counts
            .iter()
            .zip(WORDS)
            .filter(|(n, _)| **n > 0)
            .map(|(n, w)| format!("{n} {w}"))
            .collect::<Vec<_>>()
            .join(", ");
        let all_ok = counts[0] == n;
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(header("Checksums", subtitle, p))
            .child(
                list_box(p).child(
                    uniform_list(
                        "checked",
                        n,
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            let p = palette(cx);
                            let c = this.checked.lock();
                            range
                                .map(|ix| this.check_row(ix, &c, &p))
                                .collect::<Vec<_>>()
                        }),
                    )
                    .flex_1(),
                ),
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
        let c = self.checked.lock();
        c.names.iter().cloned().zip(c.statuses.clone()).collect()
    }

    pub fn hashed(&self) -> Vec<Algo> {
        self.items.lock()[0]
            .sums
            .clone()
            .and_then(Result::ok)
            .map(|s| s.into_iter().map(|(a, _)| a).collect())
            .unwrap_or_default()
    }

    pub fn list_error(&self) -> Option<String> {
        self.list_error.clone()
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
                .child(self.render_verify(&list, &p, cx));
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
                "SHA-256, SHA-512 and BLAKE3 for the selected files. Pick or paste SHA-1 or MD5 to add it. Click a value to copy it.",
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
            .when_some(self.list_error.clone(), |d, e| {
                d.child(status_line(e, true, &p).debug_selector(|| "checksum-list-error".into()))
            })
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
