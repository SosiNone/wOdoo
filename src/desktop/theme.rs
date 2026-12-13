//! Colours and type for the desktop, modelled on Zed's default dark and light themes.
//! The window follows the Windows light or dark app setting.

use gpui::{App, Global, Rgba, WindowAppearance, rgb, rgba};
use std::borrow::Cow;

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
    pub fn for_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
        }
    }

    fn dark() -> Self {
        Self {
            chrome: rgb(0x171a1e),
            canvas: rgb(0x131519),
            card: rgb(0x1a1d21),
            element: rgb(0x202328),
            element_hover: rgb(0x262a2f),
            element_active: rgb(0x2e3339),
            ghost_hover: rgb(0x262a2f),
            border: rgb(0x30343a),
            border_variant: rgb(0x25292e),
            border_focused: rgb(0x47679e),
            text: rgb(0xdee0e2),
            text_muted: rgb(0xadb1b7),
            text_placeholder: rgb(0x878d96),
            accent: rgb(0x74ade8),
            accent_hover: rgb(0x8fbeef),
            on_accent: rgb(0x0f1a26),
            selection: rgba(0x74ade83d),
            track: rgb(0x25292e),
            close_hover: rgb(0xc42b1c),
            info: Tone {
                fg: rgb(0x74ade8),
                bg: rgba(0x74ade81a),
                border: rgb(0x293b5b),
            },
            success: Tone {
                fg: rgb(0x7bd979),
                bg: rgba(0x74e0721a),
                border: rgb(0x2f482f),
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
            chrome: rgb(0xe7e8e5),
            canvas: rgb(0xf7f7f4),
            card: rgb(0xfcfcf9),
            element: rgb(0xf0f1ee),
            element_hover: rgb(0xe0e4de),
            element_active: rgb(0xd6dcd3),
            ghost_hover: rgb(0xdfe2dd),
            border: rgb(0xced1cb),
            border_variant: rgb(0xdfe1dc),
            border_focused: rgb(0x7d82e8),
            text: rgb(0x242529),
            text_muted: rgb(0x58585a),
            text_placeholder: rgb(0x7e8086),
            accent: rgb(0x5c78e2),
            accent_hover: rgb(0x4a66d4),
            on_accent: rgb(0xffffff),
            selection: rgba(0x5c78e23d),
            track: rgb(0xe7e8e5),
            close_hover: rgb(0xc42b1c),
            info: Tone {
                fg: rgb(0x5c78e2),
                bg: rgb(0xe3e8ec),
                border: rgb(0xcbcdf6),
            },
            success: Tone {
                fg: rgb(0x168c28),
                bg: rgb(0xdfeadb),
                border: rgb(0xc8dcc1),
            },
            warning: Tone {
                fg: rgb(0xa48819),
                bg: rgb(0xfaf2e6),
                border: rgb(0xf4e7d1),
            },
            error: Tone {
                fg: rgb(0xd03a42),
                bg: rgb(0xfbdfd9),
                border: rgb(0xf6c6bd),
            },
        }
    }
}
