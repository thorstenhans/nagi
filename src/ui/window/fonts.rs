//! The font list.

use gpui::{
    Context, Entity, Focusable, MouseDownEvent, ScrollStrategy, UniformListScrollHandle, Window,
    div, prelude::*, px, rgb, uniform_list,
};

use super::DocumentWindow;
use crate::theme;
use crate::ui::field::{Above, Below, Confirm, Dismiss, Field};
use crate::ui::prefs::{self, Prefs};

pub(super) struct Fonts {
    pub filter: Entity<Field>,
    pub open: bool,
    all: Vec<String>,
    /// The row the arrow keys are on.
    at: usize,
    scroll: UniformListScrollHandle,
}

impl Fonts {
    pub fn new(cx: &mut Context<DocumentWindow>) -> Self {
        Self {
            filter: cx.new(|cx| Field::new("Font", cx)),
            open: false,
            all: Vec::new(),
            at: 0,
            scroll: UniformListScrollHandle::new(),
        }
    }
}

/// Fonts one could write in: no hidden system faces, symbols or emoji.
fn text_fonts(names: Vec<String>) -> Vec<String> {
    let symbols = [
        "symbol", "emoji", "dingbat", "wingding", "webding", "ornament",
    ];
    let mut fonts: Vec<String> = names
        .into_iter()
        .filter(|name| {
            let lower = name.to_lowercase();
            !name.starts_with('.')
                && name != theme::FONT_FAMILY
                && !symbols.iter().any(|s| lower.contains(s))
        })
        .collect();
    fonts.sort_by_key(|name| name.to_lowercase());
    fonts.dedup();
    // The bundled font, and so the default, leads.
    fonts.insert(0, theme::FONT_FAMILY.to_owned());
    fonts
}

impl DocumentWindow {
    pub(super) fn toggle_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fonts.open {
            self.close_fonts(window, cx);
            return;
        }
        if self.fonts.all.is_empty() {
            self.fonts.all = text_fonts(cx.text_system().all_font_names());
        }
        self.fonts.open = true;
        self.fonts.filter.update(cx, |f, cx| f.clear(cx));
        let current = &cx.global::<Prefs>().0.font;
        self.fonts.at = self
            .fonts
            .all
            .iter()
            .position(|f| f == current)
            .unwrap_or(0);
        self.fonts
            .scroll
            .scroll_to_item(self.fonts.at, ScrollStrategy::Center);
        window.focus(&self.fonts.filter.focus_handle(cx), cx);
        cx.notify();
    }

    fn close_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fonts.open = false;
        window.focus(&self.editor.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    fn filtered_fonts(&self, cx: &Context<Self>) -> Vec<String> {
        let filter = self.fonts.filter.read(cx).text().to_lowercase();
        self.fonts
            .all
            .iter()
            .filter(|name| name.to_lowercase().contains(&filter))
            .cloned()
            .collect()
    }

    fn step_font(&mut self, down: bool, cx: &mut Context<Self>) {
        let count = self.filtered_fonts(cx).len();
        if count > 0 {
            let at = self.fonts.at.min(count - 1);
            self.fonts.at = if down {
                (at + 1).min(count - 1)
            } else {
                at.saturating_sub(1)
            };
            self.fonts
                .scroll
                .scroll_to_item(self.fonts.at, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    /// The filter changed; start again at the top.
    pub(super) fn filter_changed(&mut self, text: String, cx: &mut Context<Self>) {
        if self.fonts.open && !text.is_empty() {
            self.fonts.at = 0;
            self.fonts.scroll.scroll_to_item(0, ScrollStrategy::Top);
            cx.notify();
        }
    }

    fn choose_font(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        prefs::update(cx, |s| s.font = name);
        self.close_fonts(window, cx);
    }

    pub(super) fn font_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let fonts = self.filtered_fonts(cx);
        let count = fonts.len();
        let at = self.fonts.at.min(count.saturating_sub(1));
        let current = cx.global::<Prefs>().0.font.clone();
        let this = cx.entity();
        div()
            .absolute()
            .bottom(px(36.))
            .left(px(12.))
            .w(px(320.))
            .p_2()
            .gap_1()
            .flex()
            .flex_col()
            .rounded(px(9.))
            .bg(rgb(theme::PANEL))
            .text_size(px(14.))
            .text_color(rgb(theme::TEXT))
            .font_family(theme::FONT_FAMILY)
            .occlude()
            .on_mouse_down_out(cx.listener(|this, e: &MouseDownEvent, window, cx| {
                // The status bar is left to its own buttons, or a press on
                // the font button would close the list only to reopen it.
                if e.position.y < window.viewport_size().height - px(32.) {
                    this.close_fonts(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.close_fonts(window, cx)))
            .on_action(cx.listener(|this, _: &Above, _, cx| this.step_font(false, cx)))
            .on_action(cx.listener(|this, _: &Below, _, cx| this.step_font(true, cx)))
            .on_action(cx.listener(move |this, _: &Confirm, window, cx| {
                let fonts = this.filtered_fonts(cx);
                if let Some(name) = fonts.get(this.fonts.at.min(fonts.len().saturating_sub(1))) {
                    this.choose_font(name.clone(), window, cx);
                }
            }))
            .child(self.fonts.filter.clone())
            .child(
                uniform_list("fonts", count, move |range, _, _| {
                    range
                        .map(|i| {
                            let name = fonts[i].clone();
                            let this = this.clone();
                            div()
                                .id(i)
                                .w_full()
                                .px_2()
                                .h(px(26.))
                                .cursor_pointer()
                                .when(i == at, |row| row.bg(rgb(theme::SELECTION)))
                                .when(name == current, |row| row.text_color(rgb(theme::BAR)))
                                .hover(|s| s.bg(rgb(theme::SELECTION)))
                                .child(name.clone())
                                .on_click(move |_, window, cx| {
                                    this.update(cx, |this, cx| {
                                        this.choose_font(name.clone(), window, cx)
                                    })
                                })
                        })
                        .collect()
                })
                .track_scroll(&self.fonts.scroll)
                .h(px(360.)),
            )
    }
}
