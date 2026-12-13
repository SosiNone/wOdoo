//! Shared desktop controls and native caption buttons.
use super::{
    Command, Desktop,
    theme::{ICON_FONT, Theme, Tone, UI_FONT, icon},
};
use gpui::{
    Context, Div, FontWeight, Hsla, Render, Role, SharedString, Stateful, Window,
    WindowControlArea, div, prelude::*, px, rgb,
};

struct Tooltip(SharedString);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        card(theme)
            .px_2()
            .py_1()
            .shadow_md()
            .font_family(UI_FONT)
            .text_size(px(12.))
            .text_color(theme.text)
            .child(self.0.clone())
    }
}

pub(super) fn glyph(icon: &'static str, size: f32) -> Div {
    div()
        .flex_none()
        .font_family(ICON_FONT)
        .font_weight(FontWeight::NORMAL)
        .text_size(px(size))
        .line_height(px(size + 2.))
        .child(icon)
}

pub(super) fn row() -> Div {
    div().flex().items_center()
}

pub(super) fn column() -> Div {
    div().flex().flex_col()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// The one action a view is for, on an accent fill.
    Primary,
    Filled,
    /// No fill until hovered, for toolbars and secondary actions.
    Ghost,
}

/// A button. `label` is also its accessible name when only the icon shows.
pub(super) struct Btn {
    id: &'static str,
    label: &'static str,
    command: Command,
    kind: Kind,
    icon: Option<&'static str>,
    hint: Option<&'static str>,
    icon_only: bool,
    disabled: bool,
    selected: bool,
    grow: bool,
    large: bool,
}

impl Btn {
    pub(super) fn new(id: &'static str, label: &'static str, command: Command) -> Self {
        Self {
            id,
            label,
            command,
            kind: Kind::Filled,
            icon: None,
            hint: None,
            icon_only: false,
            disabled: false,
            selected: false,
            grow: false,
            large: false,
        }
    }

    pub(super) fn kind(self, kind: Kind) -> Self {
        Self { kind, ..self }
    }

    pub(super) fn icon(self, glyph: &'static str) -> Self {
        Self {
            icon: Some(glyph),
            ..self
        }
    }

    /// A keyboard shortcut shown after the label.
    pub(super) fn hint(self, hint: &'static str) -> Self {
        Self {
            hint: Some(hint),
            ..self
        }
    }

    pub(super) fn icon_only(self) -> Self {
        Self {
            icon_only: true,
            ..self
        }
    }

    pub(super) fn disabled(self, disabled: bool) -> Self {
        Self { disabled, ..self }
    }

    pub(super) fn selected(self, selected: bool) -> Self {
        Self { selected, ..self }
    }

    pub(super) fn grow(self) -> Self {
        Self { grow: true, ..self }
    }

    pub(super) fn large(self) -> Self {
        Self {
            large: true,
            ..self
        }
    }

    pub(super) fn render(self, theme: &Theme, cx: &mut Context<Desktop>) -> Stateful<Div> {
        let clear = gpui::transparent_black();
        let ghost = self.kind == Kind::Ghost;
        let primary = self.kind == Kind::Primary && !self.disabled;
        let (bg, border, text, hover): (Hsla, Hsla, Hsla, Hsla) = match self.kind {
            _ if self.disabled => (
                if ghost { clear } else { theme.element.into() },
                if ghost {
                    clear
                } else {
                    theme.border_variant.into()
                },
                theme.text_placeholder.into(),
                clear,
            ),
            Kind::Primary => (
                theme.accent.into(),
                theme.accent.into(),
                theme.on_accent.into(),
                theme.accent_hover.into(),
            ),
            Kind::Filled => (
                theme.element.into(),
                theme.border.into(),
                theme.text.into(),
                theme.element_hover.into(),
            ),
            Kind::Ghost => (
                if self.selected {
                    theme.element_active.into()
                } else {
                    clear
                },
                clear,
                theme.text.into(),
                theme.ghost_hover.into(),
            ),
        };
        let focus_border: Hsla = if primary {
            theme.text.into()
        } else {
            theme.border_focused.into()
        };
        let command = self.command;
        let active = if primary {
            theme.accent
        } else {
            theme.element_active
        };
        let label = self.label;
        let hint = self.hint;
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label)
            .when_some(hint, |button, hint| button.aria_keyshortcuts(hint))
            .when(self.icon_only, |button| {
                button.tooltip(move |_, cx| {
                    let text =
                        hint.map_or_else(|| label.to_owned(), |key| format!("{label}   {key}"));
                    cx.new(|_| Tooltip(text.into())).into()
                })
            })
            .flex()
            .flex_none()
            .when(self.grow, |button| button.flex_1())
            .items_center()
            .justify_center()
            .gap(px(6.))
            .h(px(if self.large {
                40.
            } else if ghost {
                28.
            } else {
                34.
            }))
            .when(self.icon_only, |button| button.w(px(30.)))
            .when(!self.icon_only, |button| {
                button.px(px(if ghost { 8. } else { 12. }))
            })
            .rounded(px(6.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(text)
            .text_size(px(if self.large { 14. } else { 13. }))
            .when(primary, |button| button.font_weight(FontWeight::SEMIBOLD))
            .when_some(self.icon, |button, icon| {
                button.child(glyph(icon, if self.large { 15. } else { 13. }))
            })
            .when(!self.icon_only, |button| button.child(self.label))
            .when_some(hint.filter(|_| !self.icon_only), |button, hint| {
                button.child(
                    div()
                        .ml(px(4.))
                        .px(px(5.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(text.opacity(0.28))
                        .text_size(px(11.5))
                        .line_height(px(17.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(text.opacity(0.85))
                        .child(hint),
                )
            })
            .when(!self.disabled, |button| {
                button
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .active(move |style| style.bg(active))
                    .hover(move |style| style.bg(hover))
                    .focus_visible(move |style| style.border_color(focus_border))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.command(command.clone(), window, cx)
                    }))
            })
    }
}

pub(super) fn caption_buttons(maximized: bool, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .h_full()
        .child(caption(
            "minimize",
            icon::MINIMIZE,
            WindowControlArea::Min,
            false,
            theme,
        ))
        .child(caption(
            "maximize",
            if maximized {
                icon::RESTORE
            } else {
                icon::MAXIMIZE
            },
            WindowControlArea::Max,
            false,
            theme,
        ))
        .child(caption(
            "close",
            icon::CLOSE,
            WindowControlArea::Close,
            true,
            theme,
        ))
}

/// A Windows caption button. Windows handles the click through the control area.
fn caption(
    id: &'static str,
    glyph: &'static str,
    area: WindowControlArea,
    close: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let hover = if close {
        theme.close_hover
    } else {
        theme.ghost_hover
    };
    div()
        .id(id)
        .w(px(46.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .font_family(ICON_FONT)
        .text_size(px(10.))
        .text_color(theme.text)
        .window_control_area(area)
        .hover(move |style| {
            let style = style.bg(hover);
            if close {
                style.text_color(rgb(0xffffff))
            } else {
                style
            }
        })
        .child(glyph)
}

/// The app icon (`assets/icon/wodoo.svg`) in the theme's colours: the w inside a ring.
pub(super) fn logo(theme: &Theme) -> Div {
    div()
        .flex_none()
        .size(px(18.))
        .rounded_full()
        .border_2()
        .border_color(theme.accent)
        .bg(theme.card)
        .flex()
        .items_center()
        .justify_center()
        // Lifts the x-height glyph onto the ring's centre.
        .pb(px(2.))
        .text_color(theme.text)
        .text_size(px(10.))
        .line_height(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .child("w")
}

pub(super) fn brand_mark(theme: &Theme) -> Div {
    logo(theme)
        .size(px(46.))
        .border_4()
        .text_size(px(25.))
        .line_height(px(34.))
        .pb(px(5.))
}

pub(super) fn chip(text: &'static str, tone: Tone) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .rounded(px(4.))
        .border_1()
        .border_color(tone.border)
        .bg(tone.bg)
        .text_color(tone.fg)
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

pub(super) fn card(theme: &Theme) -> Div {
    div()
        .bg(theme.card)
        .border_1()
        .border_color(theme.border)
        .rounded(px(10.))
}

pub(super) fn muted(theme: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(theme.text_muted)
        .child(text.into())
}
