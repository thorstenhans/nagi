//! The command palette and the list of recent files: type to narrow, arrows to
//! move, Enter to choose.

use std::path::{Path, PathBuf};

use gpui::{
    Action, Context, Entity, Focusable, MouseButton, ScrollStrategy, UniformListScrollHandle,
    Window, div, prelude::*, px, rgb, rgba, uniform_list,
};

use super::{
    ChooseFont, CloseWindow, DocumentWindow, ExportPdf, FindNext, FindPrevious, NewWindow, Open,
    Quit, RequestFeature, Save, SaveAs, ShowAbout, ShowFind, ShowRecent, ShowReplace,
    ShowShortcuts, ToggleFullScreen, TogglePreview,
};
use crate::theme;
use crate::ui::editor::SuggestSpelling;
use crate::ui::editor::{
    Bold, Copy, Cut, Indent, Italic, Link, Outdent, Paste, Redo, SelectAll, Strikethrough, Undo,
};
use crate::ui::field::{Above, Below, Confirm, Dismiss, Field};
use crate::ui::prefs::{
    Narrow, NextSpellingLanguage, Prefs, ResetWidth, SpellAutomatically, SpellInEnglish,
    SpellInGerman, ToggleAutoPair, ToggleFocus, ToggleSpelling, ToggleStatusBar, ToggleTypewriter,
    Widen, ZoomIn, ZoomOut, ZoomReset,
};

struct Command {
    name: &'static str,
    keys: &'static str,
    action: fn() -> Box<dyn Action>,
}

macro_rules! commands {
    ($($name:literal, $keys:literal => $action:ident;)*) => {
        &[$(Command { name: $name, keys: $keys, action: || Box::new($action) }),*]
    };
}

const COMMANDS: &[Command] = commands![
    "File: New Window", "⌘N" => NewWindow;
    "File: Open Recent…", "⌘P" => ShowRecent;
    "File: Open…", "⌘O" => Open;
    "File: Save", "⌘S" => Save;
    "File: Save As…", "⇧⌘S" => SaveAs;
    "File: Export as PDF…", "⇧⌘E" => ExportPdf;
    "File: Close Window", "⌘W" => CloseWindow;
    "File: Quit Nagi", "⌘Q" => Quit;
    "Edit: Undo", "⌘Z" => Undo;
    "Edit: Redo", "⇧⌘Z" => Redo;
    "Edit: Cut", "⌘X" => Cut;
    "Edit: Copy", "⌘C" => Copy;
    "Edit: Paste", "⌘V" => Paste;
    "Edit: Select All", "⌘A" => SelectAll;
    "Edit: Find…", "⌘F" => ShowFind;
    "Edit: Find and Replace…", "⌥⌘F" => ShowReplace;
    "Edit: Find Next", "⌘G" => FindNext;
    "Edit: Find Previous", "⇧⌘G" => FindPrevious;
    "Format: Bold", "⌘B" => Bold;
    "Format: Italic", "⌘I" => Italic;
    "Format: Strikethrough", "⇧⌘X" => Strikethrough;
    "Format: Link", "⌘K" => Link;
    "Format: Indent List Item", "⇥" => Indent;
    "Format: Outdent List Item", "⇧⇥" => Outdent;
    "View: Preview", "⇧⌘V" => TogglePreview;
    "View: Focus Mode", "⌘D" => ToggleFocus;
    "View: Typewriter Scrolling", "⇧⌘T" => ToggleTypewriter;
    "View: Status Bar", "⌘/" => ToggleStatusBar;
    "View: Zoom In", "⌘=" => ZoomIn;
    "View: Zoom Out", "⌘-" => ZoomOut;
    "View: Actual Size", "⌘0" => ZoomReset;
    "View: Wider Lines", "⌃⌘→" => Widen;
    "View: Narrower Lines", "⌃⌘←" => Narrow;
    "View: Default Line Width", "⌃⌘0" => ResetWidth;
    "View: Choose Font…", "" => ChooseFont;
    "View: Full Screen", "⌃⌘F" => ToggleFullScreen;
    "Editing: Auto-close Pairs On/Off", "" => ToggleAutoPair;
    "Spelling: Check Spelling On/Off", "⇧⌘;" => ToggleSpelling;
    "Spelling: Suggestions", "⌘;" => SuggestSpelling;
    "Spelling: Next Language", "⌥⌘;" => NextSpellingLanguage;
    "Spelling: English", "" => SpellInEnglish;
    "Spelling: German", "" => SpellInGerman;
    "Spelling: Detect Language", "" => SpellAutomatically;
    "Help: Keyboard Shortcuts", "⇧⌘/" => ShowShortcuts;
    "Help: About Nagi", "" => ShowAbout;
    "Help: Request Feature…", "" => RequestFeature;
];

/// How well `query` matches `name`, or `None` if it does not. The query's
/// letters must appear in order; those that start a word or follow the one
/// before count for more.
fn score(query: &str, name: &str) -> Option<u32> {
    let name: Vec<char> = name.to_lowercase().chars().collect();
    let query: Vec<char> = query
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let starts_word = |i: usize| i == 0 || !name[i - 1].is_alphanumeric();
    // The best score for the query so far ending at each letter of the name.
    let mut best: Vec<Option<u32>> = Vec::new();
    for (q, &wanted) in query.iter().enumerate() {
        let mut next = vec![None; name.len()];
        let mut earlier = None;
        for i in 0..name.len() {
            if name[i] == wanted {
                let word = if starts_word(i) { 8 } else { 1 };
                next[i] = if q == 0 {
                    Some(word)
                } else {
                    let adjacent = i.checked_sub(1).and_then(|j| best[j]).map(|s| s + 5);
                    adjacent.max(earlier).map(|s| s + word)
                };
            }
            if q > 0 {
                earlier = earlier.max(best[i]);
            }
        }
        best = next;
    }
    if query.is_empty() {
        Some(0)
    } else {
        best.into_iter().flatten().max()
    }
}

/// What the list is of.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Commands,
    Recent,
}

/// A row: what it says, what it says beside that, and what choosing it does.
#[derive(Clone)]
struct Row {
    name: String,
    detail: String,
    choice: Choice,
}

#[derive(Clone)]
enum Choice {
    Command(usize),
    File(PathBuf),
}

/// A folder as the list shows it, with the home folder shortened.
fn folder(path: &Path, home: Option<&Path>) -> String {
    let folder = path.parent().unwrap_or(path);
    match home.and_then(|h| folder.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

/// Indices of the names that match `query`, best match first.
fn ranked<'a>(query: &str, names: impl Iterator<Item = &'a str>) -> Vec<usize> {
    let mut found: Vec<(u32, usize)> = names
        .enumerate()
        .filter_map(|(i, name)| Some((score(query, name)?, i)))
        .collect();
    // Stable, so equals keep the order of the list.
    found.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
    found.into_iter().map(|(_, i)| i).collect()
}

/// Indices into `COMMANDS`, best match first.
fn matching(query: &str) -> Vec<usize> {
    ranked(query, COMMANDS.iter().map(|c| c.name))
}

pub(super) struct Palette {
    pub query: Entity<Field>,
    pub open: bool,
    mode: Mode,
    /// Recent files as they were when the list opened.
    recent: Vec<Row>,
    /// The row the cursor is on.
    at: usize,
    /// The query the cursor belongs to.
    seen: String,
    scroll: UniformListScrollHandle,
}

impl Palette {
    pub fn new(cx: &mut Context<DocumentWindow>) -> Self {
        Self {
            query: cx.new(|cx| Field::new("Type to search", cx)),
            open: false,
            mode: Mode::Commands,
            recent: Vec::new(),
            at: 0,
            seen: String::new(),
            scroll: UniformListScrollHandle::new(),
        }
    }
}

impl DocumentWindow {
    pub(super) fn toggle_palette(
        &mut self,
        mode: Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette.open && self.palette.mode == mode {
            self.close_palette(window, cx);
            return;
        }
        // One thing over the page at a time.
        self.fonts.open = false;
        self.shortcuts_open = false;
        self.about_open = false;
        self.palette.open = true;
        self.palette.mode = mode;
        if mode == Mode::Recent {
            self.palette.recent = self.recent_rows(cx);
        }
        self.palette.at = 0;
        self.palette.seen.clear();
        self.palette.query.update(cx, |q, cx| q.clear(cx));
        self.palette.scroll.scroll_to_item(0, ScrollStrategy::Top);
        window.focus(&self.palette.query.focus_handle(cx), cx);
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette.open = false;
        self.focus_page(window, cx);
        cx.notify();
    }

    /// A new query starts again at the best match.
    pub(super) fn command_query_changed(&mut self, cx: &mut Context<Self>) {
        let query = self.palette.query.read(cx).text();
        if self.palette.open && query != self.palette.seen {
            self.palette.seen = query;
            self.palette.at = 0;
            self.palette.scroll.scroll_to_item(0, ScrollStrategy::Top);
            cx.notify();
        }
    }

    /// The recent files still there, other than this one.
    fn recent_rows(&self, cx: &Context<Self>) -> Vec<Row> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        cx.global::<Prefs>()
            .0
            .recent
            .iter()
            .filter(|p| Some(p.as_path()) != self.document.path() && p.is_file())
            .map(|path| Row {
                name: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                detail: folder(path, home.as_deref()),
                choice: Choice::File(path.clone()),
            })
            .collect()
    }

    /// The rows that match what has been typed.
    fn rows(&self, cx: &Context<Self>) -> Vec<Row> {
        let query = self.palette.query.read(cx).text();
        match self.palette.mode {
            Mode::Commands => matching(&query)
                .into_iter()
                .map(|i| Row {
                    name: COMMANDS[i].name.to_owned(),
                    detail: COMMANDS[i].keys.to_owned(),
                    choice: Choice::Command(i),
                })
                .collect(),
            Mode::Recent => {
                // By name, and by folder for telling two names apart.
                let texts: Vec<String> = self
                    .palette
                    .recent
                    .iter()
                    .map(|r| format!("{} {}", r.name, r.detail))
                    .collect();
                ranked(&query, texts.iter().map(String::as_str))
                    .into_iter()
                    .map(|i| self.palette.recent[i].clone())
                    .collect()
            }
        }
    }

    fn step_command(&mut self, down: bool, cx: &mut Context<Self>) {
        let count = self.rows(cx).len();
        if count == 0 {
            return;
        }
        // Wraps around at either end.
        let at = self.palette.at.min(count - 1);
        self.palette.at = (at + if down { 1 } else { count - 1 }) % count;
        self.palette
            .scroll
            .scroll_to_item(self.palette.at, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        // Back to the page first, which is what commands act on.
        self.close_palette(window, cx);
        match choice {
            Choice::Command(index) => {
                window.dispatch_action((COMMANDS[index].action)(), cx);
            }
            Choice::File(path) => self.open_path(path, window, cx),
        }
    }

    pub(super) fn command_palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let found = self.rows(cx);
        let count = found.len();
        let empty = match self.palette.mode {
            Mode::Commands => "No matching command",
            Mode::Recent => "No recent file",
        };
        let at = self.palette.at.min(count.saturating_sub(1));
        let chosen = found.get(at).map(|row| row.choice.clone());
        let this = cx.entity();
        let panel = div()
            .w(px(520.))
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
            // A press inside is not a press on the backdrop.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().px_2().child(self.palette.query.clone()))
            .child(if count == 0 {
                div()
                    .px_2()
                    .h(px(28.))
                    .text_color(rgb(theme::MUTED))
                    .child(empty)
                    .into_any_element()
            } else {
                uniform_list("commands", count, move |range, _, _| {
                    range
                        .map(|row| {
                            let Row {
                                name,
                                detail,
                                choice,
                            } = found[row].clone();
                            let this = this.clone();
                            div()
                                .id(row)
                                .w_full()
                                .h(px(28.))
                                .px_2()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .when(row == at, |r| r.bg(rgb(theme::SELECTION)))
                                .hover(|s| s.bg(rgb(theme::SELECTION)))
                                .child(div().flex_none().child(name))
                                .child(div().truncate().text_color(rgb(theme::BAR)).child(detail))
                                .on_click(move |_, window, cx| {
                                    this.update(cx, |this, cx| {
                                        this.choose(choice.clone(), window, cx)
                                    })
                                })
                        })
                        .collect()
                })
                .track_scroll(&self.palette.scroll)
                .h(px(28. * count.min(12) as f32))
                .into_any_element()
            });
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(80.))
            .bg(rgba(0x090f0d99))
            .occlude()
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.close_palette(window, cx)))
            .on_action(cx.listener(|this, _: &Above, _, cx| this.step_command(false, cx)))
            .on_action(cx.listener(|this, _: &Below, _, cx| this.step_command(true, cx)))
            .on_action(cx.listener(move |this, _: &Confirm, window, cx| {
                if let Some(choice) = chosen.clone() {
                    this.choose(choice, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_palette(window, cx)),
            )
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(query: &str) -> &'static str {
        COMMANDS[matching(query)[0]].name
    }

    #[test]
    fn an_empty_query_lists_everything_in_order() {
        assert_eq!(matching(""), (0..COMMANDS.len()).collect::<Vec<_>>());
    }

    #[test]
    fn the_obvious_command_comes_first() {
        for (query, name) in [
            ("save", "File: Save"),
            ("pdf", "File: Export as PDF…"),
            ("focus", "View: Focus Mode"),
            // Initials count for more than a run of letters.
            ("zo", "View: Zoom Out"),
            ("zoom", "View: Zoom In"),
            ("frep", "Edit: Find and Replace…"),
            ("WIDER", "View: Wider Lines"),
        ] {
            assert_eq!(first(query), name, "{query}");
        }
    }

    #[test]
    fn folders_under_home_are_shortened() {
        let home = Some(Path::new("/Users/a"));
        assert_eq!(folder(Path::new("/Users/a/notes/b.md"), home), "~/notes");
        assert_eq!(folder(Path::new("/Users/a/b.md"), home), "~");
        assert_eq!(folder(Path::new("/tmp/b.md"), home), "/tmp");
    }

    #[test]
    fn letters_must_appear_in_order() {
        assert!(matching("qqq").is_empty());
        assert!(score("ba", "ab").is_none());
        assert!(score("vzi", "View: Zoom In").is_some());
    }
}
