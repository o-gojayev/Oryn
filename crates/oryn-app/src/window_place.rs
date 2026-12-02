use gpui_kit::*;
use oryn_core::settings::{Settings, WindowPlace};

const MIN_WIDTH: f32 = 900.0;
const MIN_HEIGHT: f32 = 560.0;
const TITLE_STRIP_HEIGHT: f32 = 40.0;
const GRAB_WIDTH: f32 = 120.0;
const GRAB_HEIGHT: f32 = 16.0;

pub(crate) fn window_options(settings: &Settings, cx: &App) -> WindowOptions {
    let (bounds, display_id, maximized) = opening(settings.window.as_ref(), cx);
    WindowOptions {
        window_bounds: Some(if maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }),
        display_id,
        titlebar: Some(TitlebarOptions {
            title: Some("Oryn".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.0), px(18.0))),
        }),
        window_decorations: Some(WindowDecorations::Client),
        window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
        app_id: Some("com.kaventro.Oryn".into()),
        ..Default::default()
    }
}

pub(crate) fn place_of(window: &Window, cx: &App) -> Option<WindowPlace> {
    let (bounds, maximized) = normal(window.window_bounds())?;
    Some(WindowPlace {
        x: f32::from(bounds.origin.x).round() as i32,
        y: f32::from(bounds.origin.y).round() as i32,
        width: f32::from(bounds.size.width).round() as u32,
        height: f32::from(bounds.size.height).round() as u32,
        maximized,
        display: window
            .display(cx)
            .and_then(|d| d.uuid().ok())
            .map(|u| u.to_string()),
    })
}

pub(crate) fn normal(bounds: WindowBounds) -> Option<(Bounds<Pixels>, bool)> {
    match bounds {
        WindowBounds::Windowed(bounds) => Some((bounds, false)),
        WindowBounds::Maximized(bounds) => Some((bounds, true)),
        WindowBounds::Fullscreen(_) => None,
    }
    .filter(|(bounds, _)| !bounds.is_empty())
}

fn opening(saved: Option<&WindowPlace>, cx: &App) -> (Bounds<Pixels>, Option<DisplayId>, bool) {
    let Some(place) = saved else {
        let bounds = Bounds::centered(None, size(px(1440.0), px(900.0)), cx);
        return (bounds, None, false);
    };
    let origin = point(px(place.x as f32), px(place.y as f32));
    let width = (place.width as f32).max(MIN_WIDTH);
    let height = (place.height as f32).max(MIN_HEIGHT);
    let saved_display = place.display.as_deref().and_then(|uuid| {
        cx.displays()
            .into_iter()
            .find(|d| d.uuid().is_ok_and(|u| u.to_string() == uuid))
    });
    let on_saved_display = saved_display
        .as_ref()
        .filter(|display| shows_title_grab(display.visible_bounds(), origin, width));
    if let Some(display) = on_saved_display {
        let bounds = Bounds::new(origin, size(px(width), px(height)));
        return (bounds, Some(display.id()), place.maximized);
    }
    let display = saved_display.or_else(|| cx.primary_display());
    let id = display.as_ref().map(|d| d.id());
    let fitted = match display.as_ref() {
        Some(display) => {
            let screen = display.visible_bounds().size;
            size(
                px(width.min(f32::from(screen.width).max(MIN_WIDTH))),
                px(height.min(f32::from(screen.height).max(MIN_HEIGHT))),
            )
        }
        None => size(px(width), px(height)),
    };
    (Bounds::centered(id, fitted, cx), id, place.maximized)
}

fn shows_title_grab(screen: Bounds<Pixels>, origin: Point<Pixels>, width: f32) -> bool {
    let strip = Bounds::new(origin, size(px(width), px(TITLE_STRIP_HEIGHT)));
    let visible = strip.intersect(&screen);
    f32::from(visible.size.width) >= GRAB_WIDTH && f32::from(visible.size.height) >= GRAB_HEIGHT
}
