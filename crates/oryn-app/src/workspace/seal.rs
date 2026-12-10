use std::path::{Path, PathBuf};

use anyhow::Context as _;

use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zeroize::Zeroizing;

use oryn_core::batch::BatchKind;
use oryn_core::services::age_lock::{self, Key, Lock, Sealer, Unsealer};
use oryn_core::services::fs_transfer::OverwritePolicy;

use super::Workspace;
use super::dialog::{Choice, Dialog, hint, input_box};
use super::jobs::target_of;
use crate::actions::*;
use crate::pane::FilePane;
use crate::scale::px;
use crate::theme::Palette;

pub enum Unsealed {
    Save,
    Open(Entity<FilePane>),
    Preview(u64),
}

pub enum SealWork {
    Seal {
        sources: Vec<PathBuf>,
        dir: PathBuf,
        sealer: Sealer,
    },
    Unseal {
        sources: Vec<PathBuf>,
        dir: PathBuf,
        unsealer: Unsealer,
    },
}

impl SealWork {
    pub(super) fn dir(&self) -> &Path {
        match self {
            SealWork::Seal { dir, .. } | SealWork::Unseal { dir, .. } => dir,
        }
    }
}

pub struct Asked {
    pub sealed: Vec<PathBuf>,
    pub dir: PathBuf,
    pub then: Unsealed,
    pub passphrase: bool,
}

impl Asked {
    fn dialog(self) -> Dialog {
        Dialog::Unseal {
            sealed: self.sealed,
            dir: self.dir,
            then: self.then,
            passphrase: self.passphrase,
        }
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Workspace {
    pub(super) fn encrypt_files(
        &mut self,
        _: &EncryptFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only(cx) {
            return;
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let dir = self.active_pane().read(cx).op_dir();
        let dialog = Dialog::Seal {
            sources,
            dir,
            keys: false,
        };
        self.open_dialog(dialog, "", window, cx);
    }

    pub(super) fn decrypt_files(
        &mut self,
        _: &DecryptFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only(cx) {
            return;
        }
        let Some(sealed) = self.sources(cx) else {
            return;
        };
        if !sealed.iter().all(|path| age_lock::is_sealed(path)) {
            return self.notify_active("Select .age files to decrypt.".into(), cx);
        }
        let dir = self.active_pane().read(cx).op_dir();
        self.ask_key(sealed, dir, Unsealed::Save, window, cx);
    }

    pub(super) fn ask_key(
        &mut self,
        sealed: Vec<PathBuf>,
        dir: PathBuf,
        then: Unsealed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first = sealed[0].clone();
        let task = cx.background_spawn(async move { age_lock::asks_passphrase(&first) });
        cx.spawn_in(window, async move |this, cx| {
            let asks = task.await;
            let _ = this.update_in(cx, |ws, window, cx| match asks {
                Ok(passphrase) => {
                    let asked = Asked {
                        sealed,
                        dir,
                        then,
                        passphrase,
                    };
                    if ws.dialog.is_none() {
                        ws.open_dialog(asked.dialog(), "", window, cx);
                    }
                }
                Err(e) => ws.notify_active(
                    format!("Can't decrypt \u{201c}{}\u{201d}: {e}", name_of(&sealed[0])),
                    cx,
                ),
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn choose_seal(
        &mut self,
        sources: Vec<PathBuf>,
        dir: PathBuf,
        keys: bool,
        choice: Choice,
        typed: Zeroizing<String>,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Choice::Keys(keys) = choice {
            let dialog = Dialog::Seal { sources, dir, keys };
            return self.open_dialog(dialog, "", window, cx);
        }
        let lock = if keys {
            Ok(Lock::Keys {
                text: value,
                dir: dir.clone(),
            })
        } else {
            self.refusal(&typed, cx)
                .map_or(Ok(Lock::Passphrase(typed)), Err)
        };
        match lock
            .map_err(str::to_string)
            .and_then(|lock| age_lock::sealer(&lock).map_err(|e| e.to_string()))
        {
            Ok(sealer) => {
                self.forget_typed_password(window, cx);
                self.close_prompt(window, cx);
                let work = SealWork::Seal {
                    sources,
                    dir,
                    sealer,
                };
                self.start_sealing(work, window, cx);
            }
            Err(refusal) => {
                self.dialog = Some(Dialog::Seal { sources, dir, keys });
                self.fail(refusal, cx);
            }
        }
    }

    pub(super) fn choose_unseal(
        &mut self,
        asked: Asked,
        choice: Choice,
        typed: Zeroizing<String>,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if choice == Choice::Browse {
            self.dialog = Some(asked.dialog());
            return self.pick_key_file(window, cx);
        }
        let key = match (asked.passphrase, typed.is_empty(), value.is_empty()) {
            (true, true, _) => Err("Type the passphrase.".to_string()),
            (true, false, _) => Ok(Key::Passphrase(typed)),
            (false, _, true) => Err("Choose a key file.".to_string()),
            (false, _, false) => {
                let path = super::palette::expand(&value).unwrap_or_else(|| asked.dir.join(&value));
                Ok(Key::File(path))
            }
        };
        let unsealer = key.and_then(|key| age_lock::unsealer(&key).map_err(|e| e.to_string()));
        let unsealer = match unsealer {
            Ok(unsealer) => unsealer,
            Err(refusal) => {
                self.dialog = Some(asked.dialog());
                return self.fail(refusal, cx);
            }
        };
        self.forget_typed_password(window, cx);
        self.close_prompt(window, cx);
        let first = asked.sealed[0].clone();
        let task = cx.background_spawn(async move {
            let opens = age_lock::opens(&first, &unsealer);
            (opens, unsealer)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (opens, unsealer) = task.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                let refusal = match opens {
                    Ok(true) => return ws.unsealed(asked, unsealer, window, cx),
                    Ok(false) if asked.passphrase => "Wrong passphrase. Try again.".to_string(),
                    Ok(false) => format!(
                        "This key doesn't open \u{201c}{}\u{201d}.",
                        name_of(&asked.sealed[0])
                    ),
                    Err(e) => e.to_string(),
                };
                if ws.dialog.is_some() {
                    return ws.notify_active(refusal, cx);
                }
                let keep = if asked.passphrase { "" } else { value.as_str() };
                ws.open_dialog(asked.dialog(), keep, window, cx);
                ws.fail(refusal, cx);
            });
        })
        .detach();
    }

    fn pick_key_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await.ok().and_then(Result::ok).flatten();
            let Some(path) = picked.and_then(|paths| paths.into_iter().next()) else {
                return;
            };
            let _ = this.update_in(cx, |ws, window, cx| {
                let text = path.to_string_lossy().into_owned();
                ws.dialog_input
                    .update(cx, |s, cx| s.set_value(text, window, cx));
            });
        })
        .detach();
    }

    fn unsealed(
        &mut self,
        asked: Asked,
        unsealer: Unsealer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Asked {
            sealed, dir, then, ..
        } = asked;
        if let Unsealed::Save = then {
            let work = SealWork::Unseal {
                sources: sealed,
                dir,
                unsealer,
            };
            return self.start_sealing(work, window, cx);
        }
        let source = sealed[0].clone();
        let task = cx.background_spawn({
            let source = source.clone();
            async move {
                let name = age_lock::opened_name(&source);
                let copy = crate::opener::temp_copy_as(&source, &name);
                let copy = copy.context("No room for a temporary copy.")?;
                age_lock::unseal_to(&source, &copy, &unsealer).map(|()| copy)
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let copy = task.await;
            let _ = this.update_in(cx, |ws, window, cx| match (copy, then) {
                (Ok(copy), Unsealed::Open(pane)) => {
                    let name = name_of(&source);
                    pane.update(cx, |p, cx| {
                        cx.emit(crate::pane::PaneEvent::OpenedFile(source.clone()));
                        p.finish_open(Some(copy), &name, cx)
                    });
                }
                (Ok(copy), Unsealed::Preview(ticket)) if ticket == ws.quick_ticket => {
                    ws.show_quick(copy, window, cx)
                }
                (Ok(_), _) => {}
                (Err(e), _) => ws.notify_active(
                    format!("Couldn't open \u{201c}{}\u{201d}: {e}", name_of(&source)),
                    cx,
                ),
            });
        })
        .detach();
    }

    fn start_sealing(&mut self, work: SealWork, window: &mut Window, cx: &mut Context<Self>) {
        let (sources, sealing) = match &work {
            SealWork::Seal { sources, .. } => (sources, true),
            SealWork::Unseal { sources, .. } => (sources, false),
        };
        let names: Vec<String> = age_lock::targets(sources, work.dir(), sealing)
            .iter()
            .filter(|target| target.symlink_metadata().is_ok())
            .map(|target| name_of(target))
            .collect();
        if names.is_empty() {
            self.run_sealing(work, OverwritePolicy::Skip, cx);
        } else if self.dialog.is_some() {
            let text = format!(
                "{} already exists. Close this dialog and try again.",
                names[0]
            );
            self.notify_active(text, cx);
        } else {
            self.open_dialog(Dialog::SealClash { work, names }, "", window, cx);
        }
    }

    pub(super) fn seal_chosen(
        &mut self,
        work: SealWork,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_prompt(window, cx);
        let policy = match choice {
            Choice::Overwrite => OverwritePolicy::Overwrite,
            Choice::Skip => OverwritePolicy::Skip,
            _ => OverwritePolicy::KeepBoth,
        };
        self.run_sealing(work, policy, cx);
    }

    fn run_sealing(&mut self, work: SealWork, policy: OverwritePolicy, cx: &mut Context<Self>) {
        match work {
            SealWork::Seal {
                sources,
                dir,
                sealer,
            } => {
                let target = target_of(Some(&dir), &sources);
                let kind = BatchKind::Encrypt;
                self.run_job(
                    kind.verb().into(),
                    kind,
                    policy,
                    target,
                    move |p| age_lock::seal_all(&sources, &dir, &sealer, policy, p),
                    cx,
                );
            }
            SealWork::Unseal {
                sources,
                dir,
                unsealer,
            } => {
                let target = target_of(Some(&dir), &sources);
                let kind = BatchKind::Decrypt;
                self.run_job(
                    kind.verb().into(),
                    kind,
                    policy,
                    target,
                    move |p| age_lock::unseal_all(&sources, &dir, &unsealer, policy, p),
                    cx,
                );
            }
        }
    }

    pub(super) fn seal_fields(&self, keys: bool, p: &Palette, cx: &mut Context<Self>) -> Div {
        let options = [
            ("seal-passphrase", "Passphrase"),
            ("seal-keys", "Public keys"),
        ];
        let pick = |this: &mut Self, keys: bool, w: &mut Window, cx: &mut Context<Self>| {
            this.choose(Choice::Keys(keys), w, cx)
        };
        let hint_text = if keys {
            "age1\u{2026}, ssh-ed25519 \u{2026} and ssh-rsa \u{2026} keys work."
        } else {
            "Uses scrypt. A long passphrase of several words is best."
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .mt(px(10.0))
            .when(!keys, |d| {
                d.child(input_box(
                    Input::new(&self.dialog_repeat).aria_label("Repeat password"),
                    p,
                ))
            })
            .child(self.pair_picker(("seal-mode", "Encrypt with"), options, keys, pick, p, cx))
            .child(hint("seal-hint", hint_text, p))
    }
}
