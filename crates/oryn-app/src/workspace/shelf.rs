use std::path::{Path, PathBuf};

use super::*;
use crate::pane::DragItem;
use oryn_core::batch::BatchKind;
use oryn_core::shelf::Shelf;
use oryn_core::undo::Change;

fn parent_label(path: &Path) -> String {
    path.parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn name_label(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn offered_files(path: &Path) -> ExternalDragPayload {
    ExternalDragPayload::Files(FileDragPaths::new([(path.to_path_buf(), path.is_dir())]))
}

fn count_text(n: usize) -> String {
    if n == 1 {
        "1 item".into()
    } else {
        format!("{n} items")
    }
}

impl Workspace {
    pub(super) fn toggle_shelf(&mut self, _: &ToggleShelf, _: &mut Window, cx: &mut Context<Self>) {
        self.show_shelf = !self.show_shelf;
        cx.notify();
    }

    pub(super) fn add_to_shelf(&mut self, _: &AddToShelf, _: &mut Window, cx: &mut Context<Self>) {
        let targets = self.active_pane().read(cx).targets();
        self.shelf_add(targets, cx);
    }

    pub(crate) fn shelf_add(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return self.report("Select a file or folder first.".into(), cx);
        }
        if paths.iter().any(|p| oryn_core::vfs::is_virtual(p)) {
            return self.report(
                "Items inside archives and servers can't go on the Shelf.".into(),
                cx,
            );
        }
        let added = self.shelf.add(&paths);
        if added > 0 {
            self.shelf.save();
        }
        let text = if added == 0 {
            "Already on the Shelf.".to_string()
        } else {
            format!("Added {} to the Shelf.", count_text(added))
        };
        self.report(text, cx);
        cx.notify();
    }

    fn shelf_remove(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.shelf.remove(path) {
            self.shelf.save();
        }
        cx.notify();
    }

    fn shelf_clear(&mut self, cx: &mut Context<Self>) {
        self.shelf.clear();
        self.shelf.save();
        cx.notify();
    }

    fn shelf_reveal(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.active_pane()
            .clone()
            .update(cx, |p, cx| p.reveal(path, cx));
    }

    fn shelf_transfer(&mut self, kind: BatchKind, window: &mut Window, cx: &mut Context<Self>) {
        let sources = self.shelf.present();
        if sources.is_empty() {
            return self.report("Nothing on the Shelf to transfer.".into(), cx);
        }
        let dest = self
            .active_pane()
            .read(cx)
            .op_dir()
            .to_string_lossy()
            .into_owned();
        self.begin_transfer(kind, sources, dest, false, window, cx);
    }

    pub(super) fn copy_shelf_here(
        &mut self,
        _: &CopyShelfHere,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shelf_transfer(BatchKind::Copy, w, cx);
    }

    pub(super) fn move_shelf_here(
        &mut self,
        _: &MoveShelfHere,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shelf_transfer(BatchKind::Move, w, cx);
    }

    pub(super) fn shelf_forget_moved(&mut self, changes: &[Change]) {
        let from: Vec<PathBuf> = changes
            .iter()
            .filter_map(|c| match c {
                Change::Moved { from, .. } => Some(from.clone()),
                _ => None,
            })
            .collect();
        if self.shelf.drop_gone(&from) > 0 {
            self.shelf.save();
        }
    }

    #[cfg(test)]
    pub fn shelf_items_for_test(&self) -> Vec<PathBuf> {
        self.shelf.items.clone()
    }

    pub(super) fn render_shelf(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.show_shelf {
            return None;
        }
        let rows: Vec<AnyElement> = self
            .shelf
            .items
            .iter()
            .enumerate()
            .map(|(i, path)| self.render_shelf_row(i, path, p, cx))
            .collect();
        let empty = self.shelf.items.is_empty();
        Some(
            div()
                .id("shelf-panel")
                .debug_selector(|| "shelf-panel".to_string())
                .role(Role::Group)
                .aria_label("Shelf")
                .flex()
                .flex_col()
                .flex_none()
                .w(px(280.0))
                .h_full()
                .border_l_1()
                .border_color(p.divider)
                .bg(p.bg)
                .drag_over::<DragItem>(|s, _, _, cx| s.bg(with_alpha(palette(cx).accent, 0.12)))
                .drag_over::<ExternalPaths>(|s, _, _, cx| {
                    s.bg(with_alpha(palette(cx).accent, 0.12))
                })
                .on_drop(cx.listener(|this, item: &DragItem, _, cx| {
                    this.shelf_add(item.paths(cx), cx);
                }))
                .on_drop(cx.listener(|this, ext: &ExternalPaths, _, cx| {
                    this.shelf_add(ext.paths().to_vec(), cx);
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .px(px(14.0))
                        .py(px(12.0))
                        .border_b_1()
                        .border_color(p.divider)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text_strong)
                                        .child("Shelf"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(p.text_muted)
                                        .child(count_text(self.shelf.items.len())),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(6.0))
                                .child(shelf_button("shelf-copy", "Copy Here").on_click(
                                    cx.listener(|this, _, w, cx| {
                                        this.copy_shelf_here(&CopyShelfHere, w, cx)
                                    }),
                                ))
                                .child(shelf_button("shelf-move", "Move Here").on_click(
                                    cx.listener(|this, _, w, cx| {
                                        this.move_shelf_here(&MoveShelfHere, w, cx)
                                    }),
                                ))
                                .child(
                                    shelf_button("shelf-clear", "Clear").on_click(
                                        cx.listener(|this, _, _, cx| this.shelf_clear(cx)),
                                    ),
                                ),
                        ),
                )
                .child(
                    div()
                        .id("shelf-list")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(px(8.0))
                        .gap(px(2.0))
                        .when(empty, |d| {
                            d.child(
                                div()
                                    .p(px(8.0))
                                    .text_size(px(12.5))
                                    .text_color(p.text_muted)
                                    .child("Drag files here, or use Add to Shelf"),
                            )
                        })
                        .children(rows),
                )
                .into_any_element(),
        )
    }

    fn render_shelf_row(
        &self,
        i: usize,
        path: &Path,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let missing = Shelf::missing(path);
        let is_dir = !missing && path.is_dir();
        let name = name_label(path);
        let drag = DragItem::of(path, is_dir);
        let remove_path = path.to_path_buf();
        let reveal_path = path.to_path_buf();
        let out_dragged = path.to_path_buf();
        div()
            .id(("shelf-row", i))
            .debug_selector(move || format!("shelf-row-{i}"))
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(6.0))
            .hover(|s| s.bg(white_alpha(0.05)))
            .when(missing, |d| d.opacity(0.7))
            .on_drag(drag, crate::pane::FilePane::drag_preview)
            .external_drag_payload(move |_: &DragItem, _, _| Some(offered_files(&out_dragged)))
            .child(file_icon(&name, is_dir, false, p))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(p.text)
                            .child(name),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(p.text_dim)
                            .child(parent_label(path)),
                    ),
            )
            .when(missing, |d| {
                d.child(
                    div()
                        .debug_selector(move || format!("shelf-missing-{i}"))
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .text_size(px(10.5))
                        .bg(white_alpha(0.08))
                        .text_color(p.text_muted)
                        .child("Missing"),
                )
            })
            .child(
                row_button(
                    ("shelf-reveal", i),
                    format!("shelf-reveal-{i}"),
                    "folder-open",
                )
                .aria_label("Reveal in folder")
                .on_click(cx.listener(move |this, _, _, cx| this.shelf_reveal(&reveal_path, cx))),
            )
            .child(
                row_button(("shelf-remove", i), format!("shelf-remove-{i}"), "x")
                    .aria_label("Remove from Shelf")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.shelf_remove(&remove_path, cx)),
                    ),
            )
            .into_any_element()
    }
}

fn shelf_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(|| id.to_string())
        .role(Role::Button)
        .aria_label(label)
        .px(px(10.0))
        .py(px(4.0))
        .rounded(px(6.0))
        .text_size(px(12.0))
        .bg(white_alpha(0.08))
        .border_1()
        .border_color(white_alpha(0.1))
        .text_color(hex(0xd1d1d6))
        .cursor_pointer()
        .hover(|s| s.bg(white_alpha(0.14)))
        .child(label)
}

fn row_button(
    id: (&'static str, usize),
    selector: String,
    icon_name: &'static str,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(22.0))
        .rounded(px(4.0))
        .cursor_pointer()
        .hover(|s| s.bg(white_alpha(0.1)))
        .child(icon(icon_name, 13.0, hex(0x9a9aa2)))
}
