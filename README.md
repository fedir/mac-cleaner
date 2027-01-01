# mac-cleaner

[![CI](https://github.com/fedir/mac-cleaner/actions/workflows/ci.yml/badge.svg)](https://github.com/fedir/mac-cleaner/actions/workflows/ci.yml)
[![Release](https://github.com/fedir/mac-cleaner/actions/workflows/release.yml/badge.svg)](https://github.com/fedir/mac-cleaner/actions/workflows/release.yml)
[![GitHub release](https://img.shields.io/github/v/release/fedir/mac-cleaner)](https://github.com/fedir/mac-cleaner/releases/latest)
[![Platform](https://img.shields.io/badge/platform-macOS-blue)](https://github.com/fedir/mac-cleaner)

An interactive terminal app for macOS that scans your home directory for typical
space hogs and lets you review and clean them up in grouped batches before
anything is touched.

![mac-cleaner scanning, selecting and cleaning](docs/images/demo.gif)

| Review | Confirm | Done |
|--------|---------|------|
| ![Results grouped by category with size bars](docs/images/results.png) | ![Confirmation listing every item, with full paths for duplicates](docs/images/confirm.png) | ![Summary of what was moved to the Trash](docs/images/done.png) |

<sub>Recorded with demo data. Real scan times depend on your disk.</sub>

## What it finds

- **Caches & Logs** — `~/Library/Caches/*`, `~/Library/Logs/*`, Xcode DerivedData/Archives,
  iOS Simulator devices, iOS device backups, npm/pnpm/Yarn/Homebrew caches.
- **Dev clutter** — `node_modules`, Rust `target/` (only next to a `Cargo.toml`),
  `build`/`dist`/`.next` (only next to a `package.json`), Python `.venv`/`venv`/`__pycache__`,
  `.git` directories (reported only — never deleted, `git gc` is suggested instead).
- **Large & Old Files** — the 50 biggest individual files anywhere in your home directory,
  flagged if not accessed in over 180 days.
- **Duplicate Files** — exact duplicate files (by content hash, then verified
  byte-for-byte) inside `Downloads`, `Desktop`, `Documents`, `Pictures`, `Movies`.
  The oldest copy (by modified time) is always kept; only the redundant copies are offered for
  cleanup. App libraries (e.g. Photos), git checkouts and dev clutter are not searched.

Scanning is scoped to `$HOME` only — nothing outside your home directory or
requiring `sudo` is touched.

## Safety

- Every cleanup action moves files to the **Trash**, never permanently deletes —
  recoverable from Finder until you empty the Trash, which is also when the disk space is freed.
- iOS device backups and Xcode Archives are never picked by "select all safe".
- The kept copy of a selected duplicate group is never trashed, even if selected elsewhere.
- `.git` directories are reported for visibility but never offered for deletion.
- `--dry-run` runs the full interactive flow without moving anything.
- Every cleanup run writes a timestamped, human-readable report to
  `~/Library/Logs/mac-cleaner/cleanup-<date>-<time>.log` listing exactly which file was
  removed from which folder (and any failures), so there's always a record of what happened —
  even in `--dry-run` mode, where it's marked accordingly.
- When confirming a duplicate-file cleanup, the confirmation screen and the report both show
  the **full path** of the copy being kept and the full path of every copy being removed —
  never an abbreviated label — so you can verify exactly which files are involved before anything moves.

## Installation

Download a prebuilt binary for your Mac from the
[latest release](https://github.com/fedir/mac-cleaner/releases/latest) (Intel:
`x86_64-apple-darwin`, Apple Silicon: `aarch64-apple-darwin`), or build from source:

```
git clone git@github.com:fedir/mac-cleaner.git
cd mac-cleaner
cargo install --path .
```

## Usage

```
cargo run --release                            # launch the interactive TUI (full scan)
cargo run --release -- --dry-run               # interactive TUI, but nothing is actually trashed
cargo run --release -- --plain                 # one-shot plain-text report, no TUI
cargo run --release -- --downloads-duplicates  # standalone: only scan ~/Downloads for duplicates
```

`--downloads-duplicates` skips caches, dev clutter, and large/old files entirely and only looks
for duplicate files inside `~/Downloads` — useful for a quick pass without waiting on a full scan.
It can be combined with `--dry-run` or `--plain`.

The interface paints its own dark background and uses 24-bit color where the terminal announces it
(`COLORTERM`), with a 256-color fallback. Set `NO_COLOR=1` to turn colors off.

### Keybindings (Results screen)

| Key | Action |
|-----|--------|
| `↑`/`↓` or `j`/`k` | move cursor |
| `PgUp`/`PgDn`, `Home`/`End` or `g`/`G` | move by a page, or to the first/last row |
| `Tab`/`Shift+Tab` | next/previous category |
| `Space` | toggle the highlighted item, or the whole category |
| `Enter` | fold/unfold the category |
| `←`/`→` or `h`/`l` | go to the category header and fold it / unfold it |
| `a` | select all low-risk items (caches/logs + dev clutter, excluding `.git`, iOS backups and Xcode Archives) |
| `c` | clear selection |
| `d` | go to the confirmation screen |
| `?` | show all keys |
| `q` or `Ctrl+C` | quit |

The mouse works too: the wheel scrolls, and clicking a selection circle or fold arrow toggles it. Hold
`Option` (iTerm2) or `Fn` (Terminal) to select text instead.

Items marked `!` (iOS backups, Xcode Archives) can't be recreated, so they can only be selected one
by one. The details pane shows the full path, last access and any warning for the highlighted row.

The confirmation screen lists everything selected and scrolls with the same keys. `y` moves it all to
the Trash, `n`/`Esc` goes back. While cleaning, `Esc` or `Ctrl+C` stops after the current item.

## Releasing

Pushing a tag matching `v*.*.*` (e.g. `v0.1.0`) triggers the
[release workflow](.github/workflows/release.yml), which builds binaries for both Intel
(`x86_64-apple-darwin`) and Apple Silicon (`aarch64-apple-darwin`) and publishes them to a new
GitHub Release automatically:

```
git tag v0.1.0
git push origin v0.1.0
```

## License

Copyright (C) 2026 Fedir RYKHTIK

Licensed under the [GNU General Public License v3.0](LICENSE) (`GPL-3.0-only`). It comes with no
warranty, to the extent permitted by law.
