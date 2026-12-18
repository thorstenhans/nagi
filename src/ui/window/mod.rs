//! A window and the file behind it: saving, the questions it asks, and the
//! recovery snapshot.

mod about;
mod export;
mod find;
mod fonts;
mod palette;
mod preview;
mod shortcuts;
mod status;

pub use about::ISSUES_URL;

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, KeyBinding,
    PathPromptOptions, PromptButton, PromptLevel, Subscription, Task, TitlebarOptions, Window,
    WindowBounds, WindowHandle, WindowOptions, actions, div, point, prelude::*, px, rgb, size,
};

use super::editor::Editor;
use super::field::Dismiss;
use super::prefs::{self, Prefs};
use crate::document::words;
use crate::document::words::suggested_file_name;
use crate::storage::file::{Document, SaveError};
use crate::storage::recovery::{self, Slot, Snapshot};
use crate::theme;
use find::Find;
use fonts::Fonts;
use palette::{Mode, Palette};
use preview::Preview;

actions!(
    nagi,
    [
        NewWindow,
        Open,
        Save,
        SaveAs,
        CloseWindow,
        Quit,
        ShowFind,
        ShowReplace,
        FindNext,
        FindPrevious,
        ChooseFont,
        ToggleFullScreen,
        ShowShortcuts,
        ShowAbout,
        RequestFeature,
        ExportPdf,
        ShowPalette,
        ShowRecent,
        TogglePreview
    ]
);

const AUTOSAVE_AFTER: Duration = Duration::from_millis(500);
const SNAPSHOT_WITHIN: Duration = Duration::from_millis(750);
const POLL_EVERY: Duration = Duration::from_secs(1);
const COUNT_AFTER: Duration = Duration::from_millis(150);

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
    words: usize,
    counting: Option<Task<()>>,
    find: Find,
    fonts: Fonts,
    palette: Palette,
    preview: Option<Preview>,
    shortcuts_open: bool,
    about_open: bool,
    exporting: bool,
    /// Something to say in the status bar.
    notice: Option<String>,
    sheet_focus: FocusHandle,
    _poll: Task<()>,
    _subscriptions: Vec<Subscription>,
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-n", NewWindow, None),
        KeyBinding::new("cmd-o", Open, None),
        KeyBinding::new("cmd-s", Save, None),
        KeyBinding::new("cmd-shift-s", SaveAs, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-f", ShowFind, None),
        KeyBinding::new("alt-cmd-f", ShowReplace, None),
        KeyBinding::new("cmd-g", FindNext, None),
        KeyBinding::new("cmd-shift-g", FindPrevious, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        KeyBinding::new("cmd-shift-/", ShowShortcuts, None),
        KeyBinding::new("cmd-?", ShowShortcuts, None),
        KeyBinding::new("cmd-shift-e", ExportPdf, None),
        KeyBinding::new("cmd-shift-p", ShowPalette, None),
        KeyBinding::new("cmd-p", ShowRecent, None),
        KeyBinding::new("cmd-shift-v", TogglePreview, None),
        KeyBinding::new("escape", Dismiss, Some("Sheet")),
    ]);
    cx.on_action(|_: &NewWindow, cx| open_window(Contents::default(), cx));
    cx.on_action(|_: &Quit, cx| cx.defer(quit));
    cx.on_action(|_: &RequestFeature, cx| cx.open_url(ISSUES_URL));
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

/// Opens a file asked for from outside, such as by Finder.
pub fn open_file(path: &Path, cx: &mut App) {
    if activate_existing(path, cx) {
        return;
    }
    let contents = match Contents::file(path) {
        Ok(contents) => contents,
        Err(error) => {
            let message = format!("Could not open {}.", path.display());
            if let Some(handle) = documents(cx).first() {
                let _ = handle.update(cx, |this, window, cx| {
                    this.alert(&message, &error.to_string(), window, cx)
                });
            } else {
                eprintln!("nagi: {message} {error}");
            }
            return;
        }
    };
    let blank = documents(cx)
        .into_iter()
        .find(|h| h.read(cx).is_ok_and(|this| this.is_blank(cx)));
    match blank {
        Some(handle) => {
            let _ = handle.update(cx, |this, window, cx| {
                this.adopt(contents, window, cx);
                window.activate_window();
            });
        }
        None => open_window(contents, cx),
    }
}

pub fn open_window(contents: Contents, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(placement(cx)),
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

/// Where the last window was, a little further along for each one already
/// open, or the middle of the screen.
fn placement(cx: &mut App) -> WindowBounds {
    let step = px(24. * documents(cx).len() as f32);
    match cx.global::<Prefs>().0.window {
        Some([x, y, w, h]) if w >= 720. && h >= 520. => WindowBounds::Windowed(Bounds::new(
            point(px(x) + step, px(y) + step),
            size(px(w), px(h)),
        )),
        _ => WindowBounds::centered(None, size(px(1280.), px(820.)), cx),
    }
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
            prefs::save(cx);
            async {}
        });
        let find = Find::new(cx);
        let fonts = Fonts::new(cx);
        let palette = Palette::new(cx);
        let commanded = cx.observe(&palette.query, |this, _, cx| this.command_query_changed(cx));
        let queried = cx.observe(&find.query, |this, _, cx| this.query_changed(cx));
        // Zoom and line width reach the preview too.
        let restyled = cx.observe_global::<Prefs>(|this, cx| this.render_preview(cx));
        let filtered = cx.observe(&fonts.filter, |this, filter, cx| {
            let text = filter.read(cx).text();
            this.filter_changed(text, cx);
        });
        let moved = cx.observe_window_bounds(window, |_, window, cx| {
            if let WindowBounds::Windowed(b) = window.window_bounds() {
                // Kept in memory; written when a window closes or Nagi quits.
                cx.global_mut::<Prefs>().0.window = Some([
                    b.origin.x.into(),
                    b.origin.y.into(),
                    b.size.width.into(),
                    b.size.height.into(),
                ]);
            }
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
            words: 0,
            counting: None,
            find,
            fonts,
            palette,
            preview: None,
            shortcuts_open: false,
            about_open: false,
            exporting: false,
            notice: None,
            sheet_focus: cx.focus_handle(),
            _poll: poll,
            _subscriptions: vec![
                edits, quitting, queried, filtered, commanded, restyled, moved,
            ],
        };
        this.count_words(cx);
        this.show_state(window, cx);
        this.remember_file(cx);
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
        self.render_preview(cx);
        self.schedule_snapshot(window, cx);
        self.schedule_autosave(window, cx);
        self.count_words(cx);
        // Matches follow the text, without taking the writer's caret.
        if self.find.open {
            self.search(false, cx);
        }
        cx.notify();
    }

    /// Counted off the main thread, a moment after the last change.
    fn count_words(&mut self, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).snapshot();
        self.counting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COUNT_AFTER).await;
            let count = cx
                .background_executor()
                .spawn(async move { words::count(text.chars()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.words = count;
                cx.notify();
            });
        }));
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

    /// Lists the file under recent ones, if it is on disk.
    fn remember_file(&self, cx: &mut Context<Self>) {
        let Some(path) = self.document.path().filter(|p| p.is_file()) else {
            return;
        };
        if cx.global::<Prefs>().0.recent.first().map(PathBuf::as_path) != Some(path) {
            let path = path.to_owned();
            // Deferred, as changing a setting redraws every window.
            cx.defer(move |cx| prefs::update(cx, |s| s.remember(&path)));
        }
    }

    /// Records that the file now holds the editor's text.
    fn now_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saved = Some(self.editor.read(cx).revision());
        self.autosave = None;
        if let Some(slot) = &self.slot {
            slot.clear();
        }
        self.show_state(window, cx);
        self.remember_file(cx);
        cx.notify();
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
        let blank = self.is_blank(cx);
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
            let _ = this.update(cx, |this, cx| this.adopt(contents, window, cx));
        });
    }

    /// An untouched, untitled page, which a file may take over.
    fn is_blank(&self, cx: &App) -> bool {
        !self.asking && self.document.path().is_none() && self.editor.read(cx).is_empty()
    }

    fn adopt(&mut self, contents: Contents, window: &mut Window, cx: &mut Context<Self>) {
        self.document = contents.document;
        self.editor.update(cx, |editor, cx| {
            editor.load(&contents.text, cx);
        });
        self.seen = self.editor.read(cx).revision();
        self.now_saved(window, cx);
        self.count_words(cx);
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
                self.count_words(cx);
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
        prefs::save(cx);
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
        prefs::save(cx);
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = cx.global::<Prefs>().0.status_bar;
        div()
            .size_full()
            .relative()
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save_command(window, cx)))
            .on_action(cx.listener(|this, _: &SaveAs, window, cx| this.save_as(None, window, cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| this.open(window, cx)))
            .on_action(
                cx.listener(|this, _: &CloseWindow, window, cx| this.close_command(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowRecent, window, cx| {
                this.toggle_palette(Mode::Recent, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &TogglePreview, window, cx| this.toggle_preview(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowPalette, window, cx| {
                this.toggle_palette(Mode::Commands, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ExportPdf, window, cx| this.export_pdf(window, cx)))
            .on_action(
                cx.listener(|this, _: &ShowFind, window, cx| this.open_find(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowReplace, window, cx| this.open_find(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.step_match(true, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.step_match(false, cx)))
            .on_action(
                cx.listener(|this, _: &ChooseFont, window, cx| this.toggle_fonts(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowShortcuts, window, cx| this.show_shortcuts(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowAbout, window, cx| this.show_about(window, cx)))
            .on_action(cx.listener(|_, _: &ToggleFullScreen, window, _| window.toggle_fullscreen()))
            .when(self.preview.is_none(), |page| {
                page.child(self.editor.clone())
            })
            .when(self.preview.is_some(), |page| page.bg(rgb(theme::PAGE)))
            .children(self.preview_page(status))
            .when(status, |page| page.child(self.status_bar(window, cx)))
            .when(self.find.open, |page| page.child(self.find_bar(cx)))
            .when(self.fonts.open, |page| page.child(self.font_list(cx)))
            .when(self.shortcuts_open, |page| {
                page.child(self.shortcut_sheet(cx))
            })
            .when(self.about_open, |page| page.child(self.about_sheet(cx)))
            .when(self.palette.open, |page| {
                page.child(self.command_palette(cx))
            })
    }
}
