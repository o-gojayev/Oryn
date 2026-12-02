use gpui_kit::*;

use crate::scale::px;

use crate::theme::{hex, palette};

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .bg(hex(0x2c2c30))
            .border_1()
            .border_color(p.card_border)
            .text_size(px(12.0))
            .text_color(p.text)
            .child(self.0.clone())
    }
}

pub fn tip(text: &'static str) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| Tip(text.into())).into()
}
