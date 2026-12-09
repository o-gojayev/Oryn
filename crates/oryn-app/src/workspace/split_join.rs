use std::path::{Path, PathBuf};

use gpui_kit::*;
use oryn_core::batch::BatchKind;
use oryn_core::services::fs_transfer::OverwritePolicy;
use oryn_core::split_join;

use super::Workspace;
use super::dialog::Dialog;
use super::jobs::target_of;
use crate::actions::*;
use crate::scale::px;
use crate::theme::Palette;
use crate::tools::chip;

const PRESETS: [(&str, &str); 4] = [
    ("10 MB", "10 MB"),
    ("100 MB", "100 MB"),
    ("700 MB", "700 MB"),
    ("FAT32 (4 GB \u{2212} 1 byte)", "FAT32"),
];

impl Workspace {
    pub(super) fn split_file(
        &mut self,
        _: &SplitFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.one_file("Select one file to split.", cx) else {
            return;
        };
        let dest = self.parts_dest(&source, cx);
        let len = std::fs::metadata(&source).map_or(0, |m| m.len());
        self.open_dialog(Dialog::Split { source, dest, len }, "100 MB", window, cx);
    }

    pub(super) fn join_files(
        &mut self,
        _: &JoinFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = self.one_file(split_join::FIRST_PART, cx) else {
            return;
        };
        if let Err(text) = split_join::parts_of(&first) {
            return self.report(text, cx);
        }
        let dest = self.parts_dest(&first, cx);
        if dest
            .join(split_join::joined_name(&first))
            .symlink_metadata()
            .is_ok()
        {
            return self.open_dialog(Dialog::JoinClash { first, dest }, "", window, cx);
        }
        self.start_join(first, dest, OverwritePolicy::KeepBoth, cx);
    }

    pub(super) fn start_join(
        &mut self,
        first: PathBuf,
        dest: PathBuf,
        on_clash: OverwritePolicy,
        cx: &mut Context<Self>,
    ) {
        let target = target_of(Some(&dest), std::slice::from_ref(&first));
        self.run_job(
            "Joining".into(),
            BatchKind::Copy,
            on_clash,
            target,
            move |p| split_join::join(&first, &dest, on_clash, p),
            cx,
        );
    }

    pub(super) fn start_split(
        &mut self,
        source: PathBuf,
        dest: PathBuf,
        size: u64,
        cx: &mut Context<Self>,
    ) {
        let target = target_of(Some(&dest), std::slice::from_ref(&source));
        self.run_job(
            "Splitting".into(),
            BatchKind::Copy,
            OverwritePolicy::Skip,
            target,
            move |p| split_join::split(&source, &dest, size, p),
            cx,
        );
    }

    pub(super) fn size_presets(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let typed = self.dialog_input.read(cx).value().trim().to_string();
        div().flex().flex_wrap().gap(px(6.0)).mt(px(10.0)).children(
            PRESETS.into_iter().enumerate().map(|(i, (label, size))| {
                let selector = format!("split-size-{}", size.to_lowercase().replace(' ', "-"));
                chip(
                    ("split-size", i),
                    label,
                    typed.eq_ignore_ascii_case(size),
                    p,
                )
                .debug_selector(move || selector.clone())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dialog_input
                        .update(cx, |s, cx| s.set_value(size, window, cx));
                    this.dialog_error = None;
                    cx.notify();
                }))
            }),
        )
    }

    fn one_file(&mut self, refusal: &str, cx: &mut Context<Self>) -> Option<PathBuf> {
        if self.read_only(cx) {
            return None;
        }
        match self.sources(cx)?.as_slice() {
            [one] if one.is_file() => Some(one.clone()),
            _ => {
                self.report(refusal.into(), cx);
                None
            }
        }
    }

    fn parts_dest(&self, file: &Path, cx: &App) -> PathBuf {
        let other = self.other_dir(cx);
        if split_join::writable(&other) {
            other
        } else {
            file.parent().unwrap_or(file).to_path_buf()
        }
    }
}
