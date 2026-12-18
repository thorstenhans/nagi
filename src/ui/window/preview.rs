//! Preview mode: the document as it reads, in place of the editor.

use gpui::{Context, Focusable, NativeView, Window, div, prelude::*, px, rgb};

use super::{DocumentWindow, ShowPalette, ShowShortcuts, TogglePreview};
use crate::export::html;
use crate::platform::preview::WebPreview;
use crate::theme;
use crate::ui::prefs::{Prefs, ZoomIn, ZoomOut, ZoomReset};

const JADE: &str = include_str!("../../../assets/export/preview-jade.css");

pub(super) struct Preview {
    view: NativeView,
    web: WebPreview,
}

impl DocumentWindow {
    pub(super) fn toggle_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview.take().is_some() {
            self.focus_page(window, cx);
            cx.notify();
            return;
        }
        let Some(web) = WebPreview::new() else { return };
        // SAFETY: the web view is alive and in no view hierarchy, and is kept
        // beside the handle that places it.
        let view = match unsafe { NativeView::new(web.view(), window, cx) } {
            Ok(view) => view,
            Err(error) => {
                self.alert(
                    "Could not show the preview.",
                    &error.to_string(),
                    window,
                    cx,
                );
                return;
            }
        };
        view.set_background(rgb(theme::PAGE), cx);
        // The page sees keys first; these must work regardless.
        view.reserve_action::<TogglePreview>();
        view.reserve_action::<ShowPalette>();
        view.reserve_action::<ShowShortcuts>();
        view.reserve_action::<ZoomIn>();
        view.reserve_action::<ZoomOut>();
        view.reserve_action::<ZoomReset>();
        self.preview = Some(Preview { view, web });
        if self.find.open {
            self.close_find(window, cx);
        }
        self.render_preview(cx);
        self.focus_page(window, cx);
        cx.notify();
    }

    /// Gives the keyboard back to whichever page is showing.
    pub(super) fn focus_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = match &self.preview {
            Some(preview) => preview.view.focus_handle(cx),
            None => self.editor.read(cx).focus_handle(cx),
        };
        window.focus(&handle, cx);
    }

    /// Loads the document as it is now, at the chosen size and width.
    pub(super) fn render_preview(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = &self.preview else { return };
        let settings = &cx.global::<Prefs>().0;
        let sizes = format!(
            "html {{ font-size: {}px; }}\nbody {{ --column: {}ch; }}\n",
            16. * settings.zoom,
            settings.column + 6,
        );
        let css = format!("{}\n{JADE}\n{sizes}", html::GITHUB_LIGHT);
        let folder = self.document.path().and_then(std::path::Path::parent);
        let markdown = self.editor.read(cx).text();
        preview
            .web
            .show(&html::page(&markdown, &self.name(), folder, &css));
    }

    pub(super) fn preview_page(&self, status: bool) -> Option<impl IntoElement + use<>> {
        let preview = self.preview.as_ref()?;
        Some(
            div()
                .absolute()
                // Clear of the window buttons and the status bar.
                .top(px(32.))
                .left_0()
                .right_0()
                .bottom(px(if status { 32. } else { 0. }))
                .flex()
                .flex_col()
                .child(preview.view.clone()),
        )
    }
}
