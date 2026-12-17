//! A window and the file behind it: saving, the questions it asks, and the
//! recovery snapshot.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    App, AppContext, Context, Entity, Focusable, KeyBinding, PathPromptOptions, PromptButton,
    PromptLevel, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowOptions, actions, div, prelude::*, px, size,
};

use super::editor::Editor;
use crate::document::words::suggested_file_name;
use crate::storage::file::{Document, SaveError};
use crate::storage::recovery::{self, Slot, Snapshot};

actions!(nagi, [NewWindow, Open, Save, SaveAs, CloseWindow, Quit]);

const AUTOSAVE_AFTER: Duration = Duration::from_millis(500);
const SNAPSHOT_WITHIN: Duration = Duration::from_millis(750);
const POLL_EVERY: Duration = Duration::from_secs(1);

/// What a new window holds.
#[derive(Default)]
pub struct Contents {
    document: Document,
    text: String,
    /// A recovered draft brings its slot, and counts as unsaved.
    recovered: Option<Slot>,
}

impl Contents {
    /// The file at `path`, or a new one if nothing is there yet.
    pub fn file(path: &Path) -> std::io::Result<Self> {
        match Document::open(path) {
            Ok((document, text)) => Ok(Self {
                document,
                text,
                recovered: None,
            }),
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && path.parent().is_some_and(Path::is_dir) =>
            {
                Ok(Self {
                    document: Document::new_file(path),
                    ..Self::default()
                })
            }
            Err(e) => Err(e),
        }
    }

    pub fn recovered(slot: Slot, snapshot: Snapshot) -> Self {
        Self {
            document: Document::recovered(snapshot.path, snapshot.base),
            text: snapshot.text,
            recovered: Some(slot),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.document.path()
    }
}

pub struct DocumentWindow {
    editor: Entity<Editor>,
    document: Document,
    slot: Option<Slot>,
    /// The editor's revision that matches the file.
    saved: Option<u64>,
    /// The last revision seen, to tell edits from caret moves.
    seen: u64,
    /// A question or file panel is up; nothing is saved meanwhile.
    asking: bool,
    autosave: Option<Task<()>>,
    snapshot: Option<Task<()>>,
    _poll: Task<()>,
    _subscriptions: [Subscription; 2],
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-n", NewWindow, None),
        KeyBinding::new("cmd-o", Open, None),
        KeyBinding::new("cmd-s", Save, None),
        KeyBinding::new("cmd-shift-s", SaveAs, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-q", Quit, None),
    ]);
    cx.on_action(|_: &NewWindow, cx| open_window(Contents::default(), cx));
    cx.on_action(|_: &Quit, cx| cx.defer(quit));
}

fn documents(cx: &App) -> Vec<WindowHandle<DocumentWindow>> {
    cx.windows()
        .into_iter()
        .filter_map(|w| w.downcast::<DocumentWindow>())
        .collect()
}

/// Quits once no window has unsaved work, asking about each in turn.
fn quit(cx: &mut App) {
    for handle in documents(cx) {
        let asked = handle.update(cx, |this, window, cx| {
            let dirty = this.is_dirty(cx);
            if dirty {
                window.activate_window();
                this.ask_to_close(true, window, cx);
            }
            dirty
        });
        if asked.unwrap_or(false) {
            return;
        }
    }
    cx.quit();
}

/// Brings forward the window already showing `path`, if there is one.
fn activate_existing(path: &Path, cx: &mut App) -> bool {
    let same = |other: &Path| {
        other == path
            || matches!((other.canonicalize(), path.canonicalize()), (Ok(a), Ok(b)) if a == b)
    };
    documents(cx).into_iter().any(|handle| {
        handle
            .update(cx, |this, window, _| {
                let found = this.document.path().is_some_and(same);
                if found {
                    window.activate_window();
                }
                found
            })
            .unwrap_or(false)
    })
}

pub fn open_window(contents: Contents, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(1280.), px(820.)), cx)),
        window_min_size: Some(size(px(720.), px(520.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Nagi".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let opening = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| DocumentWindow::new(contents, window, cx));
        window.focus(&view.read(cx).editor.read(cx).focus_handle(cx), cx);
        let close = view.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            close
                .update(cx, |this, cx| this.may_close(window, cx))
                .unwrap_or(true)
        });
        view
    });
    cx.spawn(async move |cx| {
        if let Err(error) = opening.await {
            eprintln!("nagi: could not open a window: {error}");
            cx.update(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            });
        }
    })
    .detach();
}

impl DocumentWindow {
    fn new(contents: Contents, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| Editor::new(&contents.text, cx));
        let edits = cx.observe_in(&editor, window, |this, _, window, cx| {
            this.changed(window, cx)
        });
        // Catches an exit that asks no questions, such as from the Dock.
        let quitting = cx.on_app_quit(|this, cx| {
            this.write_snapshot(cx);
            async {}
        });
        let poll = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL_EVERY).await;
                let alive = this.update_in(cx, |this, window, cx| this.poll(window, cx));
                if alive.is_err() {
                    break;
                }
            }
        });
        // Only a recovered draft starts out unsaved.
        let recovered = contents.recovered.is_some();
        let slot = contents.recovered.or_else(|| {
            let dir = recovery::directory()?;
            Slot::empty(&dir)
                .map_err(|e| eprintln!("nagi: no crash recovery: {e}"))
                .ok()
        });
        let revision = editor.read(cx).revision();
        let mut this = Self {
            editor,
            saved: (!recovered).then_some(revision),
            seen: revision,
            document: contents.document,
            slot,
            asking: false,
            autosave: None,
            snapshot: None,
            _poll: poll,
            _subscriptions: [edits, quitting],
        };
        this.show_state(window, cx);
        this
    }

    fn is_dirty(&self, cx: &App) -> bool {
        let editor = self.editor.read(cx);
        // An untitled page with nothing on it holds no work.
        self.saved != Some(editor.revision())
            && !(self.document.path().is_none() && editor.is_empty())
    }

    /// Title, proxy icon and the dot in the close button.
    fn show_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name();
        window.set_window_title(&name);
        window.set_document_path(self.document.path());
        window.set_window_edited(self.is_dirty(cx));
    }

    fn name(&self) -> String {
        self.document
            .path()
            .and_then(Path::file_name)
            .map_or_else(|| "Untitled".into(), |n| n.to_string_lossy().into_owned())
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let revision = self.editor.read(cx).revision();
        if revision == self.seen {
            return;
        }
        self.seen = revision;
        window.set_window_edited(self.is_dirty(cx));
        self.schedule_snapshot(window, cx);
        self.schedule_autosave(window, cx);
    }

    /// Not put off by further typing, so a long burst is still covered.
    fn schedule_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.snapshot.is_some() {
            return;
        }
        self.snapshot = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SNAPSHOT_WITHIN).await;
            let _ = this.update(cx, |this, cx| {
                this.snapshot = None;
                this.write_snapshot(cx);
            });
        }));
    }

    fn write_snapshot(&mut self, cx: &App) {
        let Some(slot) = &self.slot else { return };
        if !self.is_dirty(cx) {
            slot.clear();
            return;
        }
        let snapshot = Snapshot {
            path: self.document.path().map(Path::to_owned),
            base: self.document.base(),
            text: self.editor.read(cx).text(),
        };
        if let Err(error) = slot.write(&snapshot) {
            eprintln!("nagi: could not write the recovery snapshot: {error}");
        }
    }

    /// Waits for a pause in typing.
    fn schedule_autosave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.autosave = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_AFTER).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.asking && this.document.can_autosave() && this.is_dirty(cx) {
                    this.save(window, cx);
                }
            });
        }));
    }

    /// Records that the file now holds the editor's text.
    fn now_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saved = Some(self.editor.read(cx).revision());
        self.autosave = None;
        if let Some(slot) = &self.slot {
            slot.clear();
        }
        self.show_state(window, cx);
    }

    /// Saves to the document's file. Returns whether it is now saved.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = self.editor.read(cx).text();
        match self.document.save(&text) {
            Ok(()) => {
                self.now_saved(window, cx);
                true
            }
            Err(SaveError::Conflict { deleted }) => {
                self.ask_about_conflict(deleted, window, cx);
                false
            }
            Err(SaveError::Io(error)) => {
                // Said once; auto-save resumes after a save that works.
                self.document.suspend_autosave();
                self.autosave = None;
                self.alert("Could not save.", &error.to_string(), window, cx);
                false
            }
        }
    }

    fn save_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking {
            return;
        }
        if self.document.path().is_some() {
            self.save(window, cx);
        } else {
            self.save_as(None, window, cx);
        }
    }

    /// Asks for a name and saves there. `closing` is whether to close the
    /// window afterwards, and whether that is part of quitting.
    fn save_as(&mut self, closing: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking {
            return;
        }
        self.asking = true;
        let text = self.editor.read(cx).text();
        let directory = self
            .document
            .path()
            .and_then(Path::parent)
            .map(Path::to_owned)
            .unwrap_or_else(default_directory);
        let name = self.document.path().map_or_else(
            || suggested_file_name(text.lines().next().unwrap_or_default()),
            |_| self.name(),
        );
        let chosen = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let path = chosen.await.ok().and_then(Result::ok).flatten();
            let _ = this.update_in(cx, |this, window, cx| {
                this.asking = false;
                let Some(path) = path else { return };
                // What is in the editor now, not when the panel opened.
                let text = this.editor.read(cx).text();
                match this.document.save_as(&path, &text) {
                    Ok(()) => {
                        this.now_saved(window, cx);
                        if let Some(quitting) = closing {
                            this.finish_close(quitting, window, cx);
                        }
                    }
                    Err(error) => {
                        let detail = match error {
                            SaveError::Io(e) => e.to_string(),
                            SaveError::Conflict { .. } => "The file changed.".into(),
                        };
                        this.alert("Could not save.", &detail, window, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking {
            return;
        }
        self.asking = true;
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = chosen
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|paths| paths.into_iter().next());
            let _ = this.update_in(cx, |this, window, cx| {
                this.asking = false;
                if let Some(path) = path {
                    this.open_path(path, window, cx);
                }
            });
        })
        .detach();
    }

    /// Opens into this window if it is blank, else into a new one.
    fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let contents = match Contents::file(&path) {
            Ok(contents) => contents,
            Err(error) => {
                let message = format!("Could not open {}.", path.display());
                self.alert(&message, &error.to_string(), window, cx);
                return;
            }
        };
        let blank = self.document.path().is_none() && self.editor.read(cx).is_empty();
        // Deferred, as looking through the windows includes this one.
        let this = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            if activate_existing(&path, cx) {
                return;
            }
            if !blank {
                open_window(contents, cx);
                return;
            }
            let _ = this.update(cx, |this, cx| {
                this.document = contents.document;
                this.editor.update(cx, |editor, cx| {
                    editor.load(&contents.text, cx);
                });
                this.seen = this.editor.read(cx).revision();
                this.now_saved(window, cx);
            });
        });
    }

    fn alert(&mut self, message: &str, detail: &str, window: &mut Window, cx: &mut Context<Self>) {
        // An answer is all that is wanted.
        drop(window.prompt(PromptLevel::Warning, message, Some(detail), &["OK"], cx));
    }

    fn ask_about_conflict(&mut self, deleted: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking {
            return;
        }
        self.asking = true;
        self.autosave = None;
        let name = self.name();
        let (message, detail, answers) = if deleted {
            (
                format!("“{name}” was deleted or moved."),
                "Keep Mine writes it again when you next save.",
                vec![PromptButton::ok("Keep Mine"), PromptButton::cancel("Later")],
            )
        } else {
            (
                format!("“{name}” was changed by another program."),
                "Reload shows their version; Undo brings yours back. Keep Mine saves over theirs.",
                vec![
                    PromptButton::ok("Keep Mine"),
                    PromptButton::new("Reload"),
                    PromptButton::cancel("Later"),
                ],
            )
        };
        let answer = window.prompt(PromptLevel::Warning, &message, Some(detail), &answers, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await.ok();
            let _ = this.update_in(cx, |this, window, cx| {
                this.asking = false;
                match answer {
                    Some(0) => {
                        this.document.keep_mine();
                        // Ours differs from the file until written.
                        this.saved = None;
                        this.show_state(window, cx);
                        this.schedule_snapshot(window, cx);
                        this.schedule_autosave(window, cx);
                    }
                    Some(1) if !deleted => this.reload(window, cx),
                    _ => this.schedule_snapshot(window, cx),
                }
            });
        })
        .detach();
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.document.path().map(Path::to_owned) else {
            return;
        };
        match Document::open(&path) {
            Ok((document, text)) => {
                self.document = document;
                // An edit like any other, so that Undo gets ours back.
                self.editor
                    .update(cx, |editor, cx| editor.replace_all(&text, cx));
                self.seen = self.editor.read(cx).revision();
                self.now_saved(window, cx);
            }
            Err(error) => self.alert("Could not reload.", &error.to_string(), window, cx),
        }
    }

    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.asking
            && let Some(deleted) = self.document.poll()
        {
            self.ask_about_conflict(deleted, window, cx);
        }
    }

    /// For the close button: true if the window can go now.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.is_dirty(cx) {
            self.ask_to_close(false, window, cx);
            return false;
        }
        if let Some(slot) = &self.slot {
            slot.clear();
        }
        true
    }

    fn close_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close(window, cx) {
            window.remove_window();
        }
    }

    fn ask_to_close(&mut self, quitting: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking {
            return;
        }
        self.asking = true;
        // Nothing is written while the writer decides.
        self.autosave = None;
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Save changes to “{}”?", self.name()),
            Some("Discarded changes cannot be recovered."),
            &[
                PromptButton::ok("Save"),
                PromptButton::cancel("Cancel"),
                PromptButton::new("Discard"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await.ok();
            let _ = this.update_in(cx, |this, window, cx| {
                this.asking = false;
                match answer {
                    Some(0) if this.document.path().is_none() => {
                        this.save_as(Some(quitting), window, cx)
                    }
                    Some(0) => {
                        if this.save(window, cx) {
                            this.finish_close(quitting, window, cx);
                        }
                    }
                    Some(2) => this.finish_close(quitting, window, cx),
                    _ => this.schedule_autosave(window, cx),
                }
            });
        })
        .detach();
    }

    /// The work is saved or given up.
    fn finish_close(&mut self, quitting: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(slot) = self.slot.take() {
            slot.clear();
        }
        self.saved = Some(self.editor.read(cx).revision());
        window.remove_window();
        if quitting {
            cx.defer(quit);
        }
    }
}

fn default_directory() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let documents = home.join("Documents");
    if documents.is_dir() { documents } else { home }
}

impl Render for DocumentWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save_command(window, cx)))
            .on_action(cx.listener(|this, _: &SaveAs, window, cx| this.save_as(None, window, cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| this.open(window, cx)))
            .on_action(
                cx.listener(|this, _: &CloseWindow, window, cx| this.close_command(window, cx)),
            )
            .child(self.editor.clone())
    }
}
