//! The shortcut sheet.

use gpui::{Context, MouseButton, Window, div, prelude::*, px, rgb, rgba};

use super::DocumentWindow;
use crate::theme;
use crate::ui::field::Dismiss;

const SHORTCUTS: [(&str, &str); 33] = [
    ("Save / Save as", "⌘S / ⇧⌘S"),
    ("Command palette", "⇧⌘P"),
    ("Recent files", "⌘P"),
    ("Open link", "⌘-click"),
    ("Open", "⌘O"),
    ("Export as PDF", "⇧⌘E"),
    ("New window", "⌘N"),
    ("Close window / Quit", "⌘W / ⌘Q"),
    ("Undo / Redo", "⌘Z / ⇧⌘Z"),
    ("Find", "⌘F"),
    ("Find and replace", "⌥⌘F"),
    ("Next / previous match", "⌘G / ⇧⌘G"),
    ("Bold / Italic", "⌘B / ⌘I"),
    ("Strikethrough", "⇧⌘X"),
    ("Link", "⌘K"),
    ("Spelling on / off", "⇧⌘;"),
    ("Spelling suggestions", "⌘;"),
    ("Spelling language", "⌥⌘;"),
    ("Line break", "⇧⏎"),
    ("Nest / lift list item", "⇥ / ⇧⇥"),
    ("Zoom in / out", "⌘= / ⌘-"),
    ("Reset zoom", "⌘0"),
    ("Wider / narrower lines", "⌃⌘→ / ⌃⌘←"),
    ("Reset line width", "⌃⌘0"),
    ("Preview", "⇧⌘V"),
    ("Focus mode", "⌘D"),
    ("Typewriter scrolling", "⇧⌘T"),
    ("Status bar", "⌘/"),
    ("Full screen", "⌃⌘F"),
    ("Word left / right", "⌥← / ⌥→"),
    ("Row start / end", "⌘← / ⌘→"),
    ("Document start / end", "⌘↑ / ⌘↓"),
    ("This list", "⇧⌘/"),
];

impl DocumentWindow {
    pub(super) fn show_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.about_open = false;
        self.shortcuts_open = true;
        window.focus(&self.sheet_focus, cx);
        cx.notify();
    }

    fn hide_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shortcuts_open = false;
        self.focus_page(window, cx);
        cx.notify();
    }

    pub(super) fn shortcut_sheet(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x090f0dcc))
            .occlude()
            .key_context("Sheet")
            .track_focus(&self.sheet_focus)
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.hide_shortcuts(window, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.hide_shortcuts(window, cx)),
            )
            .child(
                div()
                    .w(px(440.))
                    .px_6()
                    .py_4()
                    .rounded(px(9.))
                    .bg(rgb(theme::PANEL))
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .font_family(theme::FONT_FAMILY)
                    .children(SHORTCUTS.iter().map(|(what, keys)| {
                        div()
                            .flex()
                            .justify_between()
                            .child(div().text_color(rgb(theme::TEXT)).child(*what))
                            .child(div().text_color(rgb(theme::BAR)).child(*keys))
                    })),
            )
    }
}
