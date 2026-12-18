# Nagi (凪)

A distraction-free Markdown writing app for macOS, written in Rust on
[GPUI](https://gpui.rs), in the Osaka Jade theme. A clone of
[Omawrite](https://github.com/omacom/omawrite).

- Markdown styled as you type, with markers hidden until you need them
- Focus mode, typewriter scrolling, adjustable line width and zoom
- Recent files on ⌘P; links show their address and open with ⌘-click
- Auto-save, crash recovery and protection against outside changes
- Find and replace, word count and reading time
- PDF export in a GitHub-light theme

Press ⇧⌘P for the command palette, or ⇧⌘/ for the list of shortcuts.

## Install

Download the latest release from the
[releases page](https://github.com/thorstenhans/nagi/releases): the disk image
(`…-arm64.dmg.zip`, drag Nagi to Applications) or the app on its own
(`…-arm64-app.zip`). Apple silicon, macOS 13 or later.

Nagi is not signed with an Apple Developer ID, so macOS blocks the first
launch. Open it once, then choose **Open Anyway** in System Settings › Privacy
& Security, or run:

```bash
xattr -dr com.apple.quarantine /Applications/Nagi.app
```

`checksum.txt` in each release has the SHA-256 of both downloads.

### Build it yourself

You need Rust and the Xcode Command Line Tools. Full Xcode is not needed.

```bash
./scripts/bundle.sh --install
```

This builds `Nagi.app` and copies it to `/Applications`. Without `--install`
it stays in `target/`.

To open Markdown files with Nagi by double-click: select a `.md` file in
Finder, choose File › Get Info, pick Nagi under "Open with" and click
"Change All…".

## Develop

```bash
cargo run -- notes.md
```

```bash
cargo test
```

Export without opening a window:

```bash
cargo run --example export_pdf -- notes.md notes.pdf
```

Settings and recovery drafts live in `~/Library/Application Support/Nagi`.
Set `NAGI_STATE_DIR` to use another folder. The design is described in
[PLAN.md](PLAN.md); third-party work is credited in [NOTICES.md](NOTICES.md).

## Release

```bash
scripts/release.sh 0.2.0     # bumps the version, writes CHANGELOG.md, commits, tags
git push --atomic origin main v0.2.0  # starts the Release workflow
```

The workflow checks, builds and packages the app and leaves a **draft** GitHub
release with the changelog, the two zips and `checksum.txt`. Read it, then
publish. The changelog is built from commit messages; `feat:` and `fix:`
prefixes sort them into Added and Fixed. Needs `git-cliff` (`brew install git-cliff`).

## License

Nagi is released under the [MIT License](LICENSE). It is a port of omawrite by DHH; the licenses of it and of everything else Nagi builds on are in [NOTICES.md](NOTICES.md).
