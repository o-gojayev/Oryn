use std::path::PathBuf;

use gpui_kit::*;
use oryn_core::batch::BatchKind;
use oryn_core::format::plural;
use oryn_core::picture_batch::{self, Format, Options, QUALITIES};
use oryn_core::services::fs_transfer::OverwritePolicy;
use oryn_core::split_join;

use super::Workspace;
use super::dialog::{Choice, Dialog, names_text};
use super::jobs::target_of;
use crate::actions::*;
use crate::scale::px;
use crate::theme::Palette;
use crate::tools::chip;

const NO_PICTURES: &str = "Select PNG, JPEG, WebP, GIF or BMP pictures first.";
const SIZES: [(&str, &str); 5] = [
    ("Keep size", ""),
    ("1280", "1280"),
    ("1920", "1920"),
    ("2560", "2560"),
    ("3840", "3840"),
];
const QUALITY_LABELS: [&str; 4] = ["60", "75", "85", "95"];

pub struct PictureForm {
    sources: Vec<PathBuf>,
    other: Option<PathBuf>,
    opts: Options,
    to_other: bool,
}

pub struct PictureClash {
    sources: Vec<PathBuf>,
    dir: Option<PathBuf>,
    opts: Options,
    names: Vec<String>,
    originals: usize,
}

impl PictureForm {
    pub(super) fn subtitle(&self) -> String {
        format!(
            "{}. Type the largest width and height, like 1920 or 1920x1080, or leave it empty to keep the size. Smaller pictures are never enlarged.",
            plural(self.sources.len(), "picture")
        )
    }
}

impl PictureClash {
    pub(super) fn subtitle(&self) -> String {
        let verb = if self.names.len() == 1 { "is" } else { "are" };
        let mut text = format!("{} {verb} already there.", names_text(&self.names));
        if self.originals > 0 {
            text.push_str(" Replace writes over the originals.");
        }
        text
    }
}

impl Workspace {
    pub(super) fn convert_pictures(
        &mut self,
        _: &ConvertPictures,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only(cx) {
            return;
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let sources: Vec<PathBuf> = sources
            .into_iter()
            .filter(|p| p.is_file() && picture_batch::is_picture(p))
            .collect();
        if sources.is_empty() {
            return self.report(NO_PICTURES.into(), cx);
        }
        let other = Some(self.other_dir(cx)).filter(|d| split_join::writable(d));
        let form = PictureForm {
            to_other: other.is_some(),
            sources,
            other,
            opts: Options::default(),
        };
        self.open_dialog(Dialog::Pictures(form), "", window, cx);
    }

    pub(super) fn choose_pictures(
        &mut self,
        mut form: PictureForm,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match picture_batch::parse_fit(value) {
            Err(e) => {
                self.dialog = Some(Dialog::Pictures(form));
                self.fail(e, cx);
            }
            Ok(fit) => {
                form.opts.fit = fit;
                let dir = form.other.filter(|_| form.to_other);
                let found = picture_batch::clashes(&form.sources, dir.as_deref(), form.opts.format);
                if found.names.is_empty() {
                    self.close_prompt(window, cx);
                    return self.start_pictures(
                        form.sources,
                        dir,
                        form.opts,
                        OverwritePolicy::KeepBoth,
                        cx,
                    );
                }
                let clash = PictureClash {
                    sources: form.sources,
                    dir,
                    opts: form.opts,
                    names: found.names,
                    originals: found.originals,
                };
                self.open_dialog(Dialog::PictureClash(clash), "", window, cx);
            }
        }
    }

    pub(super) fn choose_picture_clash(
        &mut self,
        clash: PictureClash,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_prompt(window, cx);
        let policy = match choice {
            Choice::Skip => OverwritePolicy::Skip,
            Choice::Overwrite => OverwritePolicy::Overwrite,
            _ => OverwritePolicy::KeepBoth,
        };
        self.start_pictures(clash.sources, clash.dir, clash.opts, policy, cx);
    }

    fn start_pictures(
        &mut self,
        sources: Vec<PathBuf>,
        dir: Option<PathBuf>,
        opts: Options,
        policy: OverwritePolicy,
        cx: &mut Context<Self>,
    ) {
        let target = target_of(dir.as_deref(), &sources);
        self.run_job(
            "Converting pictures".into(),
            BatchKind::Copy,
            policy,
            target,
            move |p| picture_batch::run(&sources, dir.as_deref(), opts, policy, p),
            cx,
        );
    }

    fn change_pictures(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut PictureForm)) {
        form_of(&mut self.dialog).map(change);
        cx.notify();
    }

    pub(super) fn picture_fields(
        &self,
        form: &PictureForm,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let typed = self.dialog_input.read(cx).value().trim().to_string();
        let sizes = SIZES.into_iter().enumerate().map(|(i, (label, size))| {
            chip(("picture-size", i), label, typed == size, p)
                .debug_selector(move || {
                    format!("picture-size-{}", label.to_lowercase().replace(' ', "-"))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dialog_input
                        .update(cx, |s, cx| s.set_value(size, window, cx));
                    this.dialog_error = None;
                    cx.notify();
                }))
        });
        let formats = [None]
            .into_iter()
            .chain(Format::ALL.map(Some))
            .enumerate()
            .map(|(i, format)| {
                let label = format.map_or("Same", Format::label);
                chip(("picture-format", i), label, form.opts.format == format, p)
                    .debug_selector(move || format!("picture-format-{}", label.to_lowercase()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_pictures(cx, |f| f.opts.format = format)
                    }))
            });
        let qualities = QUALITIES
            .into_iter()
            .zip(QUALITY_LABELS)
            .map(|(quality, label)| {
                chip(
                    ("picture-quality", quality as usize),
                    label,
                    form.opts.quality == quality,
                    p,
                )
                .debug_selector(move || format!("picture-quality-{label}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_pictures(cx, |f| f.opts.quality = quality)
                }))
            });
        let strip =
            chip(
                "picture-strip",
                "Remove location and camera data",
                form.opts.strip,
                p,
            )
            .debug_selector(|| "picture-strip".to_string())
            .on_click(cx.listener(|this, _, _, cx| {
                this.change_pictures(cx, |f| f.opts.strip = !f.opts.strip)
            }));
        let mut places = vec![
            chip("picture-beside", "Next to the originals", !form.to_other, p)
                .debug_selector(|| "picture-beside".to_string())
                .on_click(
                    cx.listener(|this, _, _, cx| this.change_pictures(cx, |f| f.to_other = false)),
                ),
        ];
        if form.other.is_some() {
            places.push(
                chip("picture-other", "The other pane's folder", form.to_other, p)
                    .debug_selector(|| "picture-other".to_string())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.change_pictures(cx, |f| f.to_other = true)
                    })),
            );
        }
        let row = |label: &'static str, chips: Vec<Stateful<Div>>| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.text_muted)
                        .child(label),
                )
                .child(div().flex().flex_wrap().gap(px(6.0)).children(chips))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .mt(px(10.0))
            .child(row("Largest size", sizes.collect()))
            .child(row("Format", formats.collect()))
            .child(row(
                "JPEG quality (WebP is saved lossless)",
                qualities.collect(),
            ))
            .child(row("Privacy", vec![strip]))
            .child(row("Save to", places))
    }
}

fn form_of(dialog: &mut Option<Dialog>) -> Option<&mut PictureForm> {
    match dialog {
        Some(Dialog::Pictures(form)) => Some(form),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Dialog, Options, PictureForm, form_of};

    #[test]
    fn only_the_pictures_dialog_has_a_form() {
        assert!(form_of(&mut None).is_none());
        assert!(form_of(&mut Some(Dialog::GoTo)).is_none());
        let form = PictureForm {
            sources: Vec::new(),
            other: None,
            opts: Options::default(),
            to_other: false,
        };
        assert!(form_of(&mut Some(Dialog::Pictures(form))).is_some());
    }
}
