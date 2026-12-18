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
        ToggleStatusBar,
        ToggleTypewriter,
        ToggleSpelling,
        NextSpellingLanguage,
        SpellInEnglish,
        SpellInGerman,
        SpellAutomatically,
        ToggleAutoPair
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

/// Choosing a language also turns checking on.
fn spell_in(cx: &mut App, language: Option<&str>) {
    update(cx, |s| {
        match language {
            Some(language) => s.spelling_language = language.to_owned(),
            None => s.next_language(),
        }
        s.spelling = true;
    });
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
        KeyBinding::new("cmd-shift-t", ToggleTypewriter, None),
        KeyBinding::new("cmd-:", ToggleSpelling, None),
        KeyBinding::new("cmd-shift-;", ToggleSpelling, None),
        KeyBinding::new("alt-cmd-;", NextSpellingLanguage, None),
    ]);
    cx.on_action(|_: &ZoomIn, cx| update(cx, Settings::zoom_in));
    cx.on_action(|_: &ZoomOut, cx| update(cx, Settings::zoom_out));
    cx.on_action(|_: &ZoomReset, cx| update(cx, |s| s.zoom = 1.0));
    cx.on_action(|_: &Widen, cx| update(cx, Settings::widen));
    cx.on_action(|_: &Narrow, cx| update(cx, Settings::narrow));
    cx.on_action(|_: &ResetWidth, cx| update(cx, |s| s.column = COLUMN_DEFAULT));
    cx.on_action(|_: &ToggleFocus, cx| update(cx, |s| s.focus = !s.focus));
    cx.on_action(|_: &ToggleTypewriter, cx| update(cx, |s| s.typewriter = !s.typewriter));
    cx.on_action(|_: &ToggleAutoPair, cx| update(cx, |s| s.auto_pair = !s.auto_pair));
    cx.on_action(|_: &ToggleSpelling, cx| update(cx, |s| s.spelling = !s.spelling));
    cx.on_action(|_: &NextSpellingLanguage, cx| spell_in(cx, None));
    cx.on_action(|_: &SpellInEnglish, cx| spell_in(cx, Some("en")));
    cx.on_action(|_: &SpellInGerman, cx| spell_in(cx, Some("de")));
    cx.on_action(|_: &SpellAutomatically, cx| spell_in(cx, Some("auto")));
    cx.on_action(|_: &ToggleStatusBar, cx| update(cx, |s| s.status_bar = !s.status_bar));
}
