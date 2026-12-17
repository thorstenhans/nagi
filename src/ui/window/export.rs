//! Export as PDF.

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::channel::oneshot;
use gpui::{Context, Window};

use super::{DocumentWindow, default_directory};
use crate::export::html;
use crate::platform::pdf;

/// How long the status bar says that the export worked.
const NOTICE_FOR: Duration = Duration::from_secs(4);
/// WebKit gives no word at all if it wedges.
const GIVE_UP_AFTER: Duration = Duration::from_secs(60);

/// The name a PDF of `document` is offered under.
fn pdf_name(document: Option<&Path>) -> String {
    let stem = document
        .and_then(Path::file_stem)
        .map_or_else(|| "Untitled".into(), |s| s.to_string_lossy());
    format!("{stem}.pdf")
}

impl DocumentWindow {
    pub(super) fn export_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking || self.exporting {
            return;
        }
        self.asking = true;
        let folder = self
            .document
            .path()
            .and_then(Path::parent)
            .map(Path::to_owned);
        let directory = folder.clone().unwrap_or_else(default_directory);
        let name = pdf_name(self.document.path());
        let chosen = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let target = chosen.await.ok().and_then(Result::ok).flatten();
            let _ = this.update_in(cx, |this, window, cx| {
                this.asking = false;
                // The auto-save that may have come due meanwhile.
                this.schedule_autosave(window, cx);
                if let Some(target) = target {
                    this.write_pdf(target, folder, window, cx);
                }
            });
        })
        .detach();
    }

    fn write_pdf(
        &mut self,
        mut target: PathBuf,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Never over the document itself, whatever was typed.
        if !target
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            target.as_mut_os_string().push(".pdf");
        }
        let markdown = self.editor.read(cx).text();
        let page = html::page(
            &markdown,
            &self.name(),
            folder.as_deref(),
            html::GITHUB_LIGHT,
        );
        self.exporting = true;
        self.notice = Some("exporting…".into());
        cx.notify();

        let (sender, finished) = oneshot::channel();
        // Started from a task, as AppKit must not be entered while GPUI is in
        // the middle of an update.
        let written = target.clone();
        cx.spawn_in(window, async move |this, cx| {
            pdf::export(&page, &written, move |result| {
                let _ = sender.send(result);
            });
            let timeout = cx.background_executor().timer(GIVE_UP_AFTER);
            let result = match futures::future::select(finished, timeout).await {
                futures::future::Either::Left((result, _)) => {
                    result.unwrap_or_else(|_| Err("the export was dropped".into()))
                }
                futures::future::Either::Right(_) => Err("the export took too long".into()),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.exporting = false;
                match result {
                    Ok(()) => {
                        let name = target.file_name().unwrap_or_default().to_string_lossy();
                        this.notice = Some(format!("exported {name}"));
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(NOTICE_FOR).await;
                            let _ = this.update(cx, |this, cx| {
                                this.notice = None;
                                cx.notify();
                            });
                        })
                        .detach();
                    }
                    Err(error) => {
                        this.notice = None;
                        this.alert("Could not export the PDF.", &error, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pdf_is_named_after_its_document() {
        assert_eq!(pdf_name(Some(Path::new("/a/notes.v2.md"))), "notes.v2.pdf");
        assert_eq!(pdf_name(None), "Untitled.pdf");
    }
}
