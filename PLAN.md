# Nagi (凪): implementation plan

A distraction-free Markdown writing app for macOS. A native Rust clone of
[Omawrite](https://github.com/omacom/omawrite), built on GPUI (Zed's UI framework),
with one theme: Osaka Jade.

Reference: omawrite `f4e8f01` (2026-12-15). Where this plan and omawrite's source
disagree about editing behaviour, omawrite wins unless listed under *Deviations*.

## 1. Scope

**In v1**

- One centred writing column on a dark jade page, and nothing else but a quiet footer
- Live Markdown styling: inline markers hide until the caret is inside the span
- Smart Return, list indent with Tab / Shift+Tab, bold / italic / strike / link toggles
- Paste a URL over a selection to make a link
- Open, save, save as, auto-save, crash recovery, external change detection
- Find and replace
- Font picker, text zoom (50–300 %), fullscreen
- Word count, copy as HTML, shortcut sheet
- `nagi [FILE]` on the command line, `.md` file association

**Later:** printing.

**Not planned:** light mode, other themes, tabs, file tree, preview pane, plugins,
sync, translations and right-to-left mirroring (omawrite ships many UI languages),
Linux and Windows.

**Prior art:** [mukhortov/write](https://github.com/mukhortov/write) already ports
omawrite to macOS in C++ and Qt, keeping the system light/dark look. Nagi differs by
being pure Rust on GPUI with the Osaka Jade theme.

## 2. Stack

| Concern | Choice | Notes |
|---|---|---|
| UI | `gpui = "=0.3.0"` | Official crate. Pin exactly; the API still moves |
| Platform | `gpui_platform = "=0.3.0"`, features `font-kit`, `runtime_shaders` | |
| Text buffer | `ropey` | |
| Inline styling | `fancy-regex` | omawrite's patterns use look-behind, which `regex` lacks |
| HTML export | `pulldown-cmark` | |
| Pasteboard, print | `objc2`, `objc2-app-kit` | GPUI's clipboard holds no HTML flavour |
| File watching | `notify` | |
| Settings, recovery | `serde`, `serde_json`, `directories` | |

**Toolchain.** This Mac has Rust 1.100 and Command Line Tools, but no Xcode.
An empty GPUI window **compiles** here with `runtime_shaders`, which builds the Metal
shaders at launch. It has not been launched yet; M0 does that. Precompiled shaders
would need full Xcode.

**Why not `gpui-component`.** Its 1.0.0 release builds on gpui 0.3.0 and has a text
input, but hiding markers requires control over what is drawn and how screen
positions map back to the source. Nagi draws its own editor element. The find bar,
dialogs and font list are small enough to build the same way.

## 3. Architecture

One crate. Logic lives in the library and is testable without a window.

```
nagi/
  Cargo.toml
  assets/fonts/          IBM Plex Mono (4 faces) + OFL.txt
  assets/icon/
  src/
    main.rs              app setup, CLI arguments, menus, key bindings
    lib.rs
    theme.rs             Osaka Jade constants
    document/
      buffer.rs          rope, selection, undo/redo
      edit.rs            smart return, indent, wrap toggle, link, paste
      markdown.rs        line -> styled spans + marker ranges; fence state
      search.rs          case and accent folding, matches, replace
      words.rs           word count, suggested file name
    storage/
      file.rs            atomic save, auto-save, conflict detection
      recovery.rs        draft snapshots
      settings.rs        font, zoom, window bounds
    ui/
      window.rs          layout, footer, window state
      editor/
        element.rs       layout and paint
        input.rs         EntityInputHandler (IME, dead keys)
        display_map.rs   source offsets <-> visible offsets
        scroll.rs        caret following
      find_bar.rs  font_picker.rs  dialogs.rs  shortcuts.rs
    platform/macos.rs    pasteboard HTML, print, open-file events
  tests/
```

### The editor element (the hard part)

1. The rope holds the exact Markdown source. Hidden markers are never removed from it.
2. `markdown.rs` turns a line into style spans and marker ranges. Fence state carries
   from line to line and is cached.
3. `display_map.rs` builds the visible string: markers are dropped unless the caret
   is inside their span. It maps offsets in both directions.
4. `element.rs` shapes the visible string with GPUI's text system, wrapped at the
   column width, and paints selection, search matches, text and caret.
5. Only lines in view are shaped; heights of other lines are cached or estimated.

Headings are bold at body size, as in omawrite, so one font size per line is enough.

Caret movement, clicking and selection must all go through the display map. Test it
with property tests: every source offset maps to a valid visible offset and back,
including emoji, CJK and combining marks.

## 4. Look

### Osaka Jade

From [omacom/omarchy-osaka-jade-theme](https://github.com/omacom/omarchy-osaka-jade-theme)
`colors.toml` (MIT), mapped the way omawrite maps a theme.

| Role | Hex |
|---|---|
| Page | `#111C18` |
| Text, caret | `#C1C497` |
| Accent, links | `#509475` |
| Selection | `#32473B` |
| Selected text | `#F7E8B2` |
| Panels, code background | `#23372B` |
| Markdown markers, placeholder, quotes | `#53685B` |
| Footer text and icons | `#81B8A8` at 55–75 % opacity |
| Search match / current match | `#725B18` / `#B36B20` |

The last three rows are Nagi's choices or omawrite's fixed colours, not theme
mappings. Check marker and quote contrast on screen in M1: `#53685B` on `#111C18`
is faint, and quotes are running text.

### Metrics (from omawrite, at zoom 100 %)

- IBM Plex Mono, 20 px; line height 140 % of the font's natural line height
- Column: 65 average character widths, narrower in small windows, never under 24 px margins
- Window 1280×820, minimum 720×520
- Top inset: the larger of 42 px and 5 % of window height
- Footer 32 px: save, open, font and status on the left; word count on the right, 11 px
- Caret 1 px
- Empty, unfocused document shows `# Start writing`

Transparent title bar with the page colour running under the traffic lights.

## 5. Behaviour

### Editing

- **Return** continues lists and quotes and increments numbers; on an empty item it
  ends the list; in prose it starts a new paragraph (two newlines); inside a fence or
  with Shift it inserts one newline.
- **Backspace** after a paragraph break removes both newlines, under the conditions
  in `deleteParagraphBreakBehindCursor` (`src/Main.qml`).
- **Tab / Shift+Tab** nests or lifts list items by four spaces.
- **Wrap toggle** unwraps if the marker is present, otherwise wraps (`src/EditorMutations.js`).

### Files

- A named file auto-saves 500 ms after typing stops. An untitled draft never does.
- Recovery snapshot 750 ms after an edit, one slot per window; restored after a crash.
  A recovered draft is never auto-saved over its file.
- Before writing, compare the disk contents with the last known contents. On a
  mismatch, pause auto-save and ask: reload or keep mine.
- Save atomically (temp file + rename), keeping permissions and extended attributes.
- CRLF becomes LF, as in omawrite. A file that is not valid UTF-8 is never auto-saved.
- Suggested name: first line, sanitised, at most 120 characters, plus `.md`.
- Closing or opening with unsaved changes asks: Cancel, Discard or Save.

### Shortcuts

| Action | Keys |
|---|---|
| Save / Save as | ⌘S / ⇧⌘S |
| Open / New window / Close / Quit | ⌘O / ⌘N / ⌘W / ⌘Q |
| Undo / Redo | ⌘Z / ⇧⌘Z |
| Find / Find and replace | ⌘F / ⌥⌘F |
| Next / previous match | ⌘G / ⇧⌘G |
| Bold / Italic / Strikethrough / Link | ⌘B / ⌘I / ⇧⌘X / ⌘K |
| Zoom in / out / reset | ⌘= / ⌘- / ⌘0 (also ⌘+scroll) |
| Fullscreen | ⌃⌘F |
| Copy as HTML | ⇧⌘C |
| Shortcut sheet | ⌘/ |

Standard macOS caret movement (⌥ and ⌘ with arrows) applies throughout.

### Deviations from omawrite

- ⌘ replaces Ctrl; replace moves from Ctrl+H to ⌥⌘F because ⌘H hides the app.
- A real macOS menu bar.
- ⌘N opens a window in the same process rather than a new process.
- One fixed theme; no desktop theme or text-scale following.

## 6. Milestones

Each ends in something you can run. Tests come with the code they cover.

| # | Deliverable | Done when |
|---|---|---|
| M0 | **Spike**: window, jade page, bundled font, type a paragraph | App launches with runtime shaders; ¨+u gives ü; a wrapped line takes clicks correctly |
| M1 | **Editor core**: rope, caret, selection, mouse, clipboard, undo, scrolling, column layout | You can write a page comfortably; a 2 MB file types without lag |
| M2 | **Markdown**: styling, fences, hidden markers, display map | omawrite's highlighter tests, ported, pass; caret never gets stuck at a hidden marker |
| M3 | **Writing behaviour**: Return, Backspace, Tab, toggles, paste link, word count | Ported edit and word-count tests pass |
| M4 | **Files**: CLI argument, open/save, auto-save, recovery, conflicts, dialogs | `kill -9` mid-draft restores it; an outside edit is never overwritten |
| M5 | **Chrome**: footer, find/replace, font picker, zoom, fullscreen, menus, shortcut sheet | Every shortcut in section 5 works |
| M6 | **Ship**: copy as HTML, icon, `Nagi.app` bundle, `.md` association | Double-clicking a `.md` file in Finder can open it in Nagi |
| Later | Printing, signing and notarization | |

M0 is a go/no-go gate. If IME input or wrapped-text hit testing cannot be made to
work in a custom element, revisit the editor approach before M1.

## 7. Testing

- Unit tests for everything under `document/` and `storage/`.
- Port the relevant cases from omawrite's `tests/omawrite_tests.cpp` as the behaviour spec.
- GPUI `test-support` tests for key bindings and dialog flows.
- Manual visual check against omawrite's screenshots at the end of M2 and M5.

## 8. Risks

| Risk | Mitigation |
|---|---|
| Custom editor element is more work than expected | M0 gate; start from GPUI's `examples/input.rs` |
| Hidden markers make caret movement feel jumpy | Single display map; property tests |
| GPUI breaking changes | Exact version pins; upgrade deliberately |
| Runtime shaders slow the launch | Measure in M0; install Xcode if it matters |
| VoiceOver does not read a custom editor | Known gap for v1; look at GPUI's accessibility support in M5 |

## 9. Licensing

omawrite is MIT (© David Heinemeier Hansson). Keep its notice for any ported logic
or tests. IBM Plex Mono is SIL OFL 1.1; ship `OFL.txt`. Credit the theme. Use Nagi's
own icon, not omawrite's.
