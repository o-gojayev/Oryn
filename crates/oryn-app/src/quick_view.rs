use std::ops::Range;
use std::path::PathBuf;

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::scale::px;
use oryn_core::format::{fmt_size, time_text};
use oryn_core::office::OfficeDoc;
use oryn_core::plain_error::plain_error;
use oryn_core::preview::{self, Block, Kind, Lang, Span, Tok};
use oryn_core::ui::edit_text;

use crate::actions::*;
use crate::document::{DocumentServices, PdfPanel};
use crate::icons::{file_icon, icon};
use crate::media::{AudioPanel, MediaServices, VideoPanel};
use crate::theme::{Palette, black_alpha, mono_font, palette, with_alpha};

const MAX_TEXT: usize = 2 * 1024 * 1024;

pub enum QuickEvent {
    Close,
    Step(isize),
}

enum Next {
    Leave,
    Event(QuickEvent),
    Load(PathBuf),
}

enum Body {
    Image,
    Lines {
        lines: Vec<SharedString>,
        lang: Option<Lang>,
        truncated: bool,
    },
    Markdown(Vec<Block>, bool),
    Office(OfficeDoc),
    Audio(Entity<AudioPanel>),
    Video(Entity<VideoPanel>),
    Pdf(Entity<PdfPanel>),
    Media,
    NotDownloaded,
    Error(String),
}

pub struct QuickView {
    path: PathBuf,
    kind: Kind,
    size: u64,
    modified: String,
    body: Body,
    hex: bool,
    raw: bool,
    highlights: Vec<Vec<(Range<usize>, Tok)>>,
    services: MediaServices,
    documents: DocumentServices,
    editor: Option<Entity<TextareaState>>,
    original: String,
    disk: String,
    refocus: bool,
    pending: Option<Next>,
    edit_error: Option<String>,
    pub focus: FocusHandle,
}

fn button(id: &'static str, label: &'static str, primary: bool, p: &Palette) -> Stateful<Div> {
    let base = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex()
        .items_center()
        .px(px(10.0))
        .h(px(26.0))
        .rounded(px(6.0))
        .text_size(px(12.0))
        .cursor_pointer()
        .child(label);
    if primary {
        base.bg(p.accent)
            .text_color(p.on_accent)
            .hover(|s| s.bg(p.accent_hover).text_color(p.on_accent_hover))
    } else {
        base.bg(p.ink(0.06))
            .text_color(p.text_strong)
            .hover(|s| s.bg(p.ink(0.12)))
    }
}

impl EventEmitter<QuickEvent> for QuickView {}

pub(crate) fn code_span_style(p: &Palette) -> HighlightStyle {
    HighlightStyle {
        color: Some(p.tone(0xff8170)),
        background_color: Some(p.ink(0.08)),
        ..Default::default()
    }
}

pub(crate) fn tok_color(p: &Palette, t: Tok) -> Option<Hsla> {
    Some(match t {
        Tok::Keyword => p.tone(0xff7ab2),
        Tok::String => p.tone(0xff8170),
        Tok::Number => p.tone(0xd9c97c),
        Tok::Comment => p.tone(0x7f8c98),
        Tok::Type => p.tone(0x5dd8ff),
        Tok::Punct => p.tone(0xa9b1ba),
        Tok::Plain => return None,
    })
}

pub fn open_default(path: &std::path::Path) {
    crate::opener::open(path);
}

impl QuickView {
    #[cfg(test)]
    pub fn shown(&self) -> &std::path::Path {
        &self.path
    }

    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            path: PathBuf::new(),
            kind: Kind::Binary,
            size: 0,
            modified: String::new(),
            body: Body::Media,
            hex: false,
            raw: false,
            highlights: Vec::new(),
            services: MediaServices::from_app(cx),
            documents: DocumentServices::from_app(cx),
            editor: None,
            original: String::new(),
            disk: String::new(),
            refocus: false,
            pending: None,
            edit_error: None,
            focus: cx.focus_handle(),
        };
        view.load(path, cx);
        view
    }

    pub fn load(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let meta = std::fs::metadata(&path).ok();
        self.size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        self.modified = meta
            .and_then(|m| m.modified().ok())
            .map(time_text)
            .unwrap_or_default();
        self.kind = preview::kind_of(&path);
        self.highlights.clear();
        if self.editor.take().is_some() {
            self.refocus = true;
        }
        self.original.clear();
        self.disk.clear();
        self.pending = None;
        self.edit_error = None;
        let text = |lang: Option<Lang>| match preview::read_text(&path, MAX_TEXT) {
            Ok((t, truncated)) => Body::Lines {
                lines: t
                    .lines()
                    .map(|l| SharedString::from(l.replace('\t', "    ")))
                    .collect(),
                lang,
                truncated,
            },
            Err(e) => Body::Error(e.to_string()),
        };
        let placeholder =
            oryn_core::cloud::listing_state(&path) == oryn_core::cloud::CloudState::Placeholder;
        self.body = match self.kind {
            _ if placeholder => Body::NotDownloaded,
            Kind::Image => Body::Image,
            Kind::Code(lang) => text(Some(lang)),
            Kind::Text => text(None),
            Kind::Markdown if self.raw => text(None),
            Kind::Markdown => match preview::read_text(&path, MAX_TEXT) {
                Ok((t, truncated)) => Body::Markdown(preview::markdown(&t), truncated),
                Err(e) => Body::Error(e.to_string()),
            },
            Kind::Office => match self.documents.office.read(&path) {
                Ok(doc) => Body::Office(doc),
                Err(e) => Body::Error(e.to_string()),
            },
            Kind::Audio => {
                let services = self.services.clone();
                let target = path.clone();
                Body::Audio(cx.new(|cx| AudioPanel::new(target, services, cx)))
            }
            Kind::Video => {
                let services = self.services.clone();
                let target = path.clone();
                Body::Video(cx.new(|cx| VideoPanel::new(target, services, cx)))
            }
            Kind::Pdf => {
                let documents = self.documents.clone();
                let target = path.clone();
                Body::Pdf(cx.new(|cx| PdfPanel::new(target, documents, cx)))
            }
            Kind::Binary => Body::Media,
        };
        if let Body::Lines {
            lines,
            lang: Some(lang),
            ..
        } = &self.body
        {
            let mut block = false;
            self.highlights = lines
                .iter()
                .map(|l| {
                    let mut at = 0;
                    preview::highlight(l, *lang, &mut block)
                        .into_iter()
                        .map(|(t, s)| {
                            let r = at..at + s.len();
                            at = r.end;
                            (r, t)
                        })
                        .collect()
                })
                .collect();
        }
        self.hex = matches!(self.body, Body::Media) && self.kind == Kind::Binary;
        self.path = path;
    }

    fn kind_label(&self) -> String {
        let ext = preview::extension(&self.path).to_uppercase();
        let base = match self.kind {
            Kind::Image => "Image",
            Kind::Markdown => "Markdown",
            Kind::Code(_) => "Source code",
            Kind::Text => "Text",
            Kind::Office => "Document",
            Kind::Audio => "Audio",
            Kind::Video => "Video",
            Kind::Pdf => "PDF document",
            Kind::Binary => "File",
        };
        if ext.is_empty() {
            base.to_string()
        } else {
            format!("{base} \u{00b7} {ext}")
        }
    }

    fn render_lines(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let Body::Lines {
            lines, truncated, ..
        } = &self.body
        else {
            return div().into_any_element();
        };
        let count = lines.len();
        let digits = count.max(1).to_string().len() as f32;
        let truncated = *truncated;
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                uniform_list(
                    "qv-lines",
                    count,
                    cx.processor(move |this, range: Range<usize>, _, cx| {
                        let p = palette(cx);
                        let Body::Lines { lines, .. } = &this.body else {
                            return Vec::new();
                        };
                        range
                            .map(|i| {
                                let text = lines[i].clone();
                                let styled = match this.line_styles(i, &p) {
                                    h if !h.is_empty() => StyledText::new(text).with_highlights(h),
                                    _ => StyledText::new(text),
                                };
                                div()
                                    .id(("qv-line", i))
                                    .flex()
                                    .h(px(19.0))
                                    .items_center()
                                    .child(
                                        div()
                                            .flex_none()
                                            .w(px(digits * 8.0 + 22.0))
                                            .pr(px(14.0))
                                            .text_right()
                                            .text_color(p.text_dim)
                                            .child((i + 1).to_string()),
                                    )
                                    .child(
                                        div().whitespace_nowrap().text_color(p.text).child(styled),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    }),
                )
                .flex_1()
                .py(px(8.0))
                .font_family(mono_font())
                .text_size(px(12.5)),
            )
            .when(truncated, |d| {
                d.child(
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .text_size(px(11.5))
                        .text_color(p.text_muted)
                        .border_t_1()
                        .border_color(p.ink(0.06))
                        .debug_selector(|| "qv-truncated".into())
                        .child("Showing the first 2 MB."),
                )
            })
            .into_any_element()
    }

    fn render_markdown(&self, blocks: &[Block], p: &Palette) -> AnyElement {
        let rich = |text: &str, base: Hsla| {
            let mut s = String::new();
            let mut hl = Vec::new();
            for (span, part) in preview::inline(text) {
                let start = s.len();
                s.push_str(&part);
                let style = match span {
                    Span::Plain => continue,
                    Span::Bold => HighlightStyle {
                        font_weight: Some(FontWeight::BOLD),
                        color: Some(p.text_strong),
                        ..Default::default()
                    },
                    Span::Italic => HighlightStyle {
                        font_style: Some(FontStyle::Italic),
                        ..Default::default()
                    },
                    Span::Code => code_span_style(p),
                    Span::Link => HighlightStyle {
                        color: Some(p.accent),
                        underline: Some(UnderlineStyle {
                            thickness: px(1.0),
                            color: Some(with_alpha(p.accent, 0.5)),
                            wavy: false,
                        }),
                        ..Default::default()
                    },
                };
                hl.push((start..s.len(), style));
            }
            div()
                .text_color(base)
                .child(StyledText::new(s).with_highlights(hl))
        };
        div()
            .id("qv-md")
            .size_full()
            .overflow_y_scroll()
            .px(px(36.0))
            .py(px(24.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .text_size(px(14.0))
            .line_height(px(22.0))
            .children(blocks.iter().take(3000).map(|b| {
                match b {
                    Block::Heading(level, text) => {
                        let size = match level {
                            1 => 26.0,
                            2 => 21.0,
                            3 => 17.0,
                            _ => 15.0,
                        };
                        div()
                            .mt(px(if *level <= 2 { 10.0 } else { 4.0 }))
                            .text_size(px(size))
                            .line_height(px(size * 1.3))
                            .font_weight(FontWeight::BOLD)
                            .when(*level <= 2, |d| {
                                d.pb(px(6.0)).border_b_1().border_color(p.ink(0.08))
                            })
                            .child(rich(text, p.text_strong))
                            .into_any_element()
                    }
                    Block::Paragraph(text) => rich(text, p.text).into_any_element(),
                    Block::Bullet(depth, text) => div()
                        .flex()
                        .gap(px(8.0))
                        .pl(px(*depth as f32 * 20.0 + 4.0))
                        .child(div().text_color(p.text_muted).child("\u{2022}"))
                        .child(rich(text, p.text))
                        .into_any_element(),
                    Block::Numbered(n, text) => div()
                        .flex()
                        .gap(px(8.0))
                        .pl(px(4.0))
                        .child(div().text_color(p.text_muted).child(format!("{n}.")))
                        .child(rich(text, p.text))
                        .into_any_element(),
                    Block::Quote(text) => div()
                        .pl(px(14.0))
                        .border_l_2()
                        .border_color(with_alpha(p.accent, 0.6))
                        .child(rich(text, p.text_secondary))
                        .into_any_element(),
                    Block::Code(code) => div()
                        .debug_selector(|| "md-code".into())
                        .p(px(12.0))
                        .rounded(px(8.0))
                        .bg(black_alpha(0.3))
                        .border_1()
                        .border_color(p.ink(0.06))
                        .font_family(mono_font())
                        .text_size(px(12.5))
                        .line_height(px(19.0))
                        .text_color(p.text)
                        .child(code.clone())
                        .into_any_element(),
                    Block::Rule => div()
                        .debug_selector(|| "md-rule".into())
                        .h(px(1.0))
                        .my(px(6.0))
                        .bg(p.ink(0.1))
                        .into_any_element(),
                }
            }))
            .into_any_element()
    }

    fn render_office(&self, doc: &OfficeDoc, p: &Palette) -> AnyElement {
        if !doc.sheets.is_empty() {
            return div()
                .id("qv-sheets")
                .size_full()
                .overflow_scroll()
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(18.0))
                .children(doc.sheets.iter().map(|sheet| {
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .mb(px(6.0))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_strong)
                                .child(sheet.name.clone()),
                        )
                        .children(sheet.rows.iter().take(500).enumerate().map(|(ri, row)| {
                            div()
                                .debug_selector(move || format!("sheet-row-{ri}"))
                                .flex()
                                .when(ri == 0, |d| {
                                    d.font_weight(FontWeight::SEMIBOLD).bg(p.ink(0.05))
                                })
                                .children(row.iter().enumerate().map(|(ci, cell)| {
                                    div()
                                        .debug_selector(move || format!("sheet-cell-{ri}-{ci}"))
                                        .w(px(140.0))
                                        .flex_none()
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .border_1()
                                        .border_color(p.ink(0.06))
                                        .truncate()
                                        .text_size(px(12.0))
                                        .text_color(p.text)
                                        .child(cell.clone())
                                }))
                        }))
                }))
                .into_any_element();
        }
        div()
            .id("qv-doc")
            .size_full()
            .overflow_y_scroll()
            .px(px(40.0))
            .py(px(28.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .text_size(px(14.0))
            .line_height(px(22.0))
            .text_color(p.text)
            .children(
                doc.paragraphs
                    .iter()
                    .take(3000)
                    .map(|para| div().child(para.replace('\t', "    "))),
            )
            .into_any_element()
    }

    #[cfg(test)]
    pub fn is_hex(&self) -> bool {
        self.hex
    }

    fn render_hex(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = (self.size.min(256 * 1024 * 1024)).div_ceil(16) as usize;
        let path = self.path.clone();
        uniform_list(
            "qv-hex",
            rows,
            cx.processor(move |_, range: Range<usize>, _, cx| {
                let p = palette(cx);
                let start = range.start as u64 * 16;
                let len = range.len() * 16;
                preview::hex_dump(&path, start, len)
                    .unwrap_or_default()
                    .into_iter()
                    .enumerate()
                    .map(|(i, line)| {
                        div()
                            .id(("hex", range.start + i))
                            .flex()
                            .gap(px(18.0))
                            .h(px(19.0))
                            .items_center()
                            .child(
                                div()
                                    .w(px(80.0))
                                    .text_color(p.text_dim)
                                    .child(format!("{:08x}", line.offset)),
                            )
                            .child(div().w(px(400.0)).text_color(p.text).child(line.hex))
                            .child(div().text_color(p.text_muted).child(line.ascii))
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .size_full()
        .px(px(16.0))
        .py(px(8.0))
        .font_family(mono_font())
        .text_size(px(12.5))
        .into_any_element()
    }

    #[cfg(test)]
    pub fn audio(&self) -> Option<&Entity<AudioPanel>> {
        match &self.body {
            Body::Audio(panel) => Some(panel),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn pdf(&self) -> Option<&Entity<PdfPanel>> {
        match &self.body {
            Body::Pdf(panel) => Some(panel),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn office(&self) -> Option<&OfficeDoc> {
        match &self.body {
            Body::Office(doc) => Some(doc),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn not_downloaded(&self) -> bool {
        matches!(self.body, Body::NotDownloaded)
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        match &self.body {
            Body::Error(e) => Some(e),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn video(&self) -> Option<&Entity<VideoPanel>> {
        match &self.body {
            Body::Video(panel) => Some(panel),
            _ => None,
        }
    }

    fn toggle_playback(&mut self, cx: &mut Context<Self>) {
        match &self.body {
            Body::Audio(panel) => panel.update(cx, |p, cx| p.toggle(cx)),
            Body::Video(panel) => panel.read(cx).play(),
            _ => {}
        }
    }

    fn seek_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Body::Audio(panel) = &self.body {
            panel.update(cx, |p, cx| p.step(forward, cx));
        }
    }

    pub(crate) fn line_styles(&self, i: usize, p: &Palette) -> Vec<(Range<usize>, HighlightStyle)> {
        self.highlights
            .get(i)
            .into_iter()
            .flatten()
            .filter_map(|(r, t)| {
                tok_color(p, *t).map(|c| {
                    (
                        r.clone(),
                        HighlightStyle {
                            color: Some(c),
                            ..Default::default()
                        },
                    )
                })
            })
            .collect()
    }

    #[cfg(test)]
    pub fn text_lines(&self) -> Option<&[SharedString]> {
        match &self.body {
            Body::Lines { lines, .. } => Some(lines),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn showing_source(&self) -> bool {
        self.raw && matches!(self.body, Body::Lines { .. })
    }

    fn show(&mut self, raw: bool, hex: bool, cx: &mut Context<Self>) {
        if self.kind == Kind::Markdown && raw != self.raw {
            self.raw = raw;
            self.load(self.path.clone(), cx);
        }
        self.hex = hex;
        cx.notify();
    }

    fn can_edit(&self) -> bool {
        if crate::opener::is_temp_copy(&self.path) {
            return false;
        }
        match &self.body {
            Body::Lines { truncated, .. } | Body::Markdown(_, truncated) => {
                edit_text::editable(self.kind, *truncated)
            }
            _ => false,
        }
    }

    fn dirty(&self, cx: &App) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|e| e.read(cx).value().as_ref() != self.original.as_str())
    }

    pub fn offer(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.dirty(cx) {
            self.pending = Some(Next::Load(path));
        } else {
            self.load(path, cx);
        }
    }

    pub fn request(&mut self, event: QuickEvent, cx: &mut Context<Self>) {
        if self.dirty(cx) {
            self.pending = Some(Next::Event(event));
            cx.notify();
        } else {
            cx.emit(event);
        }
    }

    fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() || !self.can_edit() {
            return;
        }
        let disk = match edit_text::read_for_edit(&self.path, MAX_TEXT as u64) {
            Ok(disk) => disk,
            Err(e) => {
                self.edit_error = Some(plain_error(&e));
                cx.notify();
                return;
            }
        };
        let text = disk.replace("\r\n", "\n");
        let editor = cx.new(|cx| TextareaState::new(window, cx));
        editor.update(cx, |s, cx| s.set_value(text.clone(), window, cx));
        editor.update(cx, |s, cx| s.focus(window, cx));
        self.original = text;
        self.disk = disk;
        self.hex = false;
        self.editor = Some(editor);
        cx.notify();
    }

    fn leave_edit(&mut self) {
        if self.editor.take().is_some() {
            self.refocus = true;
        }
        self.original.clear();
        self.disk.clear();
        self.pending = None;
        self.edit_error = None;
    }

    fn stop_editing(&mut self, cx: &mut Context<Self>) {
        if self.dirty(cx) {
            self.pending = Some(Next::Leave);
        } else {
            self.leave_edit();
        }
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(editor) = &self.editor else {
            return false;
        };
        let edited = editor.read(cx).value().to_string();
        let text = edit_text::to_disk(&edited, &self.disk);
        match edit_text::save_text(&self.path, &text) {
            Ok(()) => {
                let path = self.path.clone();
                self.load(path, cx);
                cx.notify();
                true
            }
            Err(e) => {
                self.edit_error = Some(plain_error(&e));
                cx.notify();
                false
            }
        }
    }

    fn finish(&mut self, next: Option<Next>, cx: &mut Context<Self>) {
        match next {
            Some(Next::Event(event)) => cx.emit(event),
            Some(Next::Load(path)) => self.load(path, cx),
            _ => {}
        }
    }

    fn save_pending(&mut self, cx: &mut Context<Self>) {
        let next = self.pending.take();
        if self.save(cx) {
            self.finish(next, cx);
        } else {
            self.pending = next;
            cx.notify();
        }
    }

    fn discard_pending(&mut self, cx: &mut Context<Self>) {
        let next = self.pending.take();
        self.leave_edit();
        self.finish(next, cx);
        cx.notify();
    }

    fn keep_editing(&mut self, cx: &mut Context<Self>) {
        self.pending = None;
        cx.notify();
    }

    #[cfg(test)]
    pub fn editing(&self) -> bool {
        self.editor.is_some()
    }

    #[cfg(test)]
    pub fn prompting(&self) -> bool {
        self.pending.is_some()
    }

    #[cfg(test)]
    pub fn edit_error(&self) -> Option<&str> {
        self.edit_error.as_deref()
    }

    #[cfg(test)]
    pub fn footer_text(&self) -> String {
        self.footer(false)
    }

    fn footer(&self, can_hex: bool) -> String {
        if self.editor.is_some() {
            let save = if cfg!(target_os = "macos") {
                "\u{2318}S"
            } else {
                "Ctrl+S"
            };
            return format!("{save} saves \u{00b7} Esc stops editing");
        }
        let mut parts = vec!["\u{2191} \u{2193} previous or next file"];
        match self.body {
            Body::Audio(_) => {
                parts.push("Enter plays or pauses \u{00b7} Shift \u{2190} \u{2192} skips 5 s")
            }
            Body::Video(_) => parts.push("Enter plays in your default player"),
            _ => {}
        }
        if self.kind == Kind::Markdown {
            parts.push("R shows the source");
        }
        if self.can_edit() {
            parts.push("E edits");
        }
        if can_hex {
            parts.push("Tab switches to Hex");
        }
        parts.push("Esc closes");
        parts.join(" \u{00b7} ")
    }

    fn render_media(&self, p: &Palette) -> AnyElement {
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .child(file_icon(&name, false, false, p).size(px(96.0)))
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text_strong)
                    .child(name),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.text_muted)
                    .child(format!(
                        "{} \u{00b7} {}",
                        self.kind_label(),
                        fmt_size(Some(self.size))
                    )),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.text_muted)
                    .child("No preview for this kind of file. Try the Hex view."),
            )
            .into_any_element()
    }
}

impl Focusable for QuickView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for QuickView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.refocus) {
            window.focus(&self.focus, cx);
        }
        let p = palette(cx);
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let can_hex = !matches!(self.body, Body::Image | Body::NotDownloaded) && self.size > 0;
        let editing = self.editor.is_some();
        let body = if let Some(editor) = &self.editor {
            Textarea::new(editor)
                .appearance(false)
                .bordered(false)
                .font_family(mono_font())
                .text_size(px(12.5))
                .size_full()
                .into_any_element()
        } else if self.hex && can_hex {
            self.render_hex(cx)
        } else {
            match &self.body {
                Body::Image => div()
                    .size_full()
                    .p(px(20.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        img(self.path.clone())
                            .size_full()
                            .object_fit(ObjectFit::Contain)
                            .with_fallback({
                                let c = p.text_muted;
                                move || {
                                    div()
                                        .text_color(c)
                                        .child("This image can't be shown.")
                                        .into_any_element()
                                }
                            }),
                    )
                    .into_any_element(),
                Body::Lines { .. } => self.render_lines(&p, cx),
                Body::Markdown(blocks, _) => self.render_markdown(blocks, &p),
                Body::Office(doc) => self.render_office(doc, &p),
                Body::Audio(panel) => panel.clone().into_any_element(),
                Body::Video(panel) => panel.clone().into_any_element(),
                Body::Pdf(panel) => panel.clone().into_any_element(),
                Body::Media => self.render_media(&p),
                Body::NotDownloaded => div()
                    .debug_selector(|| "quick-view-cloud".to_string())
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .text_color(p.text_muted)
                    .child(icon("cloud", 16.0, p.text_muted))
                    .child("Not downloaded")
                    .into_any_element(),
                Body::Error(e) => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.tone(0xff6961))
                    .child(e.clone())
                    .into_any_element(),
            }
        };
        let tab = |id: &'static str, label: &'static str, on: bool| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .role(Role::Tab)
                .aria_label(label)
                .aria_selected(on)
                .px(px(10.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .text_size(px(12.0))
                .cursor_pointer()
                .text_color(if on { p.text_strong } else { p.text_muted })
                .when(on, |d| d.bg(p.ink(0.1)))
                .when(!on, |d| d.hover(|s| s.text_color(p.text_strong)))
                .child(label)
        };
        let path = self.path.clone();
        let context = if editing {
            "QuickViewEdit"
        } else {
            "QuickView"
        };
        div()
            .id("quick-view")
            .key_context(context)
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &CancelPrompt, _, cx| this.request(QuickEvent::Close, cx)),
            )
            .on_action(
                cx.listener(|this, _: &QuickLook, _, cx| this.request(QuickEvent::Close, cx)),
            )
            .on_action(
                cx.listener(|this, _: &MoveUp, _, cx| this.request(QuickEvent::Step(-1), cx)),
            )
            .on_action(
                cx.listener(|this, _: &MoveDown, _, cx| this.request(QuickEvent::Step(1), cx)),
            )
            .on_action(cx.listener(|this, _: &EditText, window, cx| this.start_edit(window, cx)))
            .on_action(cx.listener(|this, _: &SaveText, _, cx| {
                this.save(cx);
            }))
            .on_action(cx.listener(|this, _: &StopEditing, _, cx| this.stop_editing(cx)))
            .on_action(cx.listener(|this, _: &TogglePlayback, _, cx| this.toggle_playback(cx)))
            .on_action(cx.listener(|this, _: &SeekForward, _, cx| this.seek_step(true, cx)))
            .on_action(cx.listener(|this, _: &SeekBackward, _, cx| this.seek_step(false, cx)))
            .on_action(cx.listener(|this, _: &ToggleHex, _, cx| {
                this.hex = !this.hex;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSource, _, cx| {
                if this.kind == Kind::Markdown {
                    this.show(!this.raw, false, cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(14.0))
            .bg(p.quick_panel.opacity(0.98))
            .border_1()
            .border_color(p.ink(0.12))
            .overflow_hidden()
            .shadow(vec![BoxShadow {
                color: black_alpha(0.75),
                offset: point(px(0.0), px(28.0)),
                blur_radius: px(70.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .h(px(48.0))
                    .px(px(14.0))
                    .border_b_1()
                    .border_color(p.ink(0.08))
                    .child(file_icon(&name, false, false, &p))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text_strong)
                                    .child(name),
                            )
                            .child(div().text_size(px(11.0)).text_color(p.text_muted).child(
                                format!(
                                    "{} \u{00b7} {} \u{00b7} {}",
                                    self.kind_label(),
                                    fmt_size(Some(self.size)),
                                    self.modified
                                ),
                            )),
                    )
                    .when(can_hex && !editing, |d| {
                        d.child(
                            div()
                                .flex()
                                .p(px(2.0))
                                .rounded(px(7.0))
                                .bg(p.ink(0.05))
                                .child(
                                    tab("qv-preview", "Preview", !self.hex && !self.raw).on_click(
                                        cx.listener(|this, _, _, cx| this.show(false, false, cx)),
                                    ),
                                )
                                .when(self.kind == Kind::Markdown, |d| {
                                    d.child(
                                        tab("qv-source", "Source", !self.hex && self.raw).on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.show(true, false, cx)
                                            }),
                                        ),
                                    )
                                })
                                .child(tab("qv-hex", "Hex", self.hex).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.hex = true;
                                        cx.notify();
                                    },
                                ))),
                        )
                    })
                    .when(editing, |d| {
                        d.child(button("qv-save", "Save", true, &p).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.save(cx);
                            },
                        )))
                        .child(
                            button("qv-discard", "Discard", false, &p).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.leave_edit();
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .when(self.can_edit() && !editing, |d| {
                        d.child(button("qv-edit", "Edit", false, &p).on_click(
                            cx.listener(|this, _, window, cx| this.start_edit(window, cx)),
                        ))
                    })
                    .child(
                        div()
                            .id("qv-open")
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(10.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .text_size(px(12.0))
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .cursor_pointer()
                            .hover(|s| s.bg(p.accent_hover).text_color(p.on_accent_hover))
                            .on_click(move |_, _, _| open_default(&path))
                            .child("Open"),
                    )
                    .child(
                        div()
                            .id("qv-close")
                            .debug_selector(|| "qv-close".to_string())
                            .size(px(26.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.ink(0.08)))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.request(QuickEvent::Close, cx)),
                            )
                            .child(icon("x", 14.0, p.text_muted)),
                    ),
            )
            .when(self.pending.is_some(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(14.0))
                        .h(px(40.0))
                        .border_b_1()
                        .border_color(p.ink(0.08))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(12.5))
                                .text_color(p.text_strong)
                                .child("You have unsaved changes."),
                        )
                        .child(
                            button("qv-unsaved-save", "Save", true, &p)
                                .on_click(cx.listener(|this, _, _, cx| this.save_pending(cx))),
                        )
                        .child(
                            button("qv-unsaved-discard", "Discard", false, &p)
                                .on_click(cx.listener(|this, _, _, cx| this.discard_pending(cx))),
                        )
                        .child(
                            button("qv-unsaved-keep", "Keep editing", false, &p)
                                .on_click(cx.listener(|this, _, _, cx| this.keep_editing(cx))),
                        ),
                )
            })
            .child(div().flex_1().min_h_0().child(body))
            .when_some(self.edit_error.clone(), |d, error| {
                d.child(
                    div()
                        .flex_none()
                        .px(px(14.0))
                        .py(px(5.0))
                        .text_size(px(11.5))
                        .text_color(p.tone(0xff6961))
                        .border_t_1()
                        .border_color(p.ink(0.06))
                        .child(error),
                )
            })
            .child(
                div()
                    .flex_none()
                    .px(px(14.0))
                    .py(px(5.0))
                    .text_size(px(11.0))
                    .text_color(p.text_dim)
                    .border_t_1()
                    .border_color(p.ink(0.06))
                    .child(self.footer(can_hex)),
            )
    }
}
