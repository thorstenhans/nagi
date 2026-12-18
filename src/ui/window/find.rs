//! Find and replace.

use std::ops::Range;
use std::time::Duration;

use gpui::{Context, Entity, Focusable, MouseButton, Task, Window, div, prelude::*, px, rgb};

use super::DocumentWindow;
use crate::document::search::Pattern;
use crate::theme;
use crate::ui::field::{Confirm, ConfirmBack, Dismiss, Field, NextField};

/// Typing in the field waits for a pause, as restyling a large document for
/// each letter would stall.
const SEARCH_AFTER: Duration = Duration::from_millis(150);

pub(super) struct Find {
    pub query: Entity<Field>,
    pub replacement: Entity<Field>,
    pub open: bool,
    pub replacing: bool,
    matches: Vec<Range<usize>>,
    current: Option<usize>,
    /// The query last searched for.
    searched: String,
    pending: Option<Task<()>>,
}

impl Find {
    pub fn new(cx: &mut Context<DocumentWindow>) -> Self {
        Self {
            query: cx.new(|cx| Field::new("Find", cx)),
            replacement: cx.new(|cx| Field::new("Replace with", cx)),
            open: false,
            replacing: false,
            matches: Vec::new(),
            current: None,
            searched: String::new(),
            pending: None,
        }
    }
}

impl DocumentWindow {
    pub(super) fn open_find(
        &mut self,
        replacing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Matches are shown in the editor.
        if self.preview.is_some() {
            self.toggle_preview(window, cx);
        }
        self.find.open = true;
        self.find.replacing |= replacing;
        let query = self.find.query.clone();
        window.focus(&query.read(cx).focus_handle(cx), cx);
        query.update(cx, |q, cx| q.select_all(cx));
        self.search(true, cx);
        cx.notify();
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find.open = false;
        self.find.replacing = false;
        self.find.pending = None;
        self.editor.update(cx, |e, cx| e.set_search(None, None, cx));
        self.focus_page(window, cx);
        cx.notify();
    }

    /// The query changed; search once the typing pauses.
    pub(super) fn query_changed(&mut self, cx: &mut Context<Self>) {
        if !self.find.open || self.find.query.read(cx).text() == self.find.searched {
            return;
        }
        self.find.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_AFTER).await;
            let _ = this.update(cx, |this, cx| this.search(true, cx));
        }));
    }

    /// Finds every match. `select` moves to the one at or after the caret;
    /// otherwise the writer's caret is left alone.
    pub(super) fn search(&mut self, select: bool, cx: &mut Context<Self>) {
        self.find.pending = None;
        let query = self.find.query.read(cx).text();
        let from = if select {
            self.editor.read(cx).caret()
        } else {
            self.find
                .current
                .and_then(|i| self.find.matches.get(i))
                .map_or(0, |m| m.start)
        };
        self.find.matches =
            Pattern::new(&query).map_or_else(Vec::new, |p| self.editor.read(cx).matches(&p));
        self.find.searched = query;
        self.find.current = self.match_at_or_after(from);
        self.mark(select, cx);
    }

    fn match_at_or_after(&self, offset: usize) -> Option<usize> {
        let matches = &self.find.matches;
        (!matches.is_empty()).then(|| matches.partition_point(|m| m.start < offset) % matches.len())
    }

    /// Highlights the matches, and selects the current one if `select`.
    fn mark(&mut self, select: bool, cx: &mut Context<Self>) {
        let current = self
            .find
            .current
            .and_then(|i| self.find.matches.get(i))
            .cloned();
        let pattern = Pattern::new(&self.find.searched);
        self.editor.update(cx, |editor, cx| {
            editor.set_search(pattern, current.as_ref().map(|m| m.start), cx);
            if select && let Some(range) = current {
                editor.show(range, cx);
            }
        });
        cx.notify();
    }

    pub(super) fn step_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        if !self.find.open {
            return;
        }
        // A search still waiting lands on its first match, not one past it.
        if self.find.pending.is_some() {
            self.search(true, cx);
            return;
        }
        let count = self.find.matches.len();
        if let Some(i) = self.find.current {
            self.find.current = Some((i + if forward { 1 } else { count - 1 }) % count);
            self.mark(true, cx);
        }
    }

    fn replace_one(&mut self, cx: &mut Context<Self>) {
        if self.find.pending.is_some() {
            self.search(true, cx);
        }
        let Some(range) = self
            .find
            .current
            .and_then(|i| self.find.matches.get(i))
            .cloned()
        else {
            return;
        };
        let text = self.find.replacement.read(cx).text();
        let after = range.start + text.len();
        self.editor
            .update(cx, |e, cx| e.replace_range(range, &text, cx));
        // Carry on past what was written, so a replacement the query also
        // matches is not found again.
        self.search(false, cx);
        self.find.current = self.match_at_or_after(after);
        self.mark(true, cx);
    }

    fn replace_every(&mut self, cx: &mut Context<Self>) {
        self.search(false, cx);
        let matches = self.find.matches.clone();
        let text = self.find.replacement.read(cx).text();
        self.editor
            .update(cx, |e, cx| e.replace_each(&matches, &text, cx));
        self.search(false, cx);
    }

    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.find.matches.len();
        let position = self.find.current.map_or(0, |i| i + 1);
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px_2()
                .cursor_pointer()
                .text_color(rgb(theme::BAR))
                .hover(|s| s.text_color(rgb(theme::TEXT)))
                .child(label)
        };
        div()
            .absolute()
            .top(px(36.))
            .right(px(24.))
            .w(px(460.))
            .px_4()
            .py_2()
            .gap_1()
            .flex()
            .flex_col()
            .rounded(px(9.))
            .bg(rgb(theme::PANEL))
            .text_size(px(14.))
            .text_color(rgb(theme::TEXT))
            .font_family(theme::FONT_FAMILY)
            .occlude()
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.close_find(window, cx)))
            .on_action(cx.listener(|this, _: &Confirm, window, cx| {
                let replacement = this.find.replacement.focus_handle(cx);
                if replacement.is_focused(window) {
                    this.replace_one(cx);
                } else {
                    this.step_match(true, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ConfirmBack, _, cx| this.step_match(false, cx)))
            .on_action(cx.listener(|this, _: &NextField, window, cx| {
                if this.find.replacing {
                    let query = this.find.query.focus_handle(cx);
                    let next = if query.is_focused(window) {
                        this.find.replacement.focus_handle(cx)
                    } else {
                        query
                    };
                    window.focus(&next, cx);
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().child(self.find.query.clone()))
                    .child(format!("{position}/{count}"))
                    .child(
                        button("previous", "↑")
                            .on_click(cx.listener(|this, _, _, cx| this.step_match(false, cx))),
                    )
                    .child(
                        button("next", "↓")
                            .on_click(cx.listener(|this, _, _, cx| this.step_match(true, cx))),
                    )
                    .child(button("close", "✕").on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.close_find(window, cx)),
                    )),
            )
            .when(self.find.replacing, |bar| {
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().flex_1().child(self.find.replacement.clone()))
                        .child(
                            button("one", "Replace")
                                .on_click(cx.listener(|this, _, _, cx| this.replace_one(cx))),
                        )
                        .child(
                            button("all", "All")
                                .on_click(cx.listener(|this, _, _, cx| this.replace_every(cx))),
                        ),
                )
            })
    }
}
