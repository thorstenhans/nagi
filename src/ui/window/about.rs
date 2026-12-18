//! The About sheet: what Nagi is, where it comes from, and what it builds on.

use gpui::{Context, MouseButton, Window, div, prelude::*, px, rgb, rgba};

use super::DocumentWindow;
use crate::theme;
use crate::ui::field::Dismiss;

/// Where people go to ask for something.
pub const ISSUES_URL: &str = "https://github.com/thorstenhans/nagi/issues";

const CREDITS: [(&str, &str); 4] = [
    ("Port of", "omawrite by DHH"),
    ("Theme", "Osaka Jade, from Omarchy"),
    ("Font", "IBM Plex Mono (SIL OFL)"),
    ("Built with", "GPUI, from Zed"),
];

impl DocumentWindow {
    pub(super) fn show_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // One thing over the page at a time.
        self.fonts.open = false;
        self.shortcuts_open = false;
        self.about_open = true;
        window.focus(&self.sheet_focus, cx);
        cx.notify();
    }

    fn hide_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.about_open = false;
        self.focus_page(window, cx);
        cx.notify();
    }

    pub(super) fn about_sheet(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.hide_about(window, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.hide_about(window, cx)),
            )
            .child(
                div()
                    .w(px(400.))
                    .px_6()
                    .py_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(9.))
                    .bg(rgb(theme::PANEL))
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .font_family(theme::FONT_FAMILY)
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .child(div().text_size(px(26.)).text_color(rgb(theme::SELECTED_TEXT)).child("凪"))
                            .child(div().text_size(px(18.)).text_color(rgb(theme::TEXT)).child("Nagi"))
                            .child(
                                div()
                                    .text_color(rgb(theme::MUTED))
                                    .child(format!("version {}", env!("CARGO_PKG_VERSION"))),
                            ),
                    )
                    .child(
                        div()
                            .text_color(rgb(theme::TEXT))
                            .child("A calm place to write Markdown, a macOS-native port of the awesome omawrite by DHH."),
                    )
                    .child(div().children(CREDITS.iter().map(|(what, who)| {
                        div()
                            .flex()
                            .justify_between()
                            .child(div().text_color(rgb(theme::BAR)).child(*what))
                            .child(div().text_color(rgb(theme::TEXT)).child(*who))
                    })))
                    .child(
                        div()
                            .text_color(rgb(theme::MUTED))
                            .child("Licenses of everything Nagi builds on are listed in NOTICES.md. Esc closes this."),
                    ),
            )
    }
}
