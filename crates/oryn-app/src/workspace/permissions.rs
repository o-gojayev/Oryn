use std::path::{Path, PathBuf};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use oryn_core::permissions;

use super::Workspace;
use super::dialog::Dialog;
use crate::scale::px;
use crate::theme::Palette;

#[cfg(unix)]
pub const EDIT_LABEL: &str = "Change Permissions";
#[cfg(windows)]
pub const EDIT_LABEL: &str = "Change Attributes";
#[cfg(unix)]
const TITLE: &str = "Permissions";
#[cfg(windows)]
const TITLE: &str = "Attributes";

pub struct PermEdit {
    pub path: PathBuf,
    #[cfg(unix)]
    pub is_dir: bool,
    #[cfg(unix)]
    pub contents: bool,
    #[cfg(unix)]
    pub special: u32,
    #[cfg(windows)]
    pub readonly: bool,
    #[cfg(windows)]
    pub hidden: bool,
}

pub fn editable(path: &Path) -> bool {
    !oryn_core::vfs::is_virtual(path)
        && path
            .symlink_metadata()
            .is_ok_and(|m| !m.file_type().is_symlink())
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

impl PermEdit {
    pub fn title(&self) -> String {
        format!("{TITLE} of \u{201c}{}\u{201d}", name_of(&self.path))
    }

    #[cfg(unix)]
    pub fn subtitle(&self) -> String {
        let mut text = "Tick the boxes or type the octal value.".to_string();
        let special = permissions::special_names(self.special);
        if !special.is_empty() {
            text.push_str(&format!(" Kept as they are: {}.", special.join(", ")));
        }
        text
    }

    #[cfg(windows)]
    pub fn subtitle(&self) -> String {
        "Read-only items can't be changed until you clear it.".into()
    }
}

fn tick(
    id: (&'static str, usize),
    selector: String,
    label: impl Into<SharedString>,
    on: bool,
    p: &Palette,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::CheckBox)
        .aria_label(label.into())
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .size(px(18.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.0))
        .border_1()
        .text_size(px(11.0))
        .cursor_pointer()
        .when(on, |d| {
            d.bg(p.accent)
                .border_color(p.accent)
                .text_color(p.on_accent)
                .child("\u{2713}")
        })
        .when(!on, |d| {
            d.border_color(p.ink(0.3)).hover(|s| s.bg(p.ink(0.06)))
        })
}

#[cfg(unix)]
fn cell(width: f32) -> Div {
    div().w(px(width)).flex_none().flex().justify_center()
}

impl Workspace {
    pub(super) fn edit_permissions(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Self::perm_edit(path) {
            Ok((edit, value)) => self.open_dialog(Dialog::Permissions(edit), &value, window, cx),
            Err(e) => {
                self.close_prompt(window, cx);
                self.report(e.to_string(), cx);
            }
        }
    }

    #[cfg(unix)]
    fn perm_edit(path: PathBuf) -> std::io::Result<(PermEdit, String)> {
        let mode = permissions::mode_of(&path)?;
        let edit = PermEdit {
            is_dir: path.symlink_metadata()?.is_dir(),
            contents: false,
            special: mode & permissions::SPECIAL,
            path,
        };
        Ok((edit, permissions::octal(mode)))
    }

    #[cfg(windows)]
    fn perm_edit(path: PathBuf) -> std::io::Result<(PermEdit, String)> {
        let (readonly, hidden) = permissions::attributes(&path)?;
        let edit = PermEdit {
            path,
            readonly,
            hidden,
        };
        Ok((edit, String::new()))
    }

    #[cfg(unix)]
    pub(super) fn apply_permissions(
        &mut self,
        edit: PermEdit,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = match permissions::parse(value, edit.special) {
            Ok(mode) => mode,
            Err(e) => {
                self.dialog = Some(Dialog::Permissions(edit));
                return self.fail(e, cx);
            }
        };
        self.close_prompt(window, cx);
        let contents = edit.contents && edit.is_dir;
        let path = edit.path;
        let target = super::jobs::target_of(None, std::slice::from_ref(&path));
        self.run_job(
            "Changing permissions".into(),
            oryn_core::batch::BatchKind::Copy,
            oryn_core::services::fs_transfer::OverwritePolicy::Skip,
            target,
            move |p| permissions::apply(&path, mode, contents, p),
            cx,
        );
    }

    #[cfg(windows)]
    pub(super) fn apply_permissions(
        &mut self,
        edit: PermEdit,
        _: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match permissions::set_attributes(&edit.path, edit.readonly, edit.hidden) {
            Ok(()) => {
                self.close_prompt(window, cx);
                self.refresh_all(None, cx);
                self.report(
                    format!(
                        "Changed the attributes of \u{201c}{}\u{201d}.",
                        name_of(&edit.path)
                    ),
                    cx,
                );
            }
            Err(e) => {
                self.dialog = Some(Dialog::Permissions(edit));
                self.fail(e.to_string(), cx);
            }
        }
    }

    fn with_edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut PermEdit)) {
        if let Some(Dialog::Permissions(edit)) = &mut self.dialog {
            change(edit);
        }
        cx.notify();
    }

    #[cfg(unix)]
    pub(super) fn permission_fields(
        &self,
        edit: &PermEdit,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let typed = self.dialog_input.read(cx).value().to_string();
        let mode = permissions::parse(&typed, edit.special).ok();
        let shown = mode.unwrap_or(0);
        let label = |text: &'static str| {
            cell(64.0)
                .text_size(px(11.5))
                .text_color(p.text_muted)
                .child(text)
        };
        let rows = permissions::WHO.into_iter().enumerate().map(|(who, name)| {
            div()
                .flex()
                .items_center()
                .h(px(26.0))
                .child(
                    div()
                        .w(px(70.0))
                        .flex_none()
                        .text_size(px(12.5))
                        .text_color(p.text_strong)
                        .child(name),
                )
                .children(
                    permissions::WHAT
                        .into_iter()
                        .enumerate()
                        .map(|(what, verb)| {
                            let bit = permissions::bit(who, what);
                            let selector =
                                format!("perm-{}-{}", name.to_lowercase(), verb.to_lowercase());
                            let special = edit.special;
                            cell(64.0).child(
                                tick(
                                    ("perm-bit", who * 3 + what),
                                    selector,
                                    format!("{name} can {}", verb.to_lowercase()),
                                    shown & bit != 0,
                                    p,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        let typed = this.dialog_input.read(cx).value().to_string();
                                        let now =
                                            permissions::parse(&typed, special).unwrap_or(special);
                                        let next = permissions::octal(now ^ bit);
                                        this.dialog_input
                                            .update(cx, |s, cx| s.set_value(next, window, cx));
                                        this.dialog_error = None;
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                )
        });
        div()
            .flex()
            .flex_col()
            .mt(px(10.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .bg(p.ink(0.04))
            .border_1()
            .border_color(p.ink(0.08))
            .child(
                div()
                    .flex()
                    .child(div().w(px(70.0)).flex_none())
                    .children(permissions::WHAT.map(label)),
            )
            .children(rows)
            .child(
                div()
                    .debug_selector(|| "perm-letters".to_string())
                    .mt(px(6.0))
                    .text_size(px(12.0))
                    .font_family("Menlo")
                    .text_color(p.text_muted)
                    .child(mode.map_or_else(|| "\u{2014}".into(), permissions::symbolic)),
            )
            .when(edit.is_dir, |d| {
                d.child(
                    div()
                        .id("perm-contents-row")
                        .flex()
                        .items_start()
                        .gap(px(10.0))
                        .mt(px(12.0))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.with_edit(cx, |e| e.contents = !e.contents)
                        }))
                        .child(tick(
                            ("perm-contents", 0),
                            "perm-contents".into(),
                            "Apply to the contents",
                            edit.contents,
                            p,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(p.text_strong)
                                        .child("Apply to the contents"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .line_height(px(16.0))
                                        .text_color(p.text_muted)
                                        .child(permissions::CONTENTS_RULE),
                                ),
                        ),
                )
            })
    }

    #[cfg(windows)]
    pub(super) fn permission_fields(
        &self,
        edit: &PermEdit,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let row = |i: usize, key: &'static str, label: &'static str, on: bool| {
            div()
                .id(("attr-row", i))
                .flex()
                .items_center()
                .gap(px(10.0))
                .h(px(26.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.with_edit(cx, |e| {
                        if i == 0 {
                            e.readonly = !e.readonly;
                        } else {
                            e.hidden = !e.hidden;
                        }
                    })
                }))
                .child(tick(("attr", i), key.into(), label, on, p))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.text_strong)
                        .child(label),
                )
        };
        div()
            .flex()
            .flex_col()
            .mt(px(10.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .bg(p.ink(0.04))
            .border_1()
            .border_color(p.ink(0.08))
            .child(row(0, "attr-readonly", "Read-only", edit.readonly))
            .child(row(1, "attr-hidden", "Hidden", edit.hidden))
    }
}

#[cfg(test)]
mod tests {
    use crate::ui_tests::{dirs, open, serial};
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn a_toggle_with_no_editor_open_changes_nothing(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let (_window, ws) = open(cx, &a, &b);
        cx.update(|cx| ws.update(cx, |ws, cx| ws.with_edit(cx, |_| ())));
        assert_eq!(cx.update(|cx| ws.read(cx).dialog_kind()), None);
    }
}
