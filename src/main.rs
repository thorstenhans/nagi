use std::borrow::Cow;

use gpui::Focusable;
use gpui::{
    App, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions, actions,
    prelude::*, px, size,
};
use nagi::ui::editor::{self, Bold, Editor, Italic, Link, Strikethrough, ToggleFocus};

actions!(nagi, [Quit]);

const FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Bold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Italic.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-BoldItalic.ttf"),
];

/// The text of the file named on the command line, or nothing. Nagi does not
/// save yet, so the file itself is never touched.
fn initial_text() -> String {
    let Some(path) = std::env::args_os().nth(1) else {
        return String::new();
    };
    std::fs::read_to_string(&path).unwrap_or_else(|error| {
        eprintln!("nagi: could not read {}: {error}", path.to_string_lossy());
        String::new()
    })
}

fn main() {
    let text = initial_text();
    gpui_platform::application().run(move |cx: &mut App| {
        if let Err(error) = cx
            .text_system()
            .add_fonts(FONTS.iter().map(|&f| Cow::Borrowed(f)).collect())
        {
            eprintln!("nagi: could not load the bundled font: {error}");
        }

        editor::bind_keys(cx);
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus([
            Menu::new("Nagi").items([MenuItem::action("Quit Nagi", Quit)]),
            Menu::new("Format").items([
                MenuItem::action("Bold", Bold),
                MenuItem::action("Italic", Italic),
                MenuItem::action("Strikethrough", Strikethrough),
                MenuItem::action("Link", Link),
            ]),
            Menu::new("View").items([MenuItem::action("Focus Mode", ToggleFocus)]),
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(820.)),
                cx,
            ))),
            window_min_size: Some(size(px(720.), px(520.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Nagi".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            let editor = cx.new(|cx| Editor::new(&text, cx));
            window.focus(&editor.read(cx).focus_handle(cx), cx);
            editor
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                eprintln!("nagi: could not open a window: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}
