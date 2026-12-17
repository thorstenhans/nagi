//! The settings shared by every window, and the actions that change them.

use gpui::{App, Global, KeyBinding, actions};

use crate::storage::settings::{self, COLUMN_DEFAULT, Settings};

actions!(
    prefs,
    [
        ZoomIn,
        ZoomOut,
        ZoomReset,
        Widen,
        Narrow,
        ResetWidth,
        ToggleFocus,
        ToggleStatusBar
    ]
);

#[derive(Default)]
pub struct Prefs(pub Settings);

impl Global for Prefs {}

pub fn save(cx: &App) {
    if let Some(path) = settings::path()
        && let Err(error) = cx.global::<Prefs>().0.save(&path)
    {
        eprintln!("nagi: could not save the settings: {error}");
    }
}

/// Changes a setting, remembers it and redraws.
pub fn update(cx: &mut App, change: impl FnOnce(&mut Settings)) {
    let before = cx.global::<Prefs>().0.clone();
    change(&mut cx.global_mut::<Prefs>().0);
    if cx.global::<Prefs>().0 != before {
        save(cx);
        cx.refresh_windows();
    }
}

pub fn init(cx: &mut App) {
    let loaded = settings::path().map(|p| Settings::load(&p));
    cx.set_global(Prefs(loaded.unwrap_or_default()));
    cx.bind_keys([
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
        KeyBinding::new("ctrl-cmd-right", Widen, None),
        KeyBinding::new("ctrl-cmd-left", Narrow, None),
        KeyBinding::new("ctrl-cmd-0", ResetWidth, None),
        KeyBinding::new("cmd-d", ToggleFocus, None),
        KeyBinding::new("cmd-/", ToggleStatusBar, None),
    ]);
    cx.on_action(|_: &ZoomIn, cx| update(cx, Settings::zoom_in));
    cx.on_action(|_: &ZoomOut, cx| update(cx, Settings::zoom_out));
    cx.on_action(|_: &ZoomReset, cx| update(cx, |s| s.zoom = 1.0));
    cx.on_action(|_: &Widen, cx| update(cx, Settings::widen));
    cx.on_action(|_: &Narrow, cx| update(cx, Settings::narrow));
    cx.on_action(|_: &ResetWidth, cx| update(cx, |s| s.column = COLUMN_DEFAULT));
    cx.on_action(|_: &ToggleFocus, cx| update(cx, |s| s.focus = !s.focus));
    cx.on_action(|_: &ToggleStatusBar, cx| update(cx, |s| s.status_bar = !s.status_bar));
}
