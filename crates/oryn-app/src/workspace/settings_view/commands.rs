use gpui_kit::*;

use super::super::Workspace;
use super::super::user_commands::{CommandEdit, RUN_ICON};
use super::Control;
use super::shortcuts::button;
use crate::icons::icon;
use crate::scale::px;
use crate::theme::Palette;
use crate::tools::{field, status_line};
use oryn_core::settings_sections::Section;
use oryn_core::user_commands::UserCommand;

const WORDS: &str = "Commands programs";
const HELP: &str = "Run a program of your own from the command palette. In its arguments, %f is the file under the cursor, %s is each selected item, %d is this folder, %o is the other pane's folder and %% is a percent sign.";

fn row(ix: usize, command: &UserCommand, p: &Palette, cx: &mut Context<Workspace>) -> AnyElement {
    let name = &command.name;
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(icon(RUN_ICON, 14.0, p.text_muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(p.text_strong)
                        .child(name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(p.text_muted)
                        .child(command.line()),
                ),
        )
        .child(
            button(
                p,
                ("command-edit", ix),
                format!("command-edit-{name}"),
                "Edit".into(),
            )
            .aria_label(format!("Edit {name}"))
            .on_click(
                cx.listener(move |this, _, window, cx| this.edit_command(Some(ix), window, cx)),
            ),
        )
        .child(
            button(
                p,
                ("command-remove", ix),
                format!("command-remove-{name}"),
                "Remove".into(),
            )
            .aria_label(format!("Remove {name}"))
            .on_click(cx.listener(move |this, _, window, cx| this.remove_command(ix, window, cx))),
        )
        .into_any_element()
}

fn form(edit: &CommandEdit, p: &Palette, cx: &mut Context<Workspace>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(field(&edit.name, p).debug_selector(|| "command-name".into()))
        .child(field(&edit.line, p).debug_selector(|| "command-line".into()))
        .children(
            edit.error
                .clone()
                .map(|e| status_line(e, true, p).debug_selector(|| "command-error".into())),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(
                    button(
                        p,
                        "command-cancel",
                        "command-cancel".into(),
                        "Cancel".into(),
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.close_command_edit(window, cx)),
                    ),
                )
                .child(
                    button(p, "command-save", "command-save".into(), "Save".into())
                        .on_click(cx.listener(|this, _, window, cx| this.save_command(window, cx))),
                ),
        )
        .into_any_element()
}

pub(super) fn command_controls(
    ws: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Vec<Control> {
    let add = div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(p.text_strong)
                        .child("Add a command"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.text_muted)
                        .child(HELP),
                ),
        )
        .child(
            button(
                p,
                "commands-add",
                "commands-add".into(),
                "Add Command".into(),
            )
            .on_click(cx.listener(|this, _, window, cx| this.edit_command(None, window, cx))),
        )
        .into_any_element();
    let mut controls = vec![Control {
        section: Section::Commands,
        title: "Add a command".into(),
        words: HELP,
        el: add,
    }];
    let editing = ws.command_edit.as_ref();
    for (ix, command) in ws.commands.list.iter().enumerate() {
        let el = match editing {
            Some(edit) if edit.index == Some(ix) => form(edit, p, cx),
            _ => row(ix, command, p, cx),
        };
        controls.push(Control {
            section: Section::Commands,
            title: command.name.clone().into(),
            words: WORDS,
            el,
        });
    }
    if let Some(edit) = editing.filter(|e| e.index.is_none()) {
        controls.push(Control {
            section: Section::Commands,
            title: "New command".into(),
            words: WORDS,
            el: form(edit, p, cx),
        });
    }
    controls
}
