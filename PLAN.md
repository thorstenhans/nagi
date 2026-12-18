# Nagi (凪): implementation plan

A distraction-free Markdown writing app for macOS. A native Rust clone of
[Omawrite](https://github.com/omacom/omawrite), built on GPUI (Zed's UI framework),
with one theme: Osaka Jade.

Reference: omawrite `f4e8f01` (2026-12-15). Where this plan and omawrite's source
disagree about editing behaviour, omawrite wins unless listed under *Deviations*.

## 1. Scope

**In v1**

- One centred writing column on a dark jade page, and nothing else but a quiet, optional status bar
- Live Markdown styling: inline markers hide until the caret is inside the span
- Smart Return, list indent with Tab / Shift+Tab, bold / italic / strike / link toggles
- Paste a URL over a selection to make a link
- Open, save, save as, auto-save, crash recovery, external change detection
- Find and replace
- Font picker, text zoom (50–300 %), adjustable line width, fullscreen
- Focus mode: everything but the current paragraph is dimmed
- Word count and reading time, PDF export, shortcut sheet
- `nagi [FILE]` on the command line, `.md` file association

**Later:** printing, and your own CSS themes for PDF export.

**Not planned:** light mode, other themes, tabs, file tree, side-by-side preview, plugins,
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
| PDF export | `pulldown-cmark`, then CSS in an off-screen `WKWebView` | See section 5 |
| macOS APIs | `objc2`, `objc2-app-kit`, `objc2-web-kit` | |
| File watching | a one-second check of each open file | The check before every write is what guards the file |
| Settings, recovery | `serde`, `serde_json` | |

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
  assets/export/         github-light.css
  src/
    main.rs              app setup, CLI arguments, menus, key bindings
    lib.rs
    theme.rs             Osaka Jade constants
    document/
      buffer.rs          rope, selection, IME composition
      history.rs         undo/redo steps
      edit.rs            smart return, indent, wrap toggle, link, paste
      markdown.rs        line -> styled spans + marker ranges; fence state
      search.rs          case and accent folding, matches, replace
      words.rs           word count, reading time, suggested file name
      focus.rs           the range of the current paragraph
    export/
      html.rs            Markdown -> one self-contained HTML page with a theme
    storage/
      file.rs            atomic save, auto-save, conflict detection
      recovery.rs        draft snapshots
      settings.rs        font, zoom, line width, focus, status bar, window bounds
    ui/
      window.rs          layout, status bar, window state
      editor/
        element.rs       layout and paint
        input.rs         EntityInputHandler (IME, dead keys)
        display_map.rs   source offsets <-> visible offsets
        scroll.rs        caret following
      find_bar.rs  font_picker.rs  dialogs.rs  shortcuts.rs
    platform/macos.rs    HTML -> PDF, open-file events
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
5. Only lines in view are shaped. The scroll position is a line plus an offset into it,
   so the heights of other lines are never needed.

Headings are bold at body size, as in omawrite, so one font size per line is enough.
A fenced code block's background spans the writing column (inline code is shaded only
behind its text).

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
| Markdown markers, placeholder | `#53685B` |
| Quote text | `#81B8A8` |
| Status bar text and icons | `#81B8A8` at 55–75 % opacity |
| Dimmed text in focus mode | `#53685B` |
| Search match / current match | `#725B18` / `#B36B20` |

The search, status bar, dimmed and marker rows are Nagi's choices or omawrite's fixed
colours. Quote text is the theme's `dark_foreground`: the muted green it replaced was
too faint for running text.

### Metrics (from omawrite, at zoom 100 %)

- IBM Plex Mono, 20 px; line height 140 % of the font's natural line height
- Column: 65 average character widths by default, adjustable (section 5), narrower in small
  windows, never under 24 px margins
- Window 1280×820, minimum 720×520
- Top inset: the larger of 42 px and 5 % of window height
- Status bar 32 px: save, open, font and status on the left; word count and reading
  time on the right, 11 px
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
- **Auto-closing pairs** (on by default, off from the command palette): `*`, `_`, `` ` ``
  and `~~` type their closing half, which is typed over rather than doubled; a space or
  Backspace in an empty pair takes it away again. Return after an unclosed ```` ``` ````
  line adds the closing fence. Not after a word (`snake_case`, `2*3`) or inside code.
- **Wrap toggle** unwraps if the marker is present, otherwise wraps (`src/EditorMutations.js`).

### Files

- A named file auto-saves 500 ms after typing stops. An untitled draft never does.
- Recovery snapshot 750 ms after an edit, one slot per window; restored after a crash.
  A recovered draft is never auto-saved over its file.
- Before writing, compare the disk contents with the last known contents. On a
  mismatch, pause auto-save and ask: reload or keep mine.
- Save atomically (temp file + rename), keeping permissions and extended attributes.
- CRLF becomes LF, as in omawrite, and such a file waits for an explicit save.
  A file that is not valid UTF-8 is not opened, so it cannot be damaged.
- ⌘O opens into a blank window, otherwise into a new one.
- After a crash, every unsaved draft comes back in its own window.
- Suggested name: first line, sanitised, at most 120 characters, plus `.md`.
- Closing or opening with unsaved changes asks: Cancel, Discard or Save.

### Focus mode

⌘D toggles it. The paragraph holding the caret keeps the normal text colour; all other
text, including headings, links, code and markers, is drawn in `#53685B`.

- A paragraph is a run of non-blank lines. A fenced code block counts as one paragraph,
  blank lines included.
- A selection across several paragraphs keeps all of them bright.
- On a blank line everything is dimmed until you type.
- The setting is remembered.

### Line width and zoom

Both are remembered.

- **Line width:** ⌃⌘→ widens the column, ⌃⌘← narrows it, ⌃⌘0 returns to 65. Steps of
  5 characters, from 40 to 120. The window edge (less 24 px margins) is the limit.
- **Zoom:** ⌘= and ⌘- change the text size, ⌘0 resets it, ⌘+scroll does the same.
  Line width is counted in characters, so a line holds the same text at every zoom.

⌥⌘= and ⌥⌘- are avoided because macOS uses them for screen zoom.

### Status bar

⌘/ shows or hides the whole bar; it is shown by default. Small dimmed text, bottom
right: `1,248 words · 6 min read`. Reading time assumes 230 words a minute, rounded up.
With the bar hidden, unsaved changes still show as the dot in the window's close button.

### PDF export

⇧⌘E or File › Export as PDF, then a save dialog.

- The Markdown becomes HTML (`pulldown-cmark`: headings, lists, task lists, tables,
  footnotes, strikethrough, code), styled by one stylesheet, and macOS prints it to PDF.
- The one theme is Nagi's own stylesheet in GitHub light's colours and type
  (`assets/export/github-light.css`). Code blocks have the grey panel but no syntax
  colouring.
- Paper size follows the Mac's setting (A4 or Letter). Text stays selectable and links work.
- Page breaks avoid stranding a heading or splitting a short code block or table row.
  WebKit ignores "keep with next", so a heading is wrapped with the block after it.
- Images with relative paths resolve against the document's folder. Nothing is loaded
  from the network and no scripts run.
- The stylesheet is a separate file, so user themes later mean choosing another CSS file.

### Preview mode

⇧⌘V, the eye in the status bar, or the command palette shows the document rendered in
place of the editor, in Osaka Jade, following zoom and line width. It is read-only; the
same key goes back to where you were. Links open in the browser. As in PDF export, no
scripts run and nothing is loaded from the network. Find leaves the preview.

### Typewriter scrolling, recent files, links

- ⇧⌘T keeps the line being written in the middle of the window. Clicking does not
  move the page. The setting is remembered.
- ⌘P lists the last 20 files opened or saved. Printing, when added, needs another key.
- Pointing at a link shows its address; ⌘-click opens web and mail addresses only.

### Spell checking

macOS's own checker (`NSSpellChecker`), and no other engine. Spelling only.

- ⇧⌘; turns it on and off; it starts on.
- ⌥⌘; goes through English (the default), German and automatic detection. The command
  palette has an entry for each. The status bar shows which is in use.
- Misspellings are underlined. ⌘; or right-click offers corrections, Learn and Ignore.
  Learn adds to the dictionary the whole Mac shares.
- Code blocks, inline code, addresses and the word being typed are not checked.

There is no settings dialog: every setting has a shortcut or a command palette entry.

### Command palette

⇧⌘P opens a list of every command with its shortcut, as in Zed. Typing narrows it by
letters in order, ↑ and ↓ move, Enter runs the highlighted command, Escape closes.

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
| Line width wider / narrower / reset | ⌃⌘→ / ⌃⌘← / ⌃⌘0 |
| Focus mode | ⌘D |
| Status bar | ⌘/ |
| Fullscreen | ⌃⌘F |
| Export as PDF | ⇧⌘E |
| Shortcut sheet | ⇧⌘/ (⌘?) |
| Command palette | ⇧⌘P |
| Spelling on / off, suggestions, language | ⇧⌘; / ⌘; / ⌥⌘; |
| Recent files | ⌘P |
| Typewriter scrolling | ⇧⌘T |
| Open link | ⌘-click |

Standard macOS caret movement (⌥ and ⌘ with arrows) applies throughout.

### Deviations from omawrite

- ⌘ replaces Ctrl; replace moves from Ctrl+H to ⌥⌘F because ⌘H hides the app.
- A real macOS menu bar.
- ⌘N opens a window in the same process rather than a new process.
- One fixed theme; no desktop theme or text-scale following.
- PDF export replaces omawrite's "copy as HTML".
- Focus mode, adjustable line width, reading time and hiding the status bar are Nagi's own.

## 6. Milestones

Each ends in something you can run. Tests come with the code they cover.

| # | Deliverable | Done when |
|---|---|---|
| M0 | **Spike**: window, jade page, bundled font, type a paragraph | App launches with runtime shaders; ¨+u gives ü; a wrapped line takes clicks correctly |
| M1 | **Editor core**: rope, caret, selection, mouse, clipboard, undo, scrolling, column layout | You can write a page comfortably; a 2 MB file types without lag |
| M2 | **Markdown**: styling, fences, hidden markers, display map, focus mode | omawrite's highlighter tests, ported, pass; caret never gets stuck at a hidden marker; only the current paragraph is bright in focus mode |
| M3 | **Writing behaviour**: Return, Backspace, Tab, toggles, paste link, word count and reading time | Ported edit and word-count tests pass |
| M4 | **Files**: CLI argument, open/save, auto-save, recovery, conflicts, dialogs | `kill -9` mid-draft restores it; an outside edit is never overwritten |
| M5 | **Chrome**: status bar, scrollbar, find/replace, font picker, zoom, line width, fullscreen, menus, shortcut sheet, saved settings (including focus mode) | Every shortcut in section 5 except Export works |
| M6 | **PDF export**: small spike first, then the GitHub light theme | A multi-page document exports as paginated, selectable text |
| M7 | **Ship**: icon, `Nagi.app` bundle, `.md` association | Double-clicking a `.md` file in Finder can open it in Nagi |
| M8 | **Spell checking** with macOS | English and German words are flagged and can be corrected; code is left alone |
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
| `WKWebView` can be awkward to paginate off screen | Spike at the start of M6; its simpler `createPDF` call makes one long page, so it is not enough |
| VoiceOver does not read a custom editor | Known gap for v1; look at GPUI's accessibility support in M5 |

## 9. Licensing

omawrite is MIT (© David Heinemeier Hansson). Keep its notice for any ported logic
or tests. IBM Plex Mono is SIL OFL 1.1; ship `OFL.txt`. Credit the theme. Use Nagi's
own icon, not omawrite's.
