use gpui_kit::*;

use crate::scale::px;

use crate::theme::palette;

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .debug_selector(|| "tooltip".into())
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .bg(p.tooltip_bg)
            .border_1()
            .border_color(p.card_border)
            .text_size(px(12.0))
            .text_color(p.text)
            .child(self.0.clone())
    }
}

pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}
