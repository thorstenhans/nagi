//! The editor view: key actions, mouse, and the macOS text input protocol.

mod element;
mod layout;
mod rows;

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EntityInputHandler, FocusHandle, Focusable,
    KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    UTF16Selection, Window, actions, div, point, prelude::*, px, rgb, size,
};

use crate::document::buffer::Buffer;
use crate::theme;
use element::EditorElement;
use layout::Layout;
use rows::Affinity;

actions!(
    editor,
    [
        Backspace,
        Delete,
        Newline,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        LineStart,
        LineEnd,
        SelectAll,
        Copy,
        Cut,
        Paste,
    ]
);

const CONTEXT: &str = "Editor";

pub fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("enter", Newline, context),
        KeyBinding::new("shift-enter", Newline, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("shift-up", SelectUp, context),
        KeyBinding::new("shift-down", SelectDown, context),
        KeyBinding::new("cmd-left", LineStart, context),
        KeyBinding::new("cmd-right", LineEnd, context),
        KeyBinding::new("cmd-a", SelectAll, context),
        KeyBinding::new("cmd-c", Copy, context),
        KeyBinding::new("cmd-x", Cut, context),
        KeyBinding::new("cmd-v", Paste, context),
    ]);
}

pub struct Editor {
    buffer: Buffer,
    focus_handle: FocusHandle,
    affinity: Affinity,
    /// Column the caret aims for while moving up and down.
    goal_x: Option<Pixels>,
    selecting: bool,
    layout: Option<Layout>,
}

impl Editor {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            buffer: Buffer::default(),
            focus_handle: cx.focus_handle(),
            affinity: Affinity::default(),
            goal_x: None,
            selecting: false,
            layout: None,
        }
    }

    fn move_to(&mut self, offset: usize, extend: bool, affinity: Affinity, cx: &mut Context<Self>) {
        self.buffer.move_to(offset, extend);
        self.affinity = affinity;
        self.goal_x = None;
        cx.notify();
    }

    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.affinity = Affinity::default();
        self.goal_x = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn horizontal(&mut self, forward: bool, extend: bool, cx: &mut Context<Self>) {
        let selection = self.buffer.selection();
        let offset = match (extend || selection.is_empty(), forward) {
            (true, true) => self.buffer.next(self.buffer.head()),
            (true, false) => self.buffer.previous(self.buffer.head()),
            (false, true) => selection.end,
            (false, false) => selection.start,
        };
        self.move_to(offset, extend, Affinity::default(), cx);
    }

    /// Moves by one visual row, not one logical line.
    fn vertical(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        let Some(layout) = &self.layout else { return };
        let at = layout.position(self.buffer.head(), self.affinity);
        let x = self.goal_x.unwrap_or(at.x);
        let step = if down {
            layout.line_height
        } else {
            -layout.line_height
        };
        let target = at.y + step + layout.line_height / 2.;
        let last = layout.position(self.buffer.len(), Affinity::Downstream).y;
        let (offset, affinity) = if target < px(0.) {
            (0, Affinity::default())
        } else if target > last + layout.line_height {
            (self.buffer.len(), Affinity::default())
        } else {
            layout.hit(point(x, target))
        };
        self.move_to(offset, extend, affinity, cx);
        self.goal_x = Some(x);
    }

    /// Start or end of the visual row holding the caret.
    fn row_edge(&mut self, end: bool, cx: &mut Context<Self>) {
        let Some(layout) = &self.layout else { return };
        let y = layout.position(self.buffer.head(), self.affinity).y;
        let x = if end {
            layout.bounds.size.width * 2.
        } else {
            px(0.)
        };
        let (offset, affinity) = layout.hit(point(x, y + layout.line_height / 2.));
        self.move_to(offset, false, affinity, cx);
    }

    fn hit(&self, position: Point<Pixels>) -> Option<(usize, Affinity)> {
        let layout = self.layout.as_ref()?;
        Some(layout.hit(position - layout.bounds.origin))
    }

    fn on_mouse_down(&mut self, e: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.selecting = true;
        if let Some((offset, affinity)) = self.hit(e.position) {
            self.move_to(offset, e.modifiers.shift, affinity, cx);
        }
    }

    fn on_mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        if let Some((offset, affinity)) = self.hit(e.position) {
            self.move_to(offset, true, affinity, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let selection = self.buffer.selection();
        if !selection.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.buffer.slice(selection)));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.buffer.selection().is_empty() {
            self.copy(&Copy, window, cx);
            self.buffer.replace(None, "");
            self.edited(window, cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.buffer.replace(None, &text);
            self.edited(window, cx);
        }
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.buffer.range_from_utf16(&range_utf16);
        actual_range.replace(self.buffer.range_to_utf16(&range));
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
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.buffer.range_from_utf16(&range_utf16);
        self.buffer.move_to(range.start, false);
        self.buffer.move_to(range.end, true);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.buffer.offset_to_utf16(self.buffer.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.buffer.marked()?;
        Some(self.buffer.range_to_utf16(&marked))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.unmark();
        self.edited(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16.map(|r| self.buffer.range_from_utf16(&r));
        self.buffer.replace(range, text);
        self.edited(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        selected_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16.map(|r| self.buffer.range_from_utf16(&r));
        self.buffer.replace_and_mark(range, text, selected_utf16);
        self.edited(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.buffer.range_from_utf16(&range_utf16);
        let layout = self.layout.as_ref()?;
        let at = layout.position(range.start, Affinity::Downstream);
        Some(Bounds::new(
            layout.bounds.origin + at,
            size(px(1.), layout.line_height),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let range = self.buffer.range_from_utf16(&range_utf16);
        self.layout
            .as_ref()
            .map_or_else(Vec::new, |layout| layout.rects(range))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (offset, _) = self.hit(position)?;
        Some(self.buffer.offset_to_utf16(offset))
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(theme::PAGE))
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|this, _: &Backspace, window, cx| {
                this.buffer.delete_backward();
                this.edited(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Delete, window, cx| {
                this.buffer.delete_forward();
                this.edited(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Newline, window, cx| {
                this.buffer.replace(None, "\n");
                this.edited(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Left, _, cx| this.horizontal(false, false, cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.horizontal(true, false, cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.horizontal(false, true, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.horizontal(true, true, cx)))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.vertical(false, false, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.vertical(true, false, cx)))
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.vertical(false, true, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.vertical(true, true, cx)))
            .on_action(cx.listener(|this, _: &LineStart, _, cx| this.row_edge(false, cx)))
            .on_action(cx.listener(|this, _: &LineEnd, _, cx| this.row_edge(true, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.buffer.select_all();
                cx.notify();
            }))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(EditorElement {
                editor: cx.entity(),
            })
    }
}
