use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::*;

use crate::scale::px;

const MIN_THUMB: f32 = 28.0;
const LINE: f32 = 40.0;
const WIDTH: f32 = 6.0;

pub fn thumb_color(dark: bool) -> Hsla {
    crate::theme::ink(dark, 0.3)
}

#[derive(Clone, Copy)]
pub enum Step {
    Line(f32),
    Page(f32),
    Start,
    End,
}

fn thumb(track: f32, max: f32, scrolled: f32, min: f32) -> Option<(f32, f32)> {
    if max <= 0.0 || track <= 0.0 {
        return None;
    }
    let len = (track * track / (track + max)).clamp(min.min(track), track);
    let top = (scrolled / max).clamp(0.0, 1.0) * (track - len);
    Some((top, len))
}

fn scrolled_for(track: f32, max: f32, len: f32, top: f32) -> f32 {
    let free = track - len;
    if free <= 0.0 {
        return 0.0;
    }
    (top / free).clamp(0.0, 1.0) * max
}

fn target(step: Step, current: f32, max: f32, view: f32, line: f32) -> f32 {
    let to = match step {
        Step::Line(dir) => current + dir * line,
        Step::Page(dir) => current + dir * (view - line).max(line),
        Step::Start => 0.0,
        Step::End => max,
    };
    to.clamp(0.0, max)
}

#[derive(Clone, Default)]
pub struct Scroll {
    handle: ScrollHandle,
    grab: Rc<Cell<Option<f32>>>,
}

impl Scroll {
    pub fn handle(&self) -> &ScrollHandle {
        &self.handle
    }

    pub fn step(&self, step: Step) {
        let max = self.handle.max_offset().y.as_f32();
        let view = self.handle.bounds().size.height.as_f32();
        let current = -self.handle.offset().y.as_f32();
        self.scroll_to(target(step, current, max, view, px(LINE).as_f32()));
    }

    fn scroll_to(&self, scrolled: f32) {
        let mut at = self.handle.offset();
        at.y = gpui_kit::px(-scrolled);
        self.handle.set_offset(at);
    }

    fn geometry(&self, track: f32) -> Option<(f32, f32)> {
        let max = self.handle.max_offset().y.as_f32();
        let scrolled = -self.handle.offset().y.as_f32();
        thumb(track, max, scrolled, px(MIN_THUMB).as_f32())
    }

    fn press(&self, y: f32, track: f32) {
        self.grab.set(self.geometry(track).map(|(top, len)| {
            let on_thumb = (top..=top + len).contains(&y);
            if on_thumb { y - top } else { len / 2.0 }
        }));
        self.drag(y, track);
    }

    fn drag(&self, y: f32, track: f32) {
        let (Some(grab), Some((_, len))) = (self.grab.get(), self.geometry(track)) else {
            return;
        };
        let max = self.handle.max_offset().y.as_f32();
        self.scroll_to(scrolled_for(track, max, len, y - grab));
    }
}

#[derive(IntoElement)]
pub struct Scrollbar {
    id: &'static str,
    scroll: Scroll,
}

impl Scrollbar {
    pub fn new(id: &'static str, scroll: &Scroll) -> Self {
        Self {
            id,
            scroll: scroll.clone(),
        }
    }
}

impl RenderOnce for Scrollbar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let scroll = self.scroll;
        let id = self.id;
        div()
            .debug_selector(move || id.to_string())
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(-20.0))
            .w(px(12.0))
            .child(
                canvas(
                    |_, _, _| {},
                    move |track, _, window, cx| {
                        paint(track, scroll, window, crate::theme::is_dark(cx))
                    },
                )
                .size_full(),
            )
    }
}

fn paint(track: Bounds<Pixels>, scroll: Scroll, window: &mut Window, dark: bool) {
    let height = track.size.height.as_f32();
    let Some((top, len)) = scroll.geometry(height) else {
        scroll.grab.set(None);
        return;
    };
    let width = px(WIDTH);
    let bar = Bounds {
        origin: point(
            track.origin.x + (track.size.width - width) / 2.0,
            track.origin.y + gpui_kit::px(top),
        ),
        size: size(width, gpui_kit::px(len)),
    };
    window.paint_quad(fill(bar, thumb_color(dark)).corner_radii(width / 2.0));
    let down = scroll.clone();
    window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble
            && ev.button == MouseButton::Left
            && track.contains(&ev.position)
        {
            down.press((ev.position.y - track.origin.y).as_f32(), height);
            window.refresh();
            cx.stop_propagation();
        }
    });
    let moving = scroll.clone();
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, _| {
        if phase == DispatchPhase::Bubble && ev.pressed_button == Some(MouseButton::Left) {
            moving.drag((ev.position.y - track.origin.y).as_f32(), height);
            window.refresh();
        }
    });
    window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| scroll.grab.set(None));
}

#[cfg(test)]
mod tests {
    use super::{Step, scrolled_for, target, thumb};

    #[test]
    fn the_thumb_is_hidden_when_everything_fits() {
        assert_eq!(thumb(300.0, 0.0, 0.0, 28.0), None);
        assert_eq!(thumb(0.0, 50.0, 0.0, 28.0), None);
    }

    #[test]
    fn the_thumb_is_in_proportion_to_the_view_and_never_smaller_than_the_minimum() {
        assert_eq!(thumb(300.0, 300.0, 0.0, 28.0), Some((0.0, 150.0)));
        assert_eq!(thumb(300.0, 300.0, 300.0, 28.0), Some((150.0, 150.0)));
        assert_eq!(thumb(300.0, 30000.0, 15000.0, 28.0), Some((136.0, 28.0)));
        assert_eq!(thumb(20.0, 30000.0, 0.0, 28.0), Some((0.0, 20.0)));
    }

    #[test]
    fn a_thumb_position_maps_back_to_a_scroll_distance() {
        assert_eq!(scrolled_for(300.0, 300.0, 150.0, 75.0), 150.0);
        assert_eq!(scrolled_for(300.0, 300.0, 150.0, -40.0), 0.0);
        assert_eq!(scrolled_for(300.0, 300.0, 150.0, 900.0), 300.0);
        assert_eq!(scrolled_for(100.0, 300.0, 100.0, 10.0), 0.0);
    }

    #[test]
    fn steps_stay_inside_the_scroll_range() {
        assert_eq!(target(Step::Line(1.0), 0.0, 500.0, 300.0, 40.0), 40.0);
        assert_eq!(target(Step::Line(-1.0), 10.0, 500.0, 300.0, 40.0), 0.0);
        assert_eq!(target(Step::Page(1.0), 0.0, 500.0, 300.0, 40.0), 260.0);
        assert_eq!(target(Step::Page(1.0), 400.0, 500.0, 300.0, 40.0), 500.0);
        assert_eq!(target(Step::Page(1.0), 0.0, 500.0, 10.0, 40.0), 40.0);
        assert_eq!(target(Step::Start, 200.0, 500.0, 300.0, 40.0), 0.0);
        assert_eq!(target(Step::End, 200.0, 500.0, 300.0, 40.0), 500.0);
    }
}
