use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::actions::{PickAfter, PickBefore};
use crate::scale::px;
use crate::theme::Palette;
use oryn_core::services::archive_format::{Format, Level, Packing};

use super::Workspace;
use super::dialog::Choice;

const FORMAT_IDS: [&str; 4] = ["pack-zip", "pack-tar-gz", "pack-tar-xz", "pack-tar-zst"];
const LEVEL_IDS: [&str; 3] = ["pack-fast", "pack-normal", "pack-best"];
pub(super) const PACK_CHOICES: usize = FORMAT_IDS.len() + LEVEL_IDS.len();

pub(super) fn format_hint(format: Format) -> &'static str {
    match format {
        Format::Zip => "Opens on every computer without an extra app.",
        Format::TarGz => "Common on Linux and macOS. Keeps permissions and links.",
        Format::TarXz => "Smaller than TAR.GZ, but slower to make.",
        Format::TarZst => "Small and very fast. Older systems may need an extra app to open it.",
    }
}

struct Group {
    id: &'static str,
    label: &'static str,
    first: usize,
    options: Vec<(&'static str, &'static str, Packing)>,
}

impl Workspace {
    fn pick_packing(
        &mut self,
        packing: Packing,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(focus, cx);
        self.choose(Choice::Pack(packing), window, cx);
    }

    pub(super) fn pack_fields(
        &self,
        packing: Packing,
        focus: &[FocusHandle],
        saves_as: String,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let formats = Group {
            id: "pack-format",
            label: "Format",
            first: 0,
            options: Format::ALL
                .iter()
                .zip(FORMAT_IDS)
                .map(|(&format, id)| (id, format.label(), Packing { format, ..packing }))
                .collect(),
        };
        let levels = Group {
            id: "pack-level",
            label: "Compression",
            first: FORMAT_IDS.len(),
            options: Level::ALL
                .iter()
                .zip(LEVEL_IDS)
                .map(|(&level, id)| (id, level.label(), Packing { level, ..packing }))
                .collect(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(self.pack_group(formats, packing, focus, p, cx))
            .child(self.pack_group(levels, packing, focus, p, cx))
            .child(
                div()
                    .debug_selector(|| "pack-hint".to_string())
                    .text_size(px(12.0))
                    .line_height(px(17.0))
                    .text_color(p.text_muted)
                    .child(format!(
                        "{} Saves as {saves_as}.",
                        format_hint(packing.format)
                    )),
            )
    }

    fn pack_group(
        &self,
        group: Group,
        packing: Packing,
        focus: &[FocusHandle],
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let at = group
            .options
            .iter()
            .position(|(_, _, value)| *value == packing)
            .unwrap_or(0);
        let last = group.options.len() - 1;
        let step = |to: usize| (group.options[to].2, focus[group.first + to].clone());
        let (before, before_focus) = step(at.saturating_sub(1));
        let (after, after_focus) = step((at + 1).min(last));
        let choices = group
            .options
            .iter()
            .enumerate()
            .map(|(i, &(id, label, value))| {
                let on = i == at;
                let handle = focus[group.first + i].clone();
                div()
                    .id(id)
                    .debug_selector(move || id.to_string())
                    .role(Role::RadioButton)
                    .aria_label(label)
                    .aria_selected(on)
                    .track_focus(&handle.clone().tab_stop(on))
                    .flex_1()
                    .flex()
                    .justify_center()
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .text_size(px(12.5))
                    .cursor_pointer()
                    .text_color(if on { p.on_accent } else { p.text })
                    .when(on, |d| d.bg(p.accent))
                    .when(!on, |d| d.hover(|s| s.bg(p.ink(0.08))))
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.pick_packing(value, &handle, w, cx)),
                    )
                    .child(label)
            });
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.text_muted)
                    .child(group.label),
            )
            .child(
                div()
                    .id(group.id)
                    .key_context("PackGroup")
                    .on_action(cx.listener(move |this, _: &PickBefore, w, cx| {
                        this.pick_packing(before, &before_focus, w, cx)
                    }))
                    .on_action(cx.listener(move |this, _: &PickAfter, w, cx| {
                        this.pick_packing(after, &after_focus, w, cx)
                    }))
                    .role(Role::RadioGroup)
                    .aria_label(group.label)
                    .flex()
                    .gap(px(4.0))
                    .p(px(3.0))
                    .rounded(px(8.0))
                    .bg(p.ink(0.05))
                    .children(choices),
            )
    }
}

#[cfg(test)]
impl Workspace {
    pub(crate) fn packing_for_test(&self, window: &Window) -> Option<(Packing, Option<usize>)> {
        match &self.dialog {
            Some(super::dialog::Dialog::Compress { packing, focus, .. }) => {
                Some((*packing, focus.iter().position(|f| f.is_focused(window))))
            }
            _ => None,
        }
    }
}
