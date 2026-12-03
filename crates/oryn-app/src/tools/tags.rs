use std::path::PathBuf;

use gpui_kit::component::input::InputState;
use oryn_core::plain_error::plain_error;
use oryn_core::tools::tag_defs::{SWATCHES, TagDef, TagDefs};
use oryn_core::tools::tags::Tags;

use super::*;
use crate::icons::file_icon;
use crate::theme::{TagStyles, palette, tag_color};

const ERROR: u32 = 0xff453a;

pub struct TagsTool {
    tags: Tags,
    defs: TagDefs,
    targets: Vec<PathBuf>,
    filter: String,
    pub focus: FocusHandle,
    add_name: Entity<InputState>,
    add_color: usize,
    rename_name: Option<Entity<InputState>>,
    renaming: Option<usize>,
    recoloring: Option<usize>,
    confirming: Option<usize>,
    error: Option<String>,
}

impl EventEmitter<ToolEvent> for TagsTool {}

impl TagsTool {
    pub fn new(ctx: &ToolContext, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let defs = TagDefs::load();
        let filter = ctx
            .tag
            .clone()
            .or_else(|| defs.list.first().map(|d| d.name.clone()))
            .unwrap_or_default();
        let add_name = input("New tag name", window, cx, |this, w, cx| {
            this.add_tag(w, cx)
        });
        Self {
            tags: Tags::load(),
            defs,
            targets: ctx.targets.clone(),
            filter,
            focus: cx.focus_handle(),
            add_name,
            add_color: 0,
            rename_name: None,
            renaming: None,
            recoloring: None,
            confirming: None,
            error: None,
        }
    }

    fn toggle(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.targets.is_empty() {
            return;
        }
        self.tags = Tags::load();
        self.tags.toggle(&self.targets, name);
        self.tags.save();
        cx.emit(ToolEvent::Changed);
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.defs.save();
        cx.set_global(TagStyles(self.defs.clone()));
        cx.emit(ToolEvent::Changed);
        cx.notify();
    }

    fn fail(&mut self, err: String, cx: &mut Context<Self>) {
        self.error = Some(plain_error(&err));
        cx.notify();
    }

    fn reset_editing(&mut self) {
        self.renaming = None;
        self.rename_name = None;
        self.recoloring = None;
        self.confirming = None;
        self.error = None;
    }

    fn add_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = value(&self.add_name, cx);
        match self.defs.add(&name, SWATCHES[self.add_color]) {
            Ok(()) => {
                self.error = None;
                self.add_name
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.changed(cx);
            }
            Err(e) => self.fail(e, cx),
        }
    }

    fn start_rename(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.defs.list[i].name.clone();
        let state = input("Tag name", window, cx, |this, _, cx| this.finish_rename(cx));
        state.update(cx, |s, cx| s.set_value(&old, window, cx));
        let focus = state.focus_handle(cx);
        window.focus(&focus, cx);
        self.reset_editing();
        self.renaming = Some(i);
        self.rename_name = Some(state);
        cx.notify();
    }

    fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let i = self
            .renaming
            .expect("finish_rename runs only while a tag is being renamed");
        let state = self
            .rename_name
            .clone()
            .expect("a rename in progress always has its input");
        let new = value(&state, cx).trim().to_string();
        let old = self.defs.list[i].name.clone();
        match self.defs.rename(&old, &new) {
            Ok(()) => {
                let new = self.defs.list[i].name.clone();
                let mut tags = Tags::load();
                tags.rename_tag(&old, &new);
                tags.save();
                self.tags = tags;
                if self.filter == old {
                    self.filter = new;
                }
                self.reset_editing();
                self.changed(cx);
            }
            Err(e) => self.fail(e, cx),
        }
    }

    fn cancel_editing(&mut self, cx: &mut Context<Self>) {
        self.reset_editing();
        cx.notify();
    }

    fn recolor(&mut self, i: usize, j: usize, cx: &mut Context<Self>) {
        let name = self.defs.list[i].name.clone();
        self.defs
            .recolor(&name, SWATCHES[j])
            .expect("a row's tag is always in defs.list");
        self.reset_editing();
        self.changed(cx);
    }

    fn delete(&mut self, i: usize, cx: &mut Context<Self>) {
        let name = self.defs.list[i].name.clone();
        self.defs
            .remove(&name)
            .expect("a row's tag is always in defs.list");
        let mut tags = Tags::load();
        tags.remove_tag(&name);
        tags.save();
        self.tags = tags;
        if self.filter == name {
            self.filter = self
                .defs
                .list
                .first()
                .map(|d| d.name.clone())
                .unwrap_or_default();
        }
        self.reset_editing();
        self.changed(cx);
    }

    fn question(&self, name: &str) -> String {
        match self.tags.tagged(name).len() {
            0 => format!("Remove \u{201c}{name}\u{201d}?"),
            1 => format!("Remove \u{201c}{name}\u{201d} from 1 item?"),
            n => format!("Remove \u{201c}{name}\u{201d} from {n} items?"),
        }
    }

    #[cfg(test)]
    pub fn filter_name(&self) -> &str {
        &self.filter
    }

    #[cfg(test)]
    pub fn tagged_count(&self) -> usize {
        self.tags.tagged(&self.filter).len()
    }

    #[cfg(test)]
    pub fn confirm_question(&self) -> Option<String> {
        self.confirming
            .map(|i| self.question(&self.defs.list[i].name))
    }

    fn manage_row(
        &self,
        i: usize,
        def: &TagDef,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dot = div()
            .id(("tag-dot", i))
            .debug_selector(move || format!("tag-dot-{i}"))
            .size(px(12.0))
            .rounded_full()
            .cursor_pointer()
            .bg(hex(def.color))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.recoloring = if this.recoloring == Some(i) {
                    None
                } else {
                    Some(i)
                };
                cx.notify();
            }));
        let label: AnyElement = match (self.renaming == Some(i), &self.rename_name) {
            (true, Some(state)) => field(state, p).into_any_element(),
            _ => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .text_color(p.text_strong)
                .child(def.name.clone())
                .into_any_element(),
        };
        let actions: Vec<AnyElement> = if self.renaming == Some(i) {
            vec![
                button(("tag-rename-save", i), "Save", Tone::Primary, p)
                    .debug_selector(move || format!("tag-rename-save-{i}"))
                    .on_click(cx.listener(|this, _, _, cx| this.finish_rename(cx)))
                    .into_any_element(),
                button(("tag-rename-cancel", i), "Cancel", Tone::Plain, p)
                    .debug_selector(move || format!("tag-rename-cancel-{i}"))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_editing(cx)))
                    .into_any_element(),
            ]
        } else {
            vec![
                button(("tag-rename", i), "Rename", Tone::Plain, p)
                    .debug_selector(move || format!("tag-rename-{i}"))
                    .on_click(cx.listener(move |this, _, w, cx| this.start_rename(i, w, cx)))
                    .into_any_element(),
                button(("tag-delete", i), "Delete", Tone::Plain, p)
                    .debug_selector(move || format!("tag-delete-{i}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.confirming = Some(i);
                        this.renaming = None;
                        this.recoloring = None;
                        this.error = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            ]
        };
        let mut col = div().flex().flex_col().gap(px(6.0)).child(
            div()
                .h(px(32.0))
                .px(px(12.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(dot)
                .child(label)
                .children(actions),
        );
        if self.recoloring == Some(i) {
            col = col.child(self.swatch_row(
                move |j| format!("tag-color-{i}-{j}"),
                move |this, j, cx| this.recolor(i, j, cx),
                cx,
            ));
        }
        if self.confirming == Some(i) {
            let question = self.question(&def.name);
            col = col.child(
                div()
                    .mx(px(12.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.0))
                            .text_color(p.text)
                            .child(question),
                    )
                    .child(
                        button("tag-delete-yes", "Delete", Tone::Danger, p)
                            .debug_selector(|| "tag-delete-yes".to_string())
                            .on_click(cx.listener(move |this, _, _, cx| this.delete(i, cx))),
                    )
                    .child(
                        button("tag-delete-no", "Cancel", Tone::Plain, p)
                            .debug_selector(|| "tag-delete-no".to_string())
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_editing(cx))),
                    ),
            );
        }
        col.into_any_element()
    }

    fn swatch_row(
        &self,
        selector: impl Fn(usize) -> String,
        pick: impl Fn(&mut Self, usize, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        div().mx(px(12.0)).flex().flex_wrap().gap(px(6.0)).children(
            SWATCHES.iter().enumerate().map(|(j, &c)| {
                let pick = pick.clone();
                let sel = selector(j);
                div()
                    .id(("swatch", j))
                    .debug_selector(move || sel.clone())
                    .size(px(18.0))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(hex(c))
                    .on_click(cx.listener(move |this, _, _, cx| pick(this, j, cx)))
            }),
        )
    }
}

impl Focusable for TagsTool {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TagsTool {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let n = self.targets.len();
        let subject = match n {
            0 => "Nothing selected. Select files in the pane to tag them.".to_string(),
            1 => self.targets[0]
                .file_name()
                .map(|s| format!("Tag \u{201c}{}\u{201d}", s.to_string_lossy()))
                .unwrap_or_default(),
            n => format!("Tag {n} selected items"),
        };
        let defs = self.defs.list.clone();
        let manage: Vec<AnyElement> = defs
            .iter()
            .enumerate()
            .map(|(i, def)| self.manage_row(i, def, &p, cx))
            .collect();
        let add_colors = self.swatch_row(
            |j| format!("tag-add-color-{j}"),
            |this, j, cx| {
                this.add_color = j;
                cx.notify();
            },
            cx,
        );
        let error = self.error.clone().map(|e| {
            div()
                .text_size(px(12.0))
                .text_color(hex(ERROR))
                .debug_selector(|| "tag-error".to_string())
                .child(e)
        });
        let swatches = defs.iter().enumerate().map(|(i, def)| {
            let name = def.name.clone();
            let all = n > 0 && self.targets.iter().all(|t| self.tags.has(t, &def.name));
            let col = hex(def.color);
            div()
                .id(("tag-set", i))
                .debug_selector(move || format!("tag-set-{i}"))
                .role(Role::CheckBox)
                .aria_label(def.name.clone())
                .aria_toggled(if all { Toggled::True } else { Toggled::False })
                .flex()
                .items_center()
                .gap(px(7.0))
                .px(px(10.0))
                .h(px(30.0))
                .rounded(px(15.0))
                .border_1()
                .cursor_pointer()
                .text_size(px(12.5))
                .when(all, |d| {
                    d.bg(with_alpha(col, 0.2))
                        .border_color(col)
                        .text_color(p.text_strong)
                })
                .when(!all, |d| {
                    d.border_color(white_alpha(0.12))
                        .text_color(p.text)
                        .hover(|s| s.bg(white_alpha(0.06)))
                })
                .when(n == 0, |d| d.opacity(0.4))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(&name, cx)))
                .child(div().size(px(10.0)).rounded_full().bg(col))
                .child(def.name.clone())
                .when(all, |d| {
                    d.child(div().text_size(px(11.0)).child("\u{2713}"))
                })
        });
        let filters = defs.iter().enumerate().map(|(i, def)| {
            let on = self.filter == def.name;
            let col = hex(def.color);
            let name = def.name.clone();
            div()
                .id(("tag-filter", i))
                .debug_selector(move || format!("tag-filter-{i}"))
                .size(px(22.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .border_2()
                .border_color(if on {
                    hex(0xffffff)
                } else {
                    transparent_black()
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filter = name.clone();
                    cx.notify();
                }))
                .child(div().size(px(14.0)).rounded_full().bg(col))
        });
        let tagged = self.tags.tagged(&self.filter);
        let rows = tagged.iter().enumerate().map(|(i, path)| {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let parent = path
                .parent()
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            let is_dir = path.is_dir();
            let target = path.clone();
            let dots = self
                .tags
                .of(path)
                .iter()
                .map(|c| div().size(px(8.0)).rounded_full().bg(hex(tag_color(c, cx))));
            div()
                .id(("tagged", i))
                .h(px(32.0))
                .px(px(12.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(|s| s.bg(white_alpha(0.04)))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(if is_dir {
                        ToolEvent::Open(target.clone())
                    } else {
                        ToolEvent::Reveal(target.clone())
                    })
                }))
                .child(file_icon(&name, is_dir, false, &p))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(12.5))
                        .text_color(p.text_strong)
                        .child(name),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(p.text_muted)
                        .child(parent),
                )
                .child(div().flex().gap(px(3.0)).children(dots))
        });
        let count = tagged.len();
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(header("Tags", subject, &p))
            .child(div().flex().flex_wrap().gap(px(8.0)).children(swatches))
            .child(
                div()
                    .mt(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_strong)
                            .child(format!("Tagged {}", self.filter)),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.text_muted)
                            .child(format!("{count}")),
                    )
                    .child(div().flex_1())
                    .children(filters),
            )
            .child(if count == 0 {
                list_box(&p).child(empty(
                    "tag",
                    format!("Nothing is tagged {} yet.", self.filter),
                    &p,
                ))
            } else {
                list_box(&p).child(
                    div()
                        .id("tagged-list")
                        .flex_1()
                        .overflow_y_scroll()
                        .children(rows),
                )
            })
            .child(
                div()
                    .id("tag-manage")
                    .flex_none()
                    .max_h(px(300.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_strong)
                            .child("Manage tags"),
                    )
                    .child(list_box(&p).children(manage))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        field(&self.add_name, &p)
                                            .debug_selector(|| "tag-name".to_string()),
                                    )
                                    .child(
                                        button("tag-add", "Add tag", Tone::Primary, &p)
                                            .debug_selector(|| "tag-add".to_string())
                                            .on_click(
                                                cx.listener(|this, _, w, cx| this.add_tag(w, cx)),
                                            ),
                                    ),
                            )
                            .child(add_colors),
                    )
                    .children(error),
            )
    }
}
