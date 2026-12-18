//! Misspellings on screen, and the list of corrections.

use std::collections::HashMap;
use std::ops::Range;

use gpui::{Context, MouseButton, Pixels, Point, Window, div, point, prelude::*, px, rgb};

use super::layout::Frame;
use super::rows::Affinity;
use super::{Editor, edit};
use crate::document::spelling::prose;
use crate::platform::spelling;
use crate::theme;
use crate::ui::field::{Above, Below, Confirm, Dismiss};
use crate::ui::prefs::Prefs;

/// Checked lines are remembered up to this many, then forgotten together.
const REMEMBERED: usize = 4000;
const GUESSES: usize = 6;

#[derive(Default)]
pub(super) struct Spelling {
    /// Misspelled ranges within a line, by language and the line's prose.
    seen: HashMap<(String, String), Vec<Range<usize>>>,
    /// The last thing done was typing, so the word at the caret may be
    /// unfinished.
    pub typing: bool,
    pub list: Option<Suggestions>,
}

/// The corrections offered for one word.
pub(super) struct Suggestions {
    range: Range<usize>,
    word: String,
    guesses: Vec<String>,
    at: usize,
    /// Under the word, in window coordinates.
    anchor: Point<Pixels>,
}

impl Spelling {
    fn line(&mut self, text: &str, language: &str) -> Vec<Range<usize>> {
        let key = (language.to_owned(), prose(text));
        if let Some(found) = self.seen.get(&key) {
            return found.clone();
        }
        let found = spelling::misspelled(&key.1, language);
        if self.seen.len() >= REMEMBERED {
            self.seen.clear();
        }
        self.seen.insert(key, found.clone());
        found
    }
}

impl Editor {
    /// The misspelled words of line `index`, as document ranges.
    fn misspelled_on(&mut self, index: usize, language: &str) -> Vec<Range<usize>> {
        let (start, text) = self.buffer.line(index);
        // Code is not prose.
        if edit::inside_fence(&self.buffer, start)
            || crate::document::markdown::opening_fence(&text).is_some()
        {
            return Vec::new();
        }
        self.spelling
            .line(&text, language)
            .into_iter()
            .map(|r| start + r.start..start + r.end)
            .collect()
    }

    /// What to underline among the lines of `frame`.
    pub(super) fn visible_misspellings(
        &mut self,
        frame: &Frame,
        language: &str,
    ) -> Vec<Range<usize>> {
        let bright = self.bright(&frame.metrics);
        let caret = self.buffer.head();
        let typing = self.spelling.typing;
        let mut found = Vec::new();
        for (_, line) in &frame.lines {
            // Focus mode leaves dimmed text alone.
            if bright.as_ref().is_none_or(|b| b.contains(&line.index)) {
                found.extend(self.misspelled_on(line.index, language));
            }
        }
        // The word being typed is not wrong yet.
        found.retain(|r| !(typing && r.start <= caret && caret <= r.end));
        found
    }

    fn open_suggestions(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> bool {
        let settings = &cx.global::<Prefs>().0;
        let language = settings.spelling_language.clone();
        let line = self.buffer.line_of(range.start);
        let (start, text) = self.buffer.line(line);
        let mut guesses = spelling::guesses(
            &prose(&text),
            range.start - start..range.end - start,
            &language,
        );
        guesses.truncate(GUESSES);
        let Some(frame) = &self.frame else {
            return false;
        };
        let Some(at) = frame.position(range.start, Affinity::Downstream) else {
            return false;
        };
        let anchor = frame.bounds.origin + at + point(px(0.), frame.metrics.line_height);
        self.spelling.list = Some(Suggestions {
            word: self.buffer.slice(range.clone()),
            range,
            guesses,
            at: 0,
            anchor,
        });
        cx.notify();
        true
    }

    /// Right-click: offers corrections if a misspelled word is there.
    pub(super) fn suggest_at(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = cx.global::<Prefs>().0.clone();
        let Some((offset, _)) = self.hit(position) else {
            return;
        };
        if !settings.spelling {
            return;
        }
        let line = self.buffer.line_of(offset);
        let word = self
            .misspelled_on(line, &settings.spelling_language)
            .into_iter()
            .find(|r| r.start <= offset && offset <= r.end);
        if let Some(word) = word
            && self.open_suggestions(word, cx)
        {
            window.focus(&self.suggest_focus, cx);
        }
    }

    /// From the keyboard: the misspelled word at the caret, else the next one
    /// down the document.
    pub(super) fn suggest_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = cx.global::<Prefs>().0.clone();
        if !settings.spelling {
            return;
        }
        let caret = self.buffer.selection().start;
        let first = self.buffer.line_of(caret);
        let lines = self.buffer.line_count();
        // Once around the document, ending with what is above the caret.
        let found = (0..=lines).find_map(|i| {
            let index = (first + i) % lines;
            self.misspelled_on(index, &settings.spelling_language)
                .into_iter()
                .find(|r| i > 0 || r.end >= caret)
        });
        let Some(range) = found else { return };
        self.buffer.select(range.start, range.end);
        self.spelling.typing = false;
        self.reveal = true;
        // Placed after the next layout has scrolled there.
        let entity = cx.entity();
        window.focus(&self.suggest_focus, cx);
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                entity.update(cx, |this, cx| {
                    if !this.open_suggestions(range, cx) {
                        this.close_suggestions(window, cx);
                    }
                });
            });
        });
        cx.notify();
    }

    pub(super) fn close_suggestions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.spelling.list = None;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// The corrections, then Learn and Ignore.
    fn choose(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = self.spelling.list.take() else {
            return;
        };
        match list.guesses.get(row) {
            Some(guess) => {
                self.buffer.replace(Some(list.range), guess);
                self.edited(window, cx);
                self.spelling.typing = false;
            }
            None => {
                if row == list.guesses.len() {
                    spelling::learn(&list.word);
                } else {
                    spelling::ignore(&list.word);
                }
                self.spelling.seen.clear();
            }
        }
        self.close_suggestions(window, cx);
    }

    fn step_suggestion(&mut self, down: bool, cx: &mut Context<Self>) {
        if let Some(list) = &mut self.spelling.list {
            let rows = list.guesses.len() + 2;
            list.at = (list.at + if down { 1 } else { rows - 1 }) % rows;
            cx.notify();
        }
    }

    pub(super) fn suggestion_list(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let list = self.spelling.list.as_ref()?;
        let width = px(260.);
        let rows: Vec<(String, bool)> = list
            .guesses
            .iter()
            .map(|g| (g.clone(), false))
            .chain([
                (format!("Learn “{}”", list.word), true),
                ("Ignore".to_owned(), true),
            ])
            .collect();
        let height = px(26. * rows.len() as f32 + 8.);
        let size = window.viewport_size();
        let left = list.anchor.x.min(size.width - width - px(8.)).max(px(8.));
        // Above the word where there is no room below.
        let top = if list.anchor.y + height > size.height {
            list.anchor.y - height - px(40.)
        } else {
            list.anchor.y
        };
        let at = list.at;
        Some(
            div()
                .absolute()
                .left(left)
                .top(top)
                .w(width)
                .p_1()
                .rounded(px(8.))
                .bg(rgb(theme::PANEL))
                .text_size(px(14.))
                .text_color(rgb(theme::TEXT))
                .font_family(theme::FONT_FAMILY)
                .occlude()
                .key_context("Suggestions")
                .track_focus(&self.suggest_focus)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(
                    cx.listener(|this, _, window, cx| this.close_suggestions(window, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &Dismiss, window, cx| this.close_suggestions(window, cx)),
                )
                .on_action(cx.listener(|this, _: &Above, _, cx| this.step_suggestion(false, cx)))
                .on_action(cx.listener(|this, _: &Below, _, cx| this.step_suggestion(true, cx)))
                .on_action(cx.listener(move |this, _: &Confirm, window, cx| {
                    let row = this.spelling.list.as_ref().map_or(0, |l| l.at);
                    this.choose(row, window, cx)
                }))
                .children(rows.into_iter().enumerate().map(|(i, (label, extra))| {
                    div()
                        .id(i)
                        .h(px(26.))
                        .px_2()
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .when(extra, |r| r.text_color(rgb(theme::BAR)))
                        .when(i == at, |r| r.bg(rgb(theme::SELECTION)))
                        .hover(|s| s.bg(rgb(theme::SELECTION)))
                        .child(label)
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.choose(i, window, cx)),
                        )
                })),
        )
    }
}
