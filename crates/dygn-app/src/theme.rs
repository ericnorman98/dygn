//! Dygn's own look: ink on warm paper, amber for heat and sun, blue-green for cold.

use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
use gpui_kit::{App, Hsla, px, rgb};

#[derive(Clone, Copy)]
pub struct Palette {
    pub paper: Hsla,
    pub surface: Hsla,
    pub sunken: Hsla,
    pub line: Hsla,
    /// The border of a field, which has to be seen by everyone.
    pub field: Hsla,
    pub ink: Hsla,
    pub quiet: Hsla,
    /// The navigation keeps its night colour in both themes.
    pub night: Hsla,
    pub night_raised: Hsla,
    pub on_night: Hsla,
    pub quiet_on_night: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub good: Hsla,
    pub bad: Hsla,
    pub bad_on_night: Hsla,
}

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub fn palette(cx: &App) -> Palette {
    palette_of(cx.theme().is_dark())
}

fn palette_of(is_dark: bool) -> Palette {
    let night = Palette {
        paper: color(0x0014_1926),
        surface: color(0x001B_2233),
        sunken: color(0x0026_2F45),
        line: color(0x0036_4058),
        field: color(0x0076_82A0),
        ink: color(0x00EE_EAE0),
        quiet: color(0x00A3_ABBF),
        night: color(0x000F_1420),
        night_raised: color(0x0024_2D44),
        on_night: color(0x00F1_ECDF),
        quiet_on_night: color(0x0098_A1B8),
        accent: color(0x00F0_A03C),
        accent_soft: color(0x0045_3420),
        good: color(0x006F_C9A0),
        bad: color(0x00F0_8A80),
        bad_on_night: color(0x00F0_8A80),
    };
    if is_dark {
        return night;
    }
    Palette {
        paper: color(0x00F4_F1EA),
        surface: color(0x00FD_FCF9),
        sunken: color(0x00EB_E6DB),
        line: color(0x00DD_D6C7),
        field: color(0x0089_8374),
        ink: color(0x001D_2433),
        quiet: color(0x0062_6777),
        night: color(0x001B_2338),
        night_raised: color(0x002C_3754),
        accent: color(0x00B4_5F0E),
        accent_soft: color(0x00F6_E3CC),
        good: color(0x0024_6E50),
        bad: color(0x00B2_3A32),
        ..night
    }
}

pub fn apply(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
    let p = palette(cx);
    Theme::update(cx, |theme| {
        theme.font_size = px(14.0);
        theme.radius = px(4.0);
        // What lies outside the window must be seen to be there.
        theme.scrollbar_mode = ScrollbarMode::Always;
        let c = &mut theme.colors;
        c.background = p.surface;
        c.foreground = p.ink;
        c.muted = p.sunken;
        c.muted_foreground = p.quiet;
        c.border = p.line;
        c.input = p.field;
        c.primary = p.accent;
        c.primary_foreground = p.surface;
        c.accent = p.accent_soft;
        c.accent_foreground = p.ink;
        c.ring = p.accent;
        c.caret = p.accent;
        c.selection = p.accent_soft;
        c.popover = p.surface;
        c.popover_foreground = p.ink;
        // Lists are only used for the navigation, which is dark in both themes.
        c.list_active = p.night_raised;
        c.list_active_border = p.accent;
        c.list_hover = p.night_raised;
        c.button_primary = p.accent;
        c.button_primary_hover = p.accent.opacity(0.9);
        c.button_primary_active = p.accent.opacity(0.8);
        c.button_primary_foreground = p.surface;
        c.tab_bar_segmented = p.sunken;
        c.tab_active = p.surface;
        c.tab_active_foreground = p.ink;
        c.tab_foreground = p.quiet;
        c.status_bar = p.paper;
        c.status_bar_border = p.line;
        c.title_bar = p.paper;
        c.title_bar_border = p.line;
        c.success = p.good;
        c.danger = p.bad;
    });
}

pub fn toggle(cx: &mut App) {
    let mode = if cx.theme().is_dark() {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    apply(mode, cx);
    cx.refresh_windows();
}

#[cfg(test)]
pub mod tests {
    use gpui_kit::Rgba;

    use super::*;

    pub fn dark() -> Palette {
        palette_of(true)
    }

    /// The contrast between two colours, from 1 to 21 (WCAG 2.2).
    pub fn contrast(a: Hsla, b: Hsla) -> f32 {
        let luminance = |color: Hsla| {
            let Rgba { r, g, b, .. } = color.into();
            let linear = |c: f32| {
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn fields_and_texts_can_be_seen_in_both_themes() {
        for is_dark in [false, true] {
            let p = palette_of(is_dark);
            for page in [p.surface, p.paper] {
                assert!(contrast(p.field, page) >= 3.0, "{is_dark}");
                for text in [p.ink, p.quiet, p.good, p.bad] {
                    assert!(contrast(text, page) >= 4.5, "{is_dark}");
                }
            }
            for text in [p.on_night, p.quiet_on_night] {
                assert!(contrast(text, p.night) >= 4.5, "{is_dark}");
            }
            assert!(contrast(p.bad_on_night, p.night_raised) >= 3.0, "{is_dark}");
        }
    }
}
