use std::borrow::Cow;
use std::path::PathBuf;

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{App, Menu, MenuItem, OsAction};
use nagi::storage::file::path_from_url;
use nagi::storage::recovery::{self, Slot};
use nagi::ui::assets::Assets;
use nagi::ui::editor::{
    self, Bold, Copy, Cut, Italic, Link, Paste, Redo, SelectAll, Strikethrough, SuggestSpelling,
    Undo,
};
use nagi::ui::field;
use nagi::ui::prefs::{
    self, Narrow, ResetWidth, ToggleFocus, ToggleSpelling, ToggleStatusBar, ToggleTypewriter,
    Widen, ZoomIn, ZoomOut, ZoomReset,
};
use nagi::ui::window::{
    self, ChooseFont, CloseWindow, Contents, ExportPdf, FindNext, FindPrevious, NewWindow, Open,
    Quit, RequestFeature, Save, SaveAs, ShowAbout, ShowFind, ShowPalette, ShowRecent, ShowReplace,
    ShowShortcuts, ToggleFullScreen, TogglePreview,
};

const FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Bold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Italic.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-BoldItalic.ttf"),
];

const USAGE: &str = "Usage: nagi [FILE]

Opens FILE, a Markdown file, or an empty page without one.

Options:
  -h, --help  Show this message and exit";

/// A window for each draft left by a crash, and one for each file asked for
/// unless a draft already is that file.
fn starting_windows(files: Vec<PathBuf>) -> Vec<Contents> {
    let mut windows: Vec<Contents> = recovery::directory()
        .map(|dir| Slot::orphans(&dir))
        .unwrap_or_default()
        .into_iter()
        .map(|(slot, snapshot)| Contents::recovered(slot, snapshot))
        .collect();
    for path in files {
        if windows.iter().any(|w| w.path() == Some(&path)) {
            continue;
        }
        match Contents::file(&path) {
            Ok(contents) => windows.push(contents),
            Err(error) => eprintln!("nagi: could not open {}: {error}", path.display()),
        }
    }
    if windows.is_empty() {
        windows.push(Contents::default());
    }
    windows
}

fn paths(urls: Vec<String>) -> impl Iterator<Item = PathBuf> {
    urls.into_iter().filter_map(|url| path_from_url(&url))
}

fn main() {
    // Older systems add a process serial number when starting from Finder.
    let argument = std::env::args_os()
        .nth(1)
        .filter(|a| !a.to_string_lossy().starts_with("-psn_"));
    if argument
        .as_deref()
        .is_some_and(|a| a == "-h" || a == "--help")
    {
        println!("{USAGE}");
        return;
    }
    // Absolute, so that a recovered draft does not depend on where Nagi was
    // started from.
    let file = argument.map(|a| std::path::absolute(&a).unwrap_or_else(|_| a.into()));

    let application = gpui_platform::application().with_assets(Assets);
    // Finder names files in an event rather than on the command line.
    let (sender, mut opened) = mpsc::unbounded::<Vec<String>>();
    application.on_open_urls(move |urls| {
        let _ = sender.unbounded_send(urls);
    });
    application.run(move |cx: &mut App| {
        if let Err(error) = cx
            .text_system()
            .add_fonts(FONTS.iter().map(|&f| Cow::Borrowed(f)).collect())
        {
            eprintln!("nagi: could not load the bundled font: {error}");
        }

        prefs::init(cx);
        editor::bind_keys(cx);
        field::bind_keys(cx);
        window::bind_keys(cx);
        cx.set_menus([
            Menu::new("Nagi").items([MenuItem::action("Quit Nagi", Quit)]),
            Menu::new("File").items([
                MenuItem::action("New Window", NewWindow),
                MenuItem::action("Open…", Open),
                MenuItem::action("Open Recent…", ShowRecent),
                MenuItem::separator(),
                MenuItem::action("Save", Save),
                MenuItem::action("Save As…", SaveAs),
                MenuItem::action("Export as PDF…", ExportPdf),
                MenuItem::separator(),
                MenuItem::action("Close Window", CloseWindow),
            ]),
            Menu::new("Edit").items([
                MenuItem::os_action("Undo", Undo, OsAction::Undo),
                MenuItem::os_action("Redo", Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", Cut, OsAction::Cut),
                MenuItem::os_action("Copy", Copy, OsAction::Copy),
                MenuItem::os_action("Paste", Paste, OsAction::Paste),
                MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
                MenuItem::separator(),
                MenuItem::action("Find…", ShowFind),
                MenuItem::action("Find and Replace…", ShowReplace),
                MenuItem::action("Find Next", FindNext),
                MenuItem::action("Find Previous", FindPrevious),
                MenuItem::separator(),
                MenuItem::action("Spelling Suggestions", SuggestSpelling),
                MenuItem::action("Check Spelling", ToggleSpelling),
            ]),
            Menu::new("Format").items([
                MenuItem::action("Bold", Bold),
                MenuItem::action("Italic", Italic),
                MenuItem::action("Strikethrough", Strikethrough),
                MenuItem::action("Link", Link),
                MenuItem::separator(),
                MenuItem::action("Font…", ChooseFont),
            ]),
            Menu::new("View").items([
                MenuItem::action("Command Palette…", ShowPalette),
                MenuItem::separator(),
                MenuItem::action("Preview", TogglePreview),
                MenuItem::action("Focus Mode", ToggleFocus),
                MenuItem::action("Typewriter Scrolling", ToggleTypewriter),
                MenuItem::action("Status Bar", ToggleStatusBar),
                MenuItem::separator(),
                MenuItem::action("Zoom In", ZoomIn),
                MenuItem::action("Zoom Out", ZoomOut),
                MenuItem::action("Actual Size", ZoomReset),
                MenuItem::separator(),
                MenuItem::action("Wider Lines", Widen),
                MenuItem::action("Narrower Lines", Narrow),
                MenuItem::action("Default Line Width", ResetWidth),
                MenuItem::separator(),
                MenuItem::action("Full Screen", ToggleFullScreen),
            ]),
            Menu::new("Help").items([
                MenuItem::action("Keyboard Shortcuts", ShowShortcuts),
                MenuItem::separator(),
                MenuItem::action("Request Feature…", RequestFeature),
                MenuItem::action("About Nagi", ShowAbout),
            ]),
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        // Those that started Nagi are waiting already, and get no blank page.
        let mut files: Vec<PathBuf> = file.clone().into_iter().collect();
        while let Ok(urls) = opened.try_recv() {
            files.extend(paths(urls));
        }
        for contents in starting_windows(files) {
            window::open_window(contents, cx);
        }
        cx.activate(true);
        cx.spawn(async move |cx| {
            while let Some(urls) = opened.next().await {
                cx.update(|cx| {
                    for path in paths(urls) {
                        window::open_file(&path, cx);
                    }
                    cx.activate(true);
                });
            }
        })
        .detach();
    });
}
