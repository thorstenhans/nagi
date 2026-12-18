//! The status bar.

use gpui::{Context, MouseButton, Window, div, prelude::*, px, rgb, svg};

use super::DocumentWindow;
use crate::document::words;
use crate::storage::settings::Settings;
use crate::theme;
use crate::ui::prefs::Prefs;

fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Which spelling is being checked, briefly.
fn spelling_label(settings: &Settings) -> &str {
    match settings.spelling_language.as_str() {
        _ if !settings.spelling => "spelling off",
        "auto" => "auto",
        "en" => "en",
        "de" => "de",
        other => other,
    }
}

fn summary(count: usize) -> String {
    let noun = if count == 1 { "word" } else { "words" };
    format!(
        "{} {noun} · {} min read",
        grouped(count),
        words::reading_minutes(count)
    )
}

impl DocumentWindow {
    pub(super) fn status_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let button = |id: &'static str, icon: &'static str, bright: bool| {
            div()
                .id(id)
                .p_1()
                .cursor_pointer()
                .opacity(if bright { 0.9 } else { 0.55 })
                .hover(|s| s.opacity(1.))
                .child(svg().path(icon).size(px(15.)).text_color(rgb(if bright {
                    theme::TEXT
                } else {
                    theme::BAR
                })))
        };
        // A named file that is not being saved by itself says so.
        let manual = self.document.path().is_some() && !self.document.can_autosave();
        let _ = window;
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(px(32.))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .text_size(px(11.))
            .font_family(theme::FONT_FAMILY)
            .text_color(rgb(theme::BAR))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .occlude()
                    .child(
                        button("save", "icons/save.svg", self.is_dirty(cx)).on_click(
                            cx.listener(|this, _, window, cx| this.save_command(window, cx)),
                        ),
                    )
                    .child(
                        button("open", "icons/open.svg", false)
                            .on_click(cx.listener(|this, _, window, cx| this.open(window, cx))),
                    )
                    .child(button("font", "icons/font.svg", false).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.toggle_fonts(window, cx)),
                    ))
                    .child(
                        button("preview", "icons/preview.svg", self.preview.is_some()).on_click(
                            cx.listener(|this, _, window, cx| this.toggle_preview(window, cx)),
                        ),
                    )
                    .when_some(self.notice.clone(), |bar, notice| {
                        bar.child(div().opacity(0.8).child(notice))
                    })
                    .when(manual, |bar| {
                        bar.child(div().opacity(0.6).child("auto-save off until you save"))
                    }),
            )
            .child(div().opacity(0.75).child(format!(
                "{} · {}",
                spelling_label(&cx.global::<Prefs>().0),
                summary(self.words)
            )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_like_a_sentence() {
        assert_eq!(summary(0), "0 words · 0 min read");
        assert_eq!(summary(1), "1 word · 1 min read");
        assert_eq!(summary(1248), "1,248 words · 6 min read");
        assert_eq!(grouped(1_000_000), "1,000,000");
    }
}
