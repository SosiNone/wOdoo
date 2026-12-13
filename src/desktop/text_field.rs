use super::theme::Theme;
use gpui::{
    Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementInputHandler,
    EntityInputHandler, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point,
    Render, ShapedLine, TextAlign, TextRun, UTF16Selection, Window, canvas, div, fill, point,
    prelude::*, px, size,
};
use std::ops::Range;

/// What a field is for: its element id, key context, accessible label and placeholder.
pub(super) struct FieldSpec {
    pub id: &'static str,
    pub context: &'static str,
    pub label: &'static str,
    pub placeholder: &'static str,
}

/// A single-line text input.
pub(super) struct TextField {
    pub value: String,
    pub focus: FocusHandle,
    spec: FieldSpec,
    anchor: usize,
    cursor: usize,
    marked: Option<Range<usize>>,
    layout: Option<(Bounds<Pixels>, ShapedLine, Pixels)>,
}

impl TextField {
    pub fn new(value: String, spec: FieldSpec, cx: &mut Context<Self>) -> Self {
        let end = value.len();
        Self {
            value,
            focus: cx.focus_handle().tab_stop(true),
            spec,
            anchor: end,
            cursor: end,
            marked: None,
            layout: None,
        }
    }

    /// Replaces the text and puts the cursor at its end with the whole value selected.
    pub fn set_value(&mut self, value: String) {
        self.anchor = 0;
        self.cursor = value.len();
        self.value = value;
        self.marked = None;
        self.layout = None;
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    fn byte_offset(&self, offset: usize) -> usize {
        let mut count = 0;
        for (index, character) in self.value.char_indices() {
            count += character.len_utf16();
            if count > offset {
                return index;
            }
        }
        self.value.len()
    }

    fn utf16(&self, index: usize) -> usize {
        self.value[..index].encode_utf16().count()
    }

    fn bytes_for_utf16(&self, range: Range<usize>) -> Range<usize> {
        let end = self.byte_offset(range.end);
        self.byte_offset(range.start).min(end)..end
    }

    fn replace(&mut self, range: Range<usize>, text: &str) -> Range<usize> {
        let replacement: String = text
            .chars()
            .filter(|character| !character.is_control())
            .take(2048)
            .collect();
        self.value.replace_range(range.clone(), &replacement);
        let end = range.start + replacement.len();
        self.anchor = end;
        self.cursor = end;
        self.marked = None;
        self.layout = None;
        range.start..end
    }

    fn index_at(&self, point: Point<Pixels>) -> Option<usize> {
        let (bounds, line, shift) = self.layout.as_ref()?;
        Some(if self.value.is_empty() {
            0
        } else {
            line.closest_index_for_x(point.x - bounds.left() + *shift)
        })
    }

    fn click(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        if let Some(index) = self.index_at(event.position) {
            self.cursor = index;
            if !event.modifiers.shift {
                self.anchor = index;
            }
            window.notify_text_selection_changed(&self.focus);
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let range = self.selection();
        if stroke.modifiers.control {
            match stroke.key.as_str() {
                "a" => {
                    self.anchor = 0;
                    self.cursor = self.value.len();
                }
                "c" | "x" if !range.is_empty() => {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.value[range.clone()].into(),
                    ));
                    if stroke.key == "x" {
                        self.replace(range, "");
                    }
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.replace(range, text.trim());
                    }
                }
                _ => return,
            }
        } else {
            let previous = self.value[..self.cursor]
                .char_indices()
                .next_back()
                .map_or(0, |(offset, _)| offset);
            let next = self.cursor
                + self.value[self.cursor..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8);
            match stroke.key.as_str() {
                "backspace" | "delete" => {
                    let range = if !range.is_empty() {
                        range
                    } else if stroke.key == "backspace" {
                        previous..self.cursor
                    } else {
                        self.cursor..next
                    };
                    self.replace(range, "");
                }
                "left" | "right" | "home" | "end" => {
                    self.cursor = match stroke.key.as_str() {
                        "left" if !stroke.modifiers.shift && !range.is_empty() => range.start,
                        "right" if !stroke.modifiers.shift && !range.is_empty() => range.end,
                        "left" => previous,
                        "right" => next,
                        "home" => 0,
                        _ => self.value.len(),
                    };
                    if !stroke.modifiers.shift {
                        self.anchor = self.cursor;
                    }
                }
                _ => return, // Printable text goes through the platform input handler.
            }
        }
        window.notify_text_input_changed(&self.focus);
        cx.stop_propagation();
        cx.notify();
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.bytes_for_utf16(range);
        *actual = Some(self.utf16(bytes.start)..self.utf16(bytes.end));
        Some(self.value[bytes].into())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let range = self.selection();
        Some(UTF16Selection {
            range: self.utf16(range.start)..self.utf16(range.end),
            reversed: self.cursor < self.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked
            .as_ref()
            .map(|range| self.utf16(range.start)..self.utf16(range.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.bytes_for_utf16(range))
            .or(self.marked.clone())
            .unwrap_or_else(|| self.selection());
        self.replace(range, text);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.bytes_for_utf16(range))
            .or(self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let marked = self.replace(range, text);
        if let Some(selected) = selected {
            let offset = self.utf16(marked.start);
            let selected = self.bytes_for_utf16(
                offset.saturating_add(selected.start)..offset.saturating_add(selected.end),
            );
            self.anchor = selected.start.min(marked.end);
            self.cursor = selected.end.min(marked.end);
        }
        self.marked = (!marked.is_empty()).then_some(marked);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (_, line, shift) = self.layout.as_ref()?;
        let range = self.bytes_for_utf16(range);
        let start = line.x_for_index(range.start);
        let end = line.x_for_index(range.end);
        Some(Bounds::new(
            point(bounds.left() + start - *shift, bounds.top()),
            size((end - start).max(px(1.)), bounds.size.height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.index_at(point).map(|index| self.utf16(index))
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.value.encode_utf16().count())
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.bytes_for_utf16(range);
        self.anchor = range.start;
        self.cursor = range.end;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.global::<Theme>();
        let field = cx.entity();
        let focus = self.focus.clone();
        let focused = focus.is_focused(window);
        let selection = self.selection();
        let cursor = self.cursor;
        let empty = self.value.is_empty();
        let display: gpui::SharedString = if empty {
            self.spec.placeholder.into()
        } else {
            self.value.clone().into()
        };
        div()
            .id(self.spec.id)
            .key_context(self.spec.context)
            .track_focus(&self.focus)
            .tab_stop(true)
            .role(gpui::Role::TextInput)
            .aria_label(self.spec.label)
            .aria_placeholder(self.spec.placeholder)
            .aria_value(self.value.clone())
            .cursor(CursorStyle::IBeam)
            .w_full()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(if focused {
                theme.border_focused
            } else {
                theme.border
            })
            .bg(theme.canvas)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::click))
            .on_key_down(cx.listener(Self::key))
            .child(
                canvas(
                    move |bounds, window, _| {
                        let run = TextRun {
                            len: display.len(),
                            font: window.text_style().font(),
                            color: if empty {
                                theme.text_placeholder
                            } else {
                                theme.text
                            }
                            .into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window
                            .text_system()
                            .shape_line(display, px(14.), &[run], None);
                        let shift = if focused {
                            (line.x_for_index(cursor) - bounds.size.width + px(4.)).max(px(0.))
                        } else {
                            px(0.)
                        };
                        (line, shift)
                    },
                    move |bounds, (line, shift), window, cx| {
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, field.clone()),
                            cx,
                        );
                        let origin = point(bounds.left() - shift, bounds.top());
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            if focused && !selection.is_empty() {
                                let x = line.x_for_index(selection.start);
                                let end = line.x_for_index(selection.end);
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(origin.x + x, origin.y),
                                        size(end - x, bounds.size.height),
                                    ),
                                    theme.selection,
                                ));
                            }
                            let _ = line.paint(
                                origin,
                                bounds.size.height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                            if focused && selection.is_empty() {
                                let x = origin.x + line.x_for_index(cursor);
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(x, origin.y + px(2.)),
                                        size(px(1.), bounds.size.height - px(4.)),
                                    ),
                                    theme.accent,
                                ));
                            }
                        });
                        field.update(cx, |field, _| field.layout = Some((bounds, line, shift)));
                    },
                )
                .w_full()
                .h(px(20.))
                .overflow_hidden(),
            )
    }
}
