//! A one-line text input, for the find bar and the font list.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId, InspectorElementId,
    KeyBinding, LayoutId, MouseButton, MouseDownEvent, Pixels, Point, ShapedLine, SharedString,
    Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, font,
    point, prelude::*, px, relative, rgb, size,
};

use super::editor::{
    Backspace, Copy, Cut, Delete, DeleteToRowStart, DeleteWordBack, Left, Paste, Redo, Right,
    RowEnd, RowStart, SelectAll, SelectLeft, SelectRight, SelectRowEnd, SelectRowStart, Undo,
};
use crate::document::buffer::Buffer;
use crate::theme;

// Handled by whatever holds the field.
actions!(
    field,
    [Confirm, ConfirmBack, Dismiss, NextField, Above, Below]
);

const CONTEXT: &str = "Field";
const FONT_SIZE: f32 = 15.0;

pub fn bind_keys(cx: &mut App) {
    // The list of spelling corrections is steered with the same actions.
    cx.bind_keys([
        KeyBinding::new("up", Above, Some("Suggestions")),
        KeyBinding::new("down", Below, Some("Suggestions")),
        KeyBinding::new("enter", Confirm, Some("Suggestions")),
        KeyBinding::new("escape", Dismiss, Some("Suggestions")),
    ]);
    macro_rules! bind {
        ($($key:literal => $action:ident),* $(,)?) => {
            cx.bind_keys([$(KeyBinding::new($key, $action, Some(CONTEXT))),*])
        };
    }
    bind!(
        "backspace" => Backspace,
        "delete" => Delete,
        "alt-backspace" => DeleteWordBack,
        "cmd-backspace" => DeleteToRowStart,
        "left" => Left,
        "right" => Right,
        "shift-left" => SelectLeft,
        "shift-right" => SelectRight,
        "cmd-left" => RowStart,
        "cmd-right" => RowEnd,
        "cmd-shift-left" => SelectRowStart,
        "cmd-shift-right" => SelectRowEnd,
        "cmd-a" => SelectAll,
        "cmd-c" => Copy,
        "cmd-x" => Cut,
        "cmd-v" => Paste,
        "cmd-z" => Undo,
        "cmd-shift-z" => Redo,
        "enter" => Confirm,
        "shift-enter" => ConfirmBack,
        "escape" => Dismiss,
        "tab" => NextField,
        "shift-tab" => NextField,
        "up" => Above,
        "down" => Below,
    );
}

pub struct Field {
    buffer: Buffer,
    focus_handle: FocusHandle,
    placeholder: &'static str,
    /// As last painted.
    line: Option<(ShapedLine, Bounds<Pixels>)>,
}

impl Field {
    pub fn new(placeholder: &'static str, cx: &mut Context<Self>) -> Self {
        Self {
            buffer: Buffer::default(),
            focus_handle: cx.focus_handle(),
            placeholder,
            line: None,
        }
    }

    pub fn text(&self) -> String {
        self.buffer.text()
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.buffer.select_all();
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.buffer = Buffer::default();
        cx.notify();
    }

    fn insert(&mut self, text: &str) {
        // There is only the one line.
        let text = text.replace(['\n', '\r'], " ");
        self.buffer.replace(None, &text);
    }

    fn move_to(&mut self, offset: usize, extend: bool, cx: &mut Context<Self>) {
        self.buffer.move_to(offset, extend);
        cx.notify();
    }

    fn step(&mut self, forward: bool, extend: bool, cx: &mut Context<Self>) {
        let selection = self.buffer.selection();
        let offset = match (extend || selection.is_empty(), forward) {
            (true, true) => self.buffer.next(self.buffer.head()),
            (true, false) => self.buffer.previous(self.buffer.head()),
            (false, true) => selection.end,
            (false, false) => selection.start,
        };
        self.move_to(offset, extend, cx);
    }

    fn on_mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        if let Some((line, bounds)) = &self.line {
            let offset = line.closest_index_for_x(e.position.x - bounds.left());
            self.move_to(offset.min(self.buffer.len()), e.modifiers.shift, cx);
        }
    }
}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.buffer.range_from_utf16(&range);
        actual.replace(self.buffer.range_to_utf16(&range));
        Some(self.buffer.slice(range))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.buffer.range_to_utf16(&self.buffer.selection()),
            reversed: self.buffer.is_reversed(),
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.buffer.range_from_utf16(&range);
        self.buffer.select(range.start, range.end);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.buffer.offset_to_utf16(self.buffer.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.buffer.marked()?;
        Some(self.buffer.range_to_utf16(&marked))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.buffer.unmark();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|r| self.buffer.range_from_utf16(&r));
        self.buffer.replace(range, &text.replace('\n', " "));
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|r| self.buffer.range_from_utf16(&r));
        self.buffer.replace_and_mark(range, text, selected);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.buffer.range_from_utf16(&range);
        let (line, bounds) = self.line.as_ref()?;
        Some(Bounds::new(
            bounds.origin + point(line.x_for_index(range.start), px(0.)),
            size(px(1.), bounds.size.height),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (line, bounds) = self.line.as_ref()?;
        let offset = line.closest_index_for_x(position.x - bounds.left());
        Some(self.buffer.offset_to_utf16(offset.min(self.buffer.len())))
    }
}

struct FieldElement(Entity<Field>);

impl Element for FieldElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<ShapedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<ShapedLine> {
        let field = self.0.read(cx);
        let (text, color) = if field.buffer.is_empty() {
            (field.placeholder.to_owned(), theme::MUTED)
        } else {
            (field.buffer.text(), theme::TEXT)
        };
        let run = |len: usize, composing: bool| TextRun {
            len,
            font: font(theme::FONT_FAMILY),
            color: rgb(color).into(),
            background_color: None,
            underline: composing.then(|| UnderlineStyle {
                thickness: px(1.),
                color: None,
                wavy: false,
            }),
            strikethrough: None,
        };
        let marked = field.buffer.marked().unwrap_or(0..0);
        let runs = [
            run(marked.start, false),
            run(marked.len(), true),
            run(text.len() - marked.end, false),
        ];
        let runs: Vec<TextRun> = runs.into_iter().filter(|r| r.len > 0).collect();
        Some(
            window
                .text_system()
                .shape_line(SharedString::from(text), px(FONT_SIZE), &runs, None),
        )
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        line: &mut Option<ShapedLine>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(line) = line.take() else { return };
        let field = self.0.read(cx);
        let focus = field.focus_handle.clone();
        let selection = field.buffer.selection();
        let head = field.buffer.head();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let x = |offset| bounds.left() + line.x_for_index(offset);
        if !selection.is_empty() {
            window.paint_quad(fill(
                Bounds::from_corners(
                    point(x(selection.start), bounds.top()),
                    point(x(selection.end), bounds.bottom()),
                ),
                rgb(theme::SELECTION),
            ));
        }
        if let Err(error) = line.paint(
            bounds.origin,
            bounds.size.height,
            TextAlign::Left,
            None,
            window,
            cx,
        ) {
            eprintln!("nagi: could not paint a field: {error}");
        }
        if focus.is_focused(window) {
            window.paint_quad(fill(
                Bounds::new(
                    point(x(head), bounds.top()),
                    size(px(1.), bounds.size.height),
                ),
                rgb(theme::TEXT),
            ));
        }
        self.0.update(cx, |f, _| f.line = Some((line, bounds)));
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(22.))
            .w_full()
            .overflow_hidden()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|this, _: &Backspace, _, cx| {
                this.buffer.delete_backward();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Delete, _, cx| {
                this.buffer.delete_forward();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &DeleteWordBack, _, cx| {
                let target = this.buffer.previous_word(this.buffer.head());
                this.buffer.delete_to(target);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &DeleteToRowStart, _, cx| {
                this.buffer.delete_to(0);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Left, _, cx| this.step(false, false, cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.step(true, false, cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.step(false, true, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.step(true, true, cx)))
            .on_action(cx.listener(|this, _: &RowStart, _, cx| this.move_to(0, false, cx)))
            .on_action(
                cx.listener(|this, _: &RowEnd, _, cx| this.move_to(this.buffer.len(), false, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectRowStart, _, cx| this.move_to(0, true, cx)))
            .on_action(cx.listener(|this, _: &SelectRowEnd, _, cx| {
                this.move_to(this.buffer.len(), true, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                let text = this.buffer.slice(this.buffer.selection());
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }))
            .on_action(cx.listener(|this, _: &Cut, _, cx| {
                let text = this.buffer.slice(this.buffer.selection());
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    this.buffer.replace(None, "");
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    this.insert(&text);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &Undo, _, cx| {
                this.buffer.undo();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Redo, _, cx| {
                this.buffer.redo();
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .child(FieldElement(cx.entity()))
    }
}
