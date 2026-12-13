//! Colours and type for the desktop, modelled on Zed's default dark and light themes.
//! The window follows Windows unless the user picks a theme.

use gpui::{App, Global, Rgba, WindowAppearance, rgb, rgba};
use std::borrow::Cow;
use wodoo::Appearance;

pub(super) const UI_FONT: &str = "IBM Plex Sans";
pub(super) const MONO_FONT: &str = "Lilex";
/// Windows 11 ships this icon font. Zed draws its caption buttons with it too.
pub(super) const ICON_FONT: &str = "Segoe Fluent Icons";

pub(super) mod icon {
    pub const MINIMIZE: &str = "\u{e921}";
    pub const MAXIMIZE: &str = "\u{e922}";
    pub const RESTORE: &str = "\u{e923}";
    pub const CLOSE: &str = "\u{e8bb}";
    pub const SETTINGS: &str = "\u{e713}";
    pub const BACK: &str = "\u{e72b}";
    pub const REFRESH: &str = "\u{e72c}";
    pub const CALENDAR: &str = "\u{e787}";
    pub const CLOCK: &str = "\u{e823}";
    pub const HISTORY: &str = "\u{e81c}";
    pub const USB: &str = "\u{e88e}";
    pub const PC: &str = "\u{e7f4}";
    pub const EDIT: &str = "\u{e70f}";
    pub const START: &str = "\u{e768}";
    pub const SIGN_OUT: &str = "\u{f3b1}";
    pub const OPEN: &str = "\u{e8a7}";
    pub const WARNING: &str = "\u{e7ba}";
    pub const CHECK: &str = "\u{e73e}";
    pub const CLOUD: &str = "\u{e753}";
    pub const APPEARANCE: &str = "\u{e790}";
    pub const INFO: &str = "\u{e946}";
}

pub(super) fn load_fonts(cx: &App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!(
            "../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf"
        )),
        Cow::Borrowed(include_bytes!("../../assets/fonts/lilex/Lilex-Regular.ttf")),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("Could not load the bundled fonts: {error}");
    }
}

/// A tinted status: text or icon colour, a faint fill and a matching border.
#[derive(Clone, Copy)]
pub(super) struct Tone {
    pub fg: Rgba,
    pub bg: Rgba,
    pub border: Rgba,
}

#[derive(Clone, Copy)]
pub(super) struct Theme {
    /// Title bar, status bar and window chrome.
    pub chrome: Rgba,
    /// The main content area.
    pub canvas: Rgba,
    /// Cards that sit on the canvas.
    pub card: Rgba,
    pub element: Rgba,
    pub element_hover: Rgba,
    pub element_active: Rgba,
    pub ghost_hover: Rgba,
    pub border: Rgba,
    pub border_variant: Rgba,
    pub border_focused: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub text_placeholder: Rgba,
    pub accent: Rgba,
    pub accent_hover: Rgba,
    /// Text drawn on an accent fill.
    pub on_accent: Rgba,
    pub selection: Rgba,
    pub track: Rgba,
    pub close_hover: Rgba,
    pub info: Tone,
    pub success: Tone,
    pub warning: Tone,
    pub error: Tone,
}

impl Global for Theme {}

impl Theme {
    pub fn resolve(preference: Appearance, system: WindowAppearance) -> Self {
        match preference {
            Appearance::Light => Self::light(),
            Appearance::Dark => Self::dark(),
            Appearance::System => match system {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
                WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
            },
        }
    }

    fn dark() -> Self {
        Self {
            chrome: rgb(0x191c22),
            canvas: rgb(0x14171c),
            card: rgb(0x1c2027),
            element: rgb(0x242932),
            element_hover: rgb(0x2d333d),
            element_active: rgb(0x363f4d),
            ghost_hover: rgb(0x2d333d),
            border: rgb(0x363d47),
            border_variant: rgb(0x2b313b),
            border_focused: rgb(0x8dbdff),
            text: rgb(0xe6ebf2),
            text_muted: rgb(0xabb5c4),
            text_placeholder: rgb(0x929eae),
            accent: rgb(0x86baff),
            accent_hover: rgb(0x9cc9ff),
            on_accent: rgb(0x0f1a26),
            selection: rgba(0x86baff3d),
            track: rgb(0x3b4656),
            close_hover: rgb(0xc42b1c),
            info: Tone {
                fg: rgb(0x86baff),
                bg: rgba(0x86baff1a),
                border: rgb(0x293b5b),
            },
            success: Tone {
                fg: rgb(0x70d6a5),
                bg: rgba(0x70d6a51a),
                border: rgb(0x295345),
            },
            warning: Tone {
                fg: rgb(0xdec184),
                bg: rgba(0xdec1841a),
                border: rgb(0x5d4c2f),
            },
            error: Tone {
                fg: rgb(0xff928a),
                bg: rgba(0xff928a1f),
                border: rgb(0x4c2b2c),
            },
        }
    }

    fn light() -> Self {
        Self {
            chrome: rgb(0xeff2f6),
            canvas: rgb(0xf6f8fb),
            card: rgb(0xffffff),
            element: rgb(0xf7f9fc),
            element_hover: rgb(0xe7edf5),
            element_active: rgb(0xd9e5f3),
            ghost_hover: rgb(0xe3e9f1),
            border: rgb(0xced6e1),
            border_variant: rgb(0xe0e6ee),
            border_focused: rgb(0x245ec3),
            text: rgb(0x1e2837),
            text_muted: rgb(0x4e6076),
            text_placeholder: rgb(0x637187),
            accent: rgb(0x275dc2),
            accent_hover: rgb(0x194aab),
            on_accent: rgb(0xffffff),
            selection: rgba(0x275dc23d),
            track: rgb(0xd7e0ed),
            close_hover: rgb(0xc42b1c),
            info: Tone {
                fg: rgb(0x275dc2),
                bg: rgb(0xeaf1ff),
                border: rgb(0xc6d9fa),
            },
            success: Tone {
                fg: rgb(0x0b7655),
                bg: rgb(0xe2f6ee),
                border: rgb(0xbde5d4),
            },
            warning: Tone {
                fg: rgb(0x87550a),
                bg: rgb(0xfaf2e6),
                border: rgb(0xebd4ad),
            },
            error: Tone {
                fg: rgb(0xb32c34),
                bg: rgb(0xfbdfd9),
                border: rgb(0xf6c6bd),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_tracks_windows_and_explicit_choices_override_it() {
        for (system, expected) in [
            (WindowAppearance::Light, Theme::light()),
            (WindowAppearance::VibrantDark, Theme::dark()),
        ] {
            assert_eq!(
                Theme::resolve(Appearance::System, system).canvas,
                expected.canvas
            );
            assert_eq!(
                Theme::resolve(Appearance::Dark, system).canvas,
                Theme::dark().canvas
            );
            assert_eq!(
                Theme::resolve(Appearance::Light, system).canvas,
                Theme::light().canvas
            );
        }
    }

    fn luminance(color: Rgba) -> f32 {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    #[test]
    fn body_text_actions_and_statuses_have_readable_contrast() {
        for t in [Theme::light(), Theme::dark()] {
            for (fg, bg) in [
                (t.text, t.card),
                (t.text_muted, t.chrome),
                (t.text_placeholder, t.canvas),
                (t.on_accent, t.accent),
                (t.on_accent, t.accent_hover),
                (t.info.fg, t.canvas.blend(t.info.bg)),
                (t.warning.fg, t.card.blend(t.warning.bg)),
                (t.success.fg, t.card),
                (t.error.fg, t.card),
            ] {
                let a = luminance(fg);
                let b = luminance(bg);
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(ratio >= 4.5, "{fg:?} on {bg:?} has {ratio:.2} contrast");
            }
        }
    }
}
