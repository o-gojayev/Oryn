use gpui_kit::{App, Global, Hsla, Rgba, SharedString, WindowAppearance};
use oryn_core::settings::ThemeChoice;
use oryn_core::tools::tag_defs::{TagDef, TagDefs};

#[derive(Clone, Copy)]
pub struct Tray {
    pub name: &'static str,
    pub accent: u32,
    pub accent_hover: u32,
}

pub struct TagStyles(pub TagDefs);

impl Global for TagStyles {}

pub const GRAY_TAG: u32 = 0x8e8e93;

pub fn tag_list(cx: &App) -> Vec<TagDef> {
    cx.try_global::<TagStyles>()
        .map(|s| s.0.list.clone())
        .unwrap_or_else(|| TagDefs::default().list)
}

pub fn tag_color(name: &str, cx: &App) -> u32 {
    cx.try_global::<TagStyles>()
        .and_then(|s| s.0.color(name))
        .unwrap_or(GRAY_TAG)
}

pub const TRAYS: [Tray; 6] = [
    Tray {
        name: "Graphite Blue",
        accent: 0x0a84ff,
        accent_hover: 0x0071e3,
    },
    Tray {
        name: "Ocean",
        accent: 0x00b4d8,
        accent_hover: 0x0096c7,
    },
    Tray {
        name: "Ember",
        accent: 0xff9f0a,
        accent_hover: 0xf0883e,
    },
    Tray {
        name: "Emerald",
        accent: 0x34c759,
        accent_hover: 0x28a745,
    },
    Tray {
        name: "Purple",
        accent: 0xbf5af2,
        accent_hover: 0xa838e0,
    },
    Tray {
        name: "Mono",
        accent: 0xd1d1d6,
        accent_hover: 0xe5e5ea,
    },
];

pub struct OrynTheme {
    pub tray: usize,
    pub choice: ThemeChoice,
    pub system_dark: bool,
}

impl OrynTheme {
    pub fn new(tray: usize, choice: ThemeChoice, system_dark: bool) -> Self {
        Self {
            tray,
            choice,
            system_dark,
        }
    }

    pub fn dark(&self) -> bool {
        match self.choice {
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
            ThemeChoice::System => self.system_dark,
        }
    }
}

impl Global for OrynTheme {}

pub fn is_dark_appearance(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

pub fn hex(v: u32) -> Hsla {
    Rgba {
        r: ((v >> 16) & 0xff) as f32 / 255.0,
        g: ((v >> 8) & 0xff) as f32 / 255.0,
        b: (v & 0xff) as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

pub fn white_alpha(a: f32) -> Hsla {
    Rgba {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a,
    }
    .into()
}

pub fn black_alpha(a: f32) -> Hsla {
    Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a,
    }
    .into()
}

pub fn is_dark(cx: &App) -> bool {
    cx.try_global::<OrynTheme>()
        .map(OrynTheme::dark)
        .unwrap_or(true)
}

pub fn with_alpha(c: Hsla, a: f32) -> Hsla {
    Hsla { a, ..c }
}

fn channel_linear(c: u32) -> f64 {
    let s = f64::from(c) / 255.0;
    if s <= 0.03928 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

pub fn luminance(v: u32) -> f64 {
    0.2126 * channel_linear((v >> 16) & 0xff)
        + 0.7152 * channel_linear((v >> 8) & 0xff)
        + 0.0722 * channel_linear(v & 0xff)
}

pub fn contrast(a: u32, b: u32) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}

fn mix(v: u32, toward: u32, t: f32) -> u32 {
    let step = |shift: u32| {
        let c = ((v >> shift) & 0xff) as f32;
        let target = ((toward >> shift) & 0xff) as f32;
        (c + (target - c) * t).round() as u32
    };
    (step(16) << 16) | (step(8) << 8) | step(0)
}

pub fn readable(v: u32, on: &[u32], min: f64) -> u32 {
    (0..=20)
        .map(|step| mix(v, 0x000000, step as f32 / 20.0))
        .find(|c| on.iter().all(|bg| contrast(*c, *bg) >= min))
        .unwrap_or(0x000000)
}

pub const DANGER: u32 = 0xd70015;
pub const DANGER_HOVER: u32 = 0xb8000f;

fn on_accent_for(fill: u32) -> u32 {
    if contrast(0xffffff, fill) >= contrast(0x1c1c1e, fill) {
        0xffffff
    } else {
        0x1c1c1e
    }
}

struct Scheme {
    dark: bool,
    bg: u32,
    card: u32,
    text: u32,
    text_strong: u32,
    text_secondary: u32,
    text_sidebar: u32,
    text_crumb: u32,
    text_muted: u32,
    text_dim: u32,
    text_faint: u32,
    terminal_bg: u32,
    icon_dim: u32,
    icon_soft: u32,
    icon_title: u32,
    tab_inactive: u32,
    tooltip_bg: u32,
    quick_panel: u32,
    panel: u32,
    sheet_panel: u32,
}

const DARK: Scheme = Scheme {
    dark: true,
    bg: 0x141416,
    card: 0x242428,
    text: 0xf5f5f7,
    text_strong: 0xffffff,
    text_secondary: 0xc4c4c8,
    text_sidebar: 0xd1d1d6,
    text_crumb: 0xa8a8ac,
    text_muted: 0x8e8e93,
    text_dim: 0x727276,
    text_faint: 0x636366,
    terminal_bg: 0x111214,
    icon_dim: 0x78787c,
    icon_soft: 0x9a9aa2,
    icon_title: 0xa1a1a6,
    tab_inactive: 0xa0a0a5,
    tooltip_bg: 0x2c2c30,
    quick_panel: 0x1c1c20,
    panel: 0x1e1e22,
    sheet_panel: 0x1f1f23,
};

const LIGHT: Scheme = Scheme {
    dark: false,
    bg: 0xf2f2f5,
    card: 0xffffff,
    text: 0x1c1c1e,
    text_strong: 0x000000,
    text_secondary: 0x3a3a3c,
    text_sidebar: 0x3a3a3c,
    text_crumb: 0x5c5c61,
    text_muted: 0x6e6e73,
    text_dim: 0x76767b,
    text_faint: 0x8a8a8f,
    terminal_bg: 0x111214,
    icon_dim: 0x6e6e73,
    icon_soft: 0x6e6e73,
    icon_title: 0x6e6e73,
    tab_inactive: 0x5c5c61,
    tooltip_bg: 0xffffff,
    quick_panel: 0xffffff,
    panel: 0xffffff,
    sheet_panel: 0xffffff,
};

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    surfaces: [u32; 3],
    pub bg: Hsla,
    pub card: Hsla,
    pub divider: Hsla,
    pub card_border: Hsla,
    pub control: Hsla,
    pub control_border: Hsla,
    pub text: Hsla,
    pub text_strong: Hsla,
    pub text_secondary: Hsla,
    pub text_sidebar: Hsla,
    pub text_crumb: Hsla,
    pub text_muted: Hsla,
    pub text_dim: Hsla,
    pub text_faint: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_text: Hsla,
    pub on_accent: Hsla,
    pub on_accent_hover: Hsla,
    pub accent_soft: Hsla,
    pub terminal_bg: Hsla,
    pub icon_dim: Hsla,
    pub icon_soft: Hsla,
    pub icon_title: Hsla,
    pub tab_inactive: Hsla,
    pub tooltip_bg: Hsla,
    pub quick_panel: Hsla,
    pub panel: Hsla,
    pub sheet_panel: Hsla,
}

pub fn ink(dark: bool, a: f32) -> Hsla {
    if dark { white_alpha(a) } else { black_alpha(a) }
}

impl Palette {
    pub fn ink(&self, a: f32) -> Hsla {
        ink(self.dark, a)
    }

    pub fn icon(&self, v: u32) -> Hsla {
        if self.dark {
            hex(v)
        } else {
            hex(readable(v, &self.surfaces, 3.0))
        }
    }

    pub fn ring(&self) -> Hsla {
        if self.dark {
            hex(0xffffff)
        } else {
            self.text_strong
        }
    }

    pub fn off_track(&self) -> Hsla {
        if self.dark {
            ink(true, 0.16)
        } else {
            hex(0x8e8e93)
        }
    }

    pub fn tone(&self, v: u32) -> Hsla {
        if self.dark {
            hex(v)
        } else {
            hex(readable(v, &self.surfaces, 4.5))
        }
    }
}

fn surfaces_of(s: &Scheme) -> [u32; 3] {
    [
        s.bg,
        s.card,
        mix(mix(s.card, 0x000000, 0.15), 0x000000, 0.025),
    ]
}

fn accent_text_for(accent: u32, scheme: &Scheme) -> u32 {
    if scheme.dark {
        accent
    } else {
        readable(accent, &surfaces_of(scheme), 4.5)
    }
}

pub fn palette(cx: &App) -> Palette {
    let theme = cx.try_global::<OrynTheme>();
    let tray = theme
        .map(|t| TRAYS[t.tray % TRAYS.len()])
        .unwrap_or(TRAYS[0]);
    let s = if theme.map(OrynTheme::dark).unwrap_or(true) {
        DARK
    } else {
        LIGHT
    };
    palette_of(&s, tray)
}

fn palette_of(s: &Scheme, tray: Tray) -> Palette {
    let accent = hex(tray.accent);
    Palette {
        dark: s.dark,
        surfaces: surfaces_of(s),
        bg: hex(s.bg),
        card: hex(s.card),
        divider: ink(s.dark, 0.06),
        card_border: ink(s.dark, 0.07),
        control: ink(s.dark, 0.05),
        control_border: ink(s.dark, 0.08),
        text: hex(s.text),
        text_strong: hex(s.text_strong),
        text_secondary: hex(s.text_secondary),
        text_sidebar: hex(s.text_sidebar),
        text_crumb: hex(s.text_crumb),
        text_muted: hex(s.text_muted),
        text_dim: hex(s.text_dim),
        text_faint: hex(s.text_faint),
        accent,
        accent_hover: hex(tray.accent_hover),
        accent_text: hex(accent_text_for(tray.accent, s)),
        on_accent: hex(on_accent_for(tray.accent)),
        on_accent_hover: hex(on_accent_for(tray.accent_hover)),
        accent_soft: with_alpha(accent, 0.22),
        terminal_bg: hex(s.terminal_bg),
        icon_dim: hex(s.icon_dim),
        icon_soft: hex(s.icon_soft),
        icon_title: hex(s.icon_title),
        tab_inactive: hex(s.tab_inactive),
        tooltip_bg: hex(s.tooltip_bg),
        quick_panel: hex(s.quick_panel),
        panel: hex(s.panel),
        sheet_panel: hex(s.sheet_panel),
    }
}

pub fn ui_font() -> SharedString {
    if cfg!(target_os = "macos") {
        ".SystemUIFont".into()
    } else if cfg!(target_os = "windows") {
        "Segoe UI".into()
    } else {
        "Inter".into()
    }
}

pub fn mono_font() -> SharedString {
    if cfg!(target_os = "macos") {
        "Menlo".into()
    } else if cfg!(target_os = "windows") {
        "Consolas".into()
    } else {
        "JetBrains Mono".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn under(base: u32, shade: f32) -> u32 {
        mix(base, 0x000000, shade)
    }

    fn light_overlays() -> Vec<(&'static str, u32)> {
        vec![
            (
                "code span on the quick panel",
                under(LIGHT.quick_panel, 0.08),
            ),
            ("code span on the card", under(LIGHT.card, 0.08)),
            ("menu row on the menu panel", under(LIGHT.panel, 0.08)),
            ("batch preview", under(LIGHT.card, 0.15)),
            (
                "batch preview odd row",
                under(under(LIGHT.card, 0.15), 0.025),
            ),
        ]
    }

    #[test]
    fn red_and_coral_text_reads_on_every_light_overlay() {
        for tray in TRAYS {
            let p = palette_of(&LIGHT, tray);
            for (name, surface) in light_overlays() {
                for text in [0xff8170, 0xff6961] {
                    let colour: Rgba = p.tone(text).into();
                    let v = (((colour.r * 255.0).round() as u32) << 16)
                        | (((colour.g * 255.0).round() as u32) << 8)
                        | (colour.b * 255.0).round() as u32;
                    let ratio = contrast(v, surface);
                    assert!(ratio >= 4.5, "{text:06x} on {name} is {ratio:.2}");
                }
            }
        }
    }

    #[test]
    fn dark_tone_returns_the_colour_it_was_given() {
        let p = palette_of(&DARK, TRAYS[0]);
        assert_eq!(p.tone(0xff6961), hex(0xff6961));
    }

    const SCHEMES: [&Scheme; 2] = [&DARK, &LIGHT];

    fn light_surfaces() -> [u32; 2] {
        [LIGHT.bg, LIGHT.card]
    }

    #[test]
    fn the_main_text_reads_on_the_background_and_the_card_in_both_themes() {
        for s in SCHEMES {
            for text in [s.text, s.text_secondary, s.text_muted] {
                for surface in [s.bg, s.card] {
                    let ratio = contrast(text, surface);
                    assert!(ratio >= 4.5, "{text:06x} on {surface:06x} is {ratio:.2}");
                }
            }
        }
    }

    #[test]
    fn the_light_icons_and_tabs_read_on_the_background_and_the_card() {
        for text in [
            LIGHT.icon_dim,
            LIGHT.icon_soft,
            LIGHT.icon_title,
            LIGHT.tab_inactive,
        ] {
            for surface in light_surfaces() {
                let ratio = contrast(text, surface);
                assert!(ratio >= 4.5, "{text:06x} on {surface:06x} is {ratio:.2}");
            }
        }
    }

    #[test]
    fn the_dark_scheme_keeps_the_literals_it_had_before_the_palette_was_shared() {
        assert_eq!(DARK.icon_dim, 0x78787c);
        assert_eq!(DARK.icon_soft, 0x9a9aa2);
        assert_eq!(DARK.icon_title, 0xa1a1a6);
        assert_eq!(DARK.tab_inactive, 0xa0a0a5);
        assert_eq!(DARK.tooltip_bg, 0x2c2c30);
        assert_eq!(DARK.quick_panel, 0x1c1c20);
        assert_eq!(DARK.panel, 0x1e1e22);
        assert_eq!(DARK.sheet_panel, 0x1f1f23);
        assert_eq!(DARK.card, 0x242428);
    }

    #[test]
    fn accent_text_reads_on_the_light_background_and_card_for_all_six_accents() {
        for tray in TRAYS {
            let text = accent_text_for(tray.accent, &LIGHT);
            for surface in light_surfaces() {
                let ratio = contrast(text, surface);
                assert!(ratio >= 4.5, "{} on {surface:06x} is {ratio:.2}", tray.name);
            }
        }
    }

    #[test]
    fn accent_text_is_the_accent_itself_in_the_dark_theme() {
        for tray in TRAYS {
            assert_eq!(accent_text_for(tray.accent, &DARK), tray.accent);
        }
    }

    #[test]
    fn the_text_on_each_accent_is_the_higher_contrast_of_white_and_near_black() {
        let expected = [0x1c1c1e; 6];
        for (tray, want) in TRAYS.iter().zip(expected) {
            assert_eq!(on_accent_for(tray.accent), want, "{}", tray.name);
        }
    }

    #[test]
    fn the_ink_is_white_on_dark_and_black_on_light() {
        assert_eq!(ink(true, 0.5), white_alpha(0.5));
        assert_eq!(ink(false, 0.5), black_alpha(0.5));
    }

    #[test]
    fn the_theme_follows_the_choice_and_the_system_only_when_asked() {
        let dark_system = OrynTheme::new(0, ThemeChoice::System, true);
        let light_system = OrynTheme::new(0, ThemeChoice::System, false);
        assert!(dark_system.dark());
        assert!(!light_system.dark());
        assert!(!OrynTheme::new(0, ThemeChoice::Light, true).dark());
        assert!(OrynTheme::new(0, ThemeChoice::Dark, false).dark());
    }

    #[test]
    fn both_dark_appearances_count_as_dark() {
        assert!(is_dark_appearance(WindowAppearance::Dark));
        assert!(is_dark_appearance(WindowAppearance::VibrantDark));
        assert!(!is_dark_appearance(WindowAppearance::Light));
        assert!(!is_dark_appearance(WindowAppearance::VibrantLight));
    }
}
