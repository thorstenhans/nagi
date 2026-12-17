//! The editor view: key actions, mouse, and the macOS text input protocol.

mod display;
mod element;
mod layout;
mod rows;
mod scroll;

use std::ops::Range;
use std::time::Duration;

use ropey::Rope;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EntityInputHandler, FocusHandle, Focusable,
    KeyBinding, MouseButton, MouseDownEvent, Pixels, Point, ScrollEvent, Task, UTF16Selection,
    Window, actions, div, point, prelude::*, px, rgb, size,
};

use crate::document::buffer::Buffer;
use crate::document::edit;
use crate::document::focus;
use crate::document::search::Pattern;
use crate::storage::settings::Settings;
use crate::theme;
use crate::ui::prefs::{ZoomIn, ZoomOut};
use element::EditorElement;
use layout::{Frame, Line, Metrics};
use rows::Affinity;
use scroll::{Scroll, View};

/// Space above and below the scrolling text, where omawrite has its footer.
const EDGE: f32 = 32.;
/// How far below the last line the view can scroll.
const BOTTOM_SPACE: f32 = 220.;

actions!(
    editor,
    [
        Backspace,
        Delete,
        DeleteWordBack,
        DeleteWordForward,
        DeleteToRowStart,
        Newline,
        SoftNewline,
        Indent,
        Outdent,
        Bold,
        Italic,
        Strikethrough,
        Link,
        Left,
        Right,
        Up,
        Down,
        WordLeft,
        WordRight,
        RowStart,
        RowEnd,
        DocumentStart,
        DocumentEnd,
        PageUp,
        PageDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectRowStart,
        SelectRowEnd,
        SelectDocumentStart,
        SelectDocumentEnd,
        SelectPageUp,
        SelectPageDown,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Undo,
        Redo,
    ]
);

const CONTEXT: &str = "Editor";

pub fn bind_keys(cx: &mut App) {
    macro_rules! bind {
        ($($key:literal => $action:ident),* $(,)?) => {
            cx.bind_keys([$(KeyBinding::new($key, $action, Some(CONTEXT))),*])
        };
    }
    bind!(
        "backspace" => Backspace,
        "shift-backspace" => Backspace,
        "delete" => Delete,
        "alt-backspace" => DeleteWordBack,
        "alt-delete" => DeleteWordForward,
        "cmd-backspace" => DeleteToRowStart,
        "enter" => Newline,
        "shift-enter" => SoftNewline,
        "tab" => Indent,
        "shift-tab" => Outdent,
        "cmd-b" => Bold,
        "cmd-i" => Italic,
        "cmd-shift-x" => Strikethrough,
        "cmd-k" => Link,
        "left" => Left,
        "right" => Right,
        "up" => Up,
        "down" => Down,
        "alt-left" => WordLeft,
        "alt-right" => WordRight,
        "cmd-left" => RowStart,
        "cmd-right" => RowEnd,
        "home" => RowStart,
        "end" => RowEnd,
        "cmd-up" => DocumentStart,
        "cmd-down" => DocumentEnd,
        "pageup" => PageUp,
        "pagedown" => PageDown,
        "shift-left" => SelectLeft,
        "shift-right" => SelectRight,
        "shift-up" => SelectUp,
        "shift-down" => SelectDown,
        "alt-shift-left" => SelectWordLeft,
        "alt-shift-right" => SelectWordRight,
        "cmd-shift-left" => SelectRowStart,
        "cmd-shift-right" => SelectRowEnd,
        "shift-home" => SelectRowStart,
        "shift-end" => SelectRowEnd,
        "cmd-shift-up" => SelectDocumentStart,
        "cmd-shift-down" => SelectDocumentEnd,
        "shift-pageup" => SelectPageUp,
        "shift-pagedown" => SelectPageDown,
        "cmd-a" => SelectAll,
        "cmd-c" => Copy,
        "cmd-x" => Cut,
        "cmd-v" => Paste,
        "cmd-z" => Undo,
        "cmd-shift-z" => Redo,
    );
}

/// What a mouse drag selects by, and what the first click selected.
enum Drag {
    Characters,
    Words(Range<usize>),
    Paragraphs(Range<usize>),
}

pub struct Editor {
    buffer: Buffer,
    focus_handle: FocusHandle,
    affinity: Affinity,
    /// Column the caret aims for while moving up and down.
    goal_x: Option<Pixels>,
    drag: Option<Drag>,
    /// `None` until the first layout, which starts at the top.
    scroll: Option<Scroll>,
    /// Scroll the caret into view at the next layout.
    reveal: bool,
    frame: Option<Frame>,
    /// What the find bar is looking for, and where its current match starts.
    search: Option<(Pattern, Option<usize>)>,
    /// The scrollbar shows briefly after scrolling.
    bar_until: Option<Task<()>>,
    bar_drag: bool,
    /// Cmd+scroll not yet worth a zoom step.
    zoom_scroll: f32,
    /// Where the mouse went down, until it has moved far enough to be a drag.
    pressed_at: Option<Point<Pixels>>,
}

impl Editor {
    pub fn new(text: &str, cx: &mut Context<Self>) -> Self {
        Self {
            buffer: {
                let mut buffer = Buffer::new(text);
                buffer.move_to(0, false);
                buffer
            },
            focus_handle: cx.focus_handle(),
            affinity: Affinity::default(),
            goal_x: None,
            drag: None,
            scroll: None,
            reveal: false,
            frame: None,
            search: None,
            bar_until: None,
            bar_drag: false,
            zoom_scroll: 0.,
            pressed_at: None,
        }
    }

    pub fn text(&self) -> String {
        self.buffer.text()
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// Changes whenever the text does.
    pub fn revision(&self) -> u64 {
        self.buffer.revision()
    }

    /// Shows another document, with its own undo history.
    pub fn load(&mut self, text: &str, cx: &mut Context<Self>) {
        self.buffer = Buffer::new(text);
        self.buffer.move_to(0, false);
        self.affinity = Affinity::default();
        self.scroll = None;
        cx.notify();
    }

    pub fn replace_all(&mut self, text: &str, cx: &mut Context<Self>) {
        self.buffer.replace_all(text);
        cx.notify();
    }

    /// The lines focus mode leaves bright.
    fn bright(&self, metrics: &Metrics) -> Option<Range<usize>> {
        metrics.focus.then(|| focus::lines(&self.buffer))
    }

    fn shape(&self, metrics: &Metrics, index: usize, window: &Window) -> Line {
        metrics.shape(&self.buffer, index, self.bright(metrics).as_ref(), window)
    }

    /// A copy of the text that is cheap to make and can cross threads.
    pub fn snapshot(&self) -> Rope {
        self.buffer.snapshot()
    }

    pub fn selected_text(&self) -> String {
        self.buffer.slice(self.buffer.selection())
    }

    pub fn caret(&self) -> usize {
        self.buffer.selection().start
    }

    /// Every match in the document, in order.
    pub fn matches(&self, pattern: &Pattern) -> Vec<Range<usize>> {
        (0..self.buffer.line_count())
            .flat_map(|i| {
                let (start, line) = self.buffer.line(i);
                pattern
                    .find(&line)
                    .into_iter()
                    .map(move |m| start + m.start..start + m.end)
            })
            .collect()
    }

    /// Marks the matches of `pattern` on screen.
    pub fn set_search(
        &mut self,
        pattern: Option<Pattern>,
        current: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.search = pattern.map(|p| (p, current));
        cx.notify();
    }

    /// Selects `range` and scrolls to it.
    pub fn show(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.buffer.select(range.start, range.end);
        self.affinity = Affinity::default();
        self.goal_x = None;
        self.reveal = true;
        cx.notify();
    }

    pub fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.buffer.replace(Some(range), text);
        cx.notify();
    }

    /// Replaces them all as one edit. The ranges are in order and apart.
    pub fn replace_each(&mut self, ranges: &[Range<usize>], text: &str, cx: &mut Context<Self>) {
        let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else {
            return;
        };
        let mut new = String::new();
        let mut from = first.start;
        for range in ranges {
            new.push_str(&self.buffer.slice(from..range.start));
            new.push_str(text);
            from = range.end;
        }
        self.buffer.replace(Some(first.start..last.end), &new);
        cx.notify();
    }

    /// The matches on the lines in view, and which of them is current.
    fn visible_matches(&self, frame: &Frame) -> Vec<(Range<usize>, bool)> {
        let Some((pattern, current)) = &self.search else {
            return Vec::new();
        };
        frame
            .lines
            .iter()
            .flat_map(|(_, line)| {
                let (start, text) = self.buffer.line(line.index);
                pattern.find(&text).into_iter().map(move |m| {
                    (
                        start + m.start..start + m.end,
                        *current == Some(start + m.start),
                    )
                })
            })
            .collect()
    }

    /// Where the scrollbar's thumb is, as top and height within the view. It
    /// goes by lines, as the heights of unseen ones are not known.
    fn thumb(&self) -> Option<(Pixels, Pixels)> {
        let frame = self.frame.as_ref()?;
        let scroll = self.scroll?;
        let total = self.buffer.line_count();
        let view = frame.bounds.size.height;
        let seen = frame
            .lines
            .iter()
            .filter(|(top, _)| *top < view && *top >= px(0.))
            .count()
            .max(1);
        if scroll.line == 0 && seen >= total {
            return None;
        }
        let height = (view * (seen as f32 / total as f32)).max(px(30.)).min(view);
        let top = (view - height) * (scroll.line as f32 / (total - seen).max(1) as f32).min(1.);
        Some((top, height))
    }

    fn flash_bar(&mut self, cx: &mut Context<Self>) {
        self.bar_until = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(800))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.bar_until = None;
                cx.notify();
            });
        }));
    }

    fn drag_bar(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(frame) = &self.frame else { return };
        let at = ((y - frame.bounds.top()) / frame.bounds.size.height).clamp(0., 1.);
        let line = (at * (self.buffer.line_count() - 1) as f32).round() as usize;
        self.scroll = Some(Scroll { line, offset: 0. });
        self.flash_bar(cx);
        cx.notify();
    }

    /// Applies pending scrolling and shapes the lines that will be on screen.
    fn lay_out(&mut self, bounds: Bounds<Pixels>, settings: &Settings, window: &Window) {
        let metrics = Metrics::new(bounds.size.width, settings, window);
        let height = (bounds.size.height - px(EDGE * 2.)).max(metrics.line_height);
        let column = Bounds::new(
            point(
                (bounds.left() + (bounds.size.width - metrics.width) / 2.).round(),
                bounds.top() + px(EDGE),
            ),
            size(metrics.width, height),
        );
        let view = self.view(&metrics, bounds.size.height);
        let bright = self.bright(&metrics);
        let shape = |i| metrics.shape(&self.buffer, i, bright.as_ref(), window);
        let mut measure = |i| f32::from(shape(i).height(metrics.line_height));
        let mut scroll = self.scroll.unwrap_or_else(|| Scroll::top(&view));
        if std::mem::take(&mut self.reveal) {
            let index = self.buffer.line_of(self.buffer.head());
            let line = shape(index);
            let (row, _) = line.locate(self.buffer.head(), self.affinity);
            let line_height = f32::from(metrics.line_height);
            scroll.reveal(
                &view,
                index,
                row as f32 * line_height,
                line_height,
                f32::from(metrics.font_size) * 2.,
                &mut measure,
            );
        } else {
            scroll.settle(&view, &mut measure);
        }
        self.scroll = Some(scroll);

        let mut lines: Vec<(Pixels, Line)> = Vec::new();
        let mut top = px(-scroll.offset);
        for index in scroll.line..self.buffer.line_count() {
            if top >= height && !lines.is_empty() {
                break;
            }
            let line = shape(index);
            let next = top + line.height(metrics.line_height);
            lines.push((top, line));
            top = next;
        }
        self.frame = Some(Frame {
            metrics,
            bounds: column,
            lines,
        });
    }

    fn view(&self, metrics: &Metrics, window_height: Pixels) -> View {
        let window_height = f32::from(window_height);
        View {
            lines: self.buffer.line_count(),
            height: (window_height - EDGE * 2.).max(f32::from(metrics.line_height)),
            top_inset: ((window_height * 0.05).max(42.) - EDGE).max(0.),
            bottom_space: BOTTOM_SPACE,
        }
    }

    fn scroll_by(&mut self, delta: Pixels, cx: &mut Context<Self>) {
        if let Some(scroll) = &mut self.scroll {
            scroll.offset += f32::from(delta);
            self.flash_bar(cx);
            cx.notify();
        }
    }

    fn move_to(&mut self, offset: usize, extend: bool, affinity: Affinity, cx: &mut Context<Self>) {
        self.buffer.move_to(offset, extend);
        self.affinity = affinity;
        self.goal_x = None;
        self.reveal = true;
        cx.notify();
    }

    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.affinity = Affinity::default();
        self.goal_x = None;
        self.reveal = true;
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

    fn word(&mut self, forward: bool, extend: bool, cx: &mut Context<Self>) {
        let head = self.buffer.head();
        let offset = if forward {
            self.buffer.next_word(head)
        } else {
            self.buffer.previous_word(head)
        };
        self.move_to(offset, extend, Affinity::default(), cx);
    }

    fn document_edge(&mut self, end: bool, extend: bool, cx: &mut Context<Self>) {
        let offset = if end { self.buffer.len() } else { 0 };
        self.move_to(offset, extend, Affinity::default(), cx);
    }

    /// Moves by visual rows, which may lead through lines that are off screen.
    fn vertical(&mut self, rows: isize, extend: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(frame) = &self.frame else { return };
        let metrics = frame.metrics.clone();
        let mut line = self.shape(&metrics, self.buffer.line_of(self.buffer.head()), window);
        let (mut row, at) = line.locate(self.buffer.head(), self.affinity);
        let x = self.goal_x.unwrap_or(at);

        let mut off_the_end = None;
        for _ in 0..rows.unsigned_abs() {
            if rows > 0 && row + 1 < line.rows.count() {
                row += 1;
            } else if rows < 0 && row > 0 {
                row -= 1;
            } else if rows > 0 && line.index + 1 < self.buffer.line_count() {
                line = self.shape(&metrics, line.index + 1, window);
                row = 0;
            } else if rows < 0 && line.index > 0 {
                line = self.shape(&metrics, line.index - 1, window);
                row = line.rows.count() - 1;
            } else {
                off_the_end = Some(if rows > 0 { self.buffer.len() } else { 0 });
                break;
            }
        }
        let (offset, affinity) = match off_the_end {
            Some(offset) => (offset, Affinity::default()),
            None => line.hit(row, x),
        };
        self.move_to(offset, extend, affinity, cx);
        self.goal_x = Some(x);
    }

    /// A screenful, less two rows of overlap; the view moves with the caret.
    fn page(&mut self, down: bool, extend: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(frame) = &self.frame else { return };
        let line_height = frame.metrics.line_height;
        let rows = ((frame.bounds.size.height / line_height) as isize - 2).max(1);
        let rows = if down { rows } else { -rows };
        self.scroll_by(line_height * rows as f32, cx);
        self.vertical(rows, extend, window, cx);
    }

    /// Start or end of the visual row holding the caret.
    fn row_offset(&self, end: bool, window: &Window) -> Option<(usize, Affinity)> {
        let metrics = &self.frame.as_ref()?.metrics;
        let line = self.shape(metrics, self.buffer.line_of(self.buffer.head()), window);
        let (row, _) = line.locate(self.buffer.head(), self.affinity);
        let local = if end {
            line.rows.end(row)
        } else {
            line.rows.start(row)
        };
        let (local, affinity) = line.rows.place(row, local);
        Some((line.offset(local), affinity))
    }

    fn row_edge(&mut self, end: bool, extend: bool, window: &Window, cx: &mut Context<Self>) {
        if let Some((offset, affinity)) = self.row_offset(end, window) {
            self.move_to(offset, extend, affinity, cx);
        }
    }

    fn delete_to(&mut self, target: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.delete_to(target);
        self.edited(window, cx);
    }

    fn delete_to_row_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((start, _)) = self.row_offset(false, window) else {
            return;
        };
        // At the start of a row already, take the character before it.
        let target = if start == self.buffer.head() {
            self.buffer.previous(start)
        } else {
            start
        };
        self.delete_to(target, window, cx);
    }

    fn hit(&self, position: Point<Pixels>) -> Option<(usize, Affinity)> {
        Some(self.frame.as_ref()?.hit(position))
    }

    fn on_mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        // The strip along the right edge is the scrollbar's.
        if e.position.x > window.viewport_size().width - px(14.) && self.thumb().is_some() {
            self.bar_drag = true;
            self.drag_bar(e.position.y, cx);
            return;
        }
        let Some((offset, affinity)) = self.hit(e.position) else {
            return;
        };
        self.pressed_at = Some(e.position);
        let offset = if e.click_count > 1 {
            self.buffer.head()
        } else {
            offset
        };
        let (drag, selection) = match e.click_count {
            1 => (Drag::Characters, None),
            2 => {
                let word = self.buffer.word_at(offset);
                (Drag::Words(word.clone()), Some(word))
            }
            _ => {
                let paragraph = self.buffer.paragraph_at(offset);
                (Drag::Paragraphs(paragraph.clone()), Some(paragraph))
            }
        };
        self.drag = Some(drag);
        match selection {
            Some(range) => {
                self.buffer.select(range.start, range.end);
                cx.notify();
            }
            None => self.move_to(offset, e.modifiers.shift, affinity, cx),
        }
    }

    fn drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.bar_drag {
            self.drag_bar(position.y, cx);
            return;
        }
        if self.drag.is_none() {
            return;
        }
        if let Some(start) = self.pressed_at {
            let moved = position - start;
            if moved.x.abs() < px(4.) && moved.y.abs() < px(4.) {
                return;
            }
            self.pressed_at = None;
        }
        let (Some(drag), Some(frame)) = (&self.drag, &self.frame) else {
            return;
        };
        // Past the top or bottom edge, the view follows the pointer.
        let past = if position.y < frame.bounds.top() {
            position.y - frame.bounds.top()
        } else {
            (position.y - frame.bounds.bottom()).max(px(0.))
        };
        let (offset, affinity) = frame.hit(position);
        let by = |origin: &Range<usize>, here: Range<usize>| {
            if here.start < origin.start {
                (origin.end, here.start)
            } else {
                (origin.start, here.end.max(origin.end))
            }
        };
        let (anchor, head) = match drag {
            Drag::Characters => {
                self.buffer.move_to(offset, true);
                self.affinity = affinity;
                self.goal_x = None;
                self.scroll_by(past, cx);
                cx.notify();
                return;
            }
            Drag::Words(origin) => by(origin, self.buffer.word_at(offset)),
            Drag::Paragraphs(origin) => by(origin, self.buffer.paragraph_at(offset)),
        };
        self.buffer.select(anchor, head);
        self.scroll_by(past, cx);
        cx.notify();
    }

    fn end_drag(&mut self) {
        self.drag = None;
        self.pressed_at = None;
        self.bar_drag = false;
    }

    fn on_scroll(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(frame) = &self.frame else { return };
        let delta = e.delta.pixel_delta(frame.metrics.line_height);
        if e.modifiers.platform {
            // Cmd+scroll changes the text size, a step at a time.
            if self.zoom_scroll * f32::from(delta.y) < 0. {
                self.zoom_scroll = 0.;
            }
            self.zoom_scroll += f32::from(delta.y) / 50.;
            while self.zoom_scroll >= 1. {
                window.dispatch_action(Box::new(ZoomIn), cx);
                self.zoom_scroll -= 1.;
            }
            while self.zoom_scroll <= -1. {
                window.dispatch_action(Box::new(ZoomOut), cx);
                self.zoom_scroll += 1.;
            }
            return;
        }
        self.scroll_by(-delta.y, cx);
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
            edit::paste(&mut self.buffer, &text);
            self.edited(window, cx);
        }
    }

    /// Runs an editing command and shows its result.
    fn command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Buffer),
    ) {
        run(&mut self.buffer);
        self.edited(window, cx);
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
        self.buffer.select(range.start, range.end);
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
        let frame = self.frame.as_ref()?;
        let at = frame.position(range.start, Affinity::Downstream)?;
        Some(Bounds::new(
            frame.bounds.origin + at,
            size(px(1.), frame.metrics.line_height),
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
        self.frame
            .as_ref()
            .map_or_else(Vec::new, |frame| frame.rects(range))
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
                this.command(window, cx, |buffer| {
                    if !edit::delete_paragraph_break(buffer) {
                        buffer.delete_backward();
                    }
                });
            }))
            .on_action(cx.listener(|this, _: &Delete, window, cx| {
                this.buffer.delete_forward();
                this.edited(window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteWordBack, window, cx| {
                let target = this.buffer.previous_word(this.buffer.head());
                this.delete_to(target, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteWordForward, window, cx| {
                let target = this.buffer.next_word(this.buffer.head());
                this.delete_to(target, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteToRowStart, window, cx| {
                this.delete_to_row_start(window, cx)
            }))
            .on_action(cx.listener(|this, _: &Newline, window, cx| {
                this.command(window, cx, edit::smart_return);
            }))
            .on_action(cx.listener(|this, _: &SoftNewline, window, cx| {
                this.command(window, cx, |buffer| buffer.replace(None, "\n"));
            }))
            .on_action(cx.listener(|this, _: &Indent, window, cx| {
                this.command(window, cx, |buffer| {
                    if !edit::indent_list_items(buffer, false) {
                        buffer.replace(None, "\t");
                    }
                });
            }))
            .on_action(cx.listener(|this, _: &Outdent, window, cx| {
                this.command(window, cx, |buffer| {
                    edit::indent_list_items(buffer, true);
                });
            }))
            .on_action(cx.listener(|this, _: &Bold, window, cx| {
                this.command(window, cx, |buffer| edit::toggle_wrap(buffer, "**"));
            }))
            .on_action(cx.listener(|this, _: &Italic, window, cx| {
                this.command(window, cx, |buffer| edit::toggle_wrap(buffer, "*"));
            }))
            .on_action(cx.listener(|this, _: &Strikethrough, window, cx| {
                this.command(window, cx, |buffer| edit::toggle_wrap(buffer, "~~"));
            }))
            .on_action(cx.listener(|this, _: &Link, window, cx| {
                let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
                this.command(window, cx, |buffer| {
                    edit::insert_link(buffer, clipboard.as_deref().unwrap_or_default());
                });
            }))
            .on_action(cx.listener(|this, _: &Undo, window, cx| {
                this.buffer.undo();
                this.edited(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Redo, window, cx| {
                this.buffer.redo();
                this.edited(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Left, _, cx| this.horizontal(false, false, cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.horizontal(true, false, cx)))
            .on_action(cx.listener(|this, _: &Up, window, cx| this.vertical(-1, false, window, cx)))
            .on_action(
                cx.listener(|this, _: &Down, window, cx| this.vertical(1, false, window, cx)),
            )
            .on_action(cx.listener(|this, _: &WordLeft, _, cx| this.word(false, false, cx)))
            .on_action(cx.listener(|this, _: &WordRight, _, cx| this.word(true, false, cx)))
            .on_action(
                cx.listener(|this, _: &RowStart, window, cx| {
                    this.row_edge(false, false, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &RowEnd, window, cx| this.row_edge(true, false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &DocumentStart, _, cx| this.document_edge(false, false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &DocumentEnd, _, cx| this.document_edge(true, false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PageUp, window, cx| this.page(false, false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PageDown, window, cx| this.page(true, false, window, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.horizontal(false, true, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.horizontal(true, true, cx)))
            .on_action(
                cx.listener(|this, _: &SelectUp, window, cx| this.vertical(-1, true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectDown, window, cx| this.vertical(1, true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectWordLeft, _, cx| this.word(false, true, cx)))
            .on_action(cx.listener(|this, _: &SelectWordRight, _, cx| this.word(true, true, cx)))
            .on_action(cx.listener(|this, _: &SelectRowStart, window, cx| {
                this.row_edge(false, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRowEnd, window, cx| {
                this.row_edge(true, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectDocumentStart, _, cx| {
                this.document_edge(false, true, cx)
            }))
            .on_action(
                cx.listener(|this, _: &SelectDocumentEnd, _, cx| {
                    this.document_edge(true, true, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &SelectPageUp, window, cx| {
                    this.page(false, true, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &SelectPageDown, window, cx| {
                    this.page(true, true, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.buffer.select_all();
                cx.notify();
            }))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(EditorElement {
                editor: cx.entity(),
            })
    }
}
