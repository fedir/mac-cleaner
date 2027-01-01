# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Commands

```
make build       # cargo build (debug)
make release     # cargo build --release
make run         # launch the interactive TUI (release)
make dry-run     # TUI with --dry-run (no files are ever touched)
make plain       # one-shot plain-text report, no TUI — fastest way to sanity-check scan output
make test        # cargo test --release
make clippy      # cargo clippy --release -- -D warnings
make fmt         # cargo fmt
make check       # fmt + clippy + test, run this before considering a change done
```

Run a single test: `cargo test <test_name>` (e.g. `cargo test files_identical_detects_matching_content`).

The TUI uses crossterm raw mode + an alternate screen, so it requires a real tty. To drive it
non-interactively for verification, use `tmux` (`tmux new-session -d ... "cargo run --release -- --dry-run"`,
then `tmux send-keys` / `tmux capture-pane -p`) rather than piping stdin/stdout directly.

## Architecture

Single binary crate. The pipeline is: **scan → model → TUI/cleaner**.

### Data model (`src/model.rs`)
- `Candidate` — one filesystem path + its size, dir/file flag, last-accessed time.
- `Category` — `CacheLogs`, `DevClutter(DevKind)`, `LargeOld`, `Duplicates`. `Category::is_low_risk()`
  is true for caches/logs and dev clutter, but never `.git`, never `LargeOld`/`Duplicates`.
- `Batch` — a group of `Candidate`s presented and selected as one unit (e.g. all of one app's
  cache, or one set of duplicate copies). `Batch.keep` (duplicates only) marks the copy that is
  never offered for deletion. `Batch.note` carries warnings shown in the UI (e.g. "run `git gc`
  instead of deleting"). `Batch.irreplaceable` marks iOS backups and Xcode Archives.
  `Batch::is_low_risk()` combines it with the category and is what "select all safe" uses.

### Scanners (`src/scan/`)
All scoped to `$HOME` only (no sudo/system paths), producing `Vec<Batch>`:
- `walk.rs` — `walk_home` finds dev clutter and large files in one parallel walk (one rayon task per
  directory), because listing directories dominates scan time. It holds the top-level skip lists and
  doesn't descend into clutter or macOS packages. Results are sorted, since threads finish in any order.
- `categories.rs` — known cache/log locations (`~/Library/Caches/*`, Xcode DerivedData, iOS
  backups, package-manager caches, etc.). One batch per discovered directory, deduplicated by canonical
  path. Skips the app's own reports. `~/.Trash` is left out: it can't be moved to the Trash.
- `dev_clutter.rs` — `classify` recognises `node_modules`, `target/` (only if a sibling `Cargo.toml`
  exists), `build`/`dist`/`.next` (only if a sibling `package.json` exists), Python venvs (verified
  via `pyvenv.cfg`), `__pycache__`, and `.git`. `clutter_batches` sizes the matches and walks upward
  to the nearest manifest file (`package.json`/`Cargo.toml`/`pyproject.toml`/`go.mod`) to derive a
  human-friendly project name for the batch label. Tool/install dirs (`.nvm`, `.cargo`, `.vscode`,
  etc.) are skipped by the walk: deleting their internal `node_modules`/`dist` would break the tool.
- `large_files.rs` — top 50 biggest individual files, flagged "old" past 180 days. Skips anything
  inside a `claimed` path (already offered by the cache/dev-clutter scans).
- `duplicates.rs` — scoped to `Downloads`/`Desktop`/`Documents`/`Pictures`/`Movies` only (hashing
  the whole home directory would be too slow). Three-stage pipeline to avoid both false positives
  and missed duplicates: group by file size → BLAKE3-hash files that share a size → byte-for-byte
  `files_identical` verification within each hash bucket via `verify_identical_subgroups` (guards
  against the theoretical case of a hash collision before anything is offered for deletion). The
  oldest copy (by modified, then created time; never access time, which hashing can change) in a
  verified group is kept; the rest become the batch's deletable items. `is_managed_dir` prunes
  macOS packages, git checkouts and dev clutter.

`scan::scan_all` (used by both the TUI and `--plain`, via `tui::run_scan`) runs `scan_cache_logs` and
`walk_home` side by side → `clutter_batches` → `large_file_batches` → `scan_duplicates`, then drops
large files already offered as duplicates. The walk must finish before the duplicate scan: hashing can
change the access times large files report. Size directories with one `util::dir_sizes` call for the
whole list, not one call per directory, so that a single huge directory is spread over all threads.

`duplicates.rs` also exposes `scan_downloads_duplicates`, a thin wrapper over the same
size→hash→`verify_identical_subgroups` pipeline restricted to `~/Downloads` only (via an internal
`scan_duplicates_in(home, scope_dirs)` taking the scope list as a parameter). This backs the
standalone `--downloads-duplicates` CLI flag (`tui::ScanMode::DownloadsDuplicatesOnly`), which
skips every other scanner entirely — see `tui/mod.rs::run_scan`.

### Cleaner (`src/cleaner.rs`)
`clean(batches, dry_run)` is the only place that touches the filesystem for deletion. It iterates
selected batches' items and calls `trash::delete` (never a permanent delete) per item, collecting
per-item success/failure rather than aborting on the first error. `dry_run` short-circuits before
the actual `trash::delete` call but still reports what would have happened, so the dry-run path and
the real path share the same selection/reporting logic. It refuses (reporting a failure) any item
that is or contains the `keep` copy of a selected duplicate group, and any duplicate whose `keep`
copy no longer exists. `CleanResult.trashed` is `Vec<TrashedItem>`
(path + size + category title), not just paths — that's what lets `write_report` produce a
per-category breakdown without re-deriving anything from `batches`.

`write_report(home, result, dry_run)` writes a timestamped report to
`~/Library/Logs/mac-cleaner/cleanup-<date>-<time>.log` (via `chrono::Local::now()`) listing every
removed file's size, name, and source folder, grouped by category, plus any failures. Called from
`App::run_clean` right after `clean()`; the returned path is stored in `App.report_path` and shown
on the Done screen. This runs in dry-run mode too (clearly marked "DRY RUN" in the file) so the
report format can be previewed without touching real files. `TrashedItem.kept_counterpart` carries
`Batch.keep` through to the report for duplicate removals, so the log shows the full path of the
copy that was kept right under the full path of the one that was trashed — never just the one side.

### TUI (`src/tui/`)
State machine: `Scanning → Results → Confirm → Cleaning → Done` (`app.rs::Screen`). The scan
(`tui/mod.rs::spawn_scan`) and the cleanup (`App::start_clean`, tracked by `CleanJob`) each run on a
background thread; the UI thread polls their `mpsc::Receiver`s without blocking on each redraw, and a
100ms `event::poll` timeout keeps the spinner moving. Queued events are drained before each redraw
because mouse capture reports every movement. Stopping a cleanup makes `clean()`'s `proceed` callback
return `false`, so the report still gets written. A dry run leaves the list and selection unchanged.

`App::rows` is a flattened `Vec<Row>` (`Header(Category)` | `Item(batch_index)`) rebuilt by
`rebuild_rows()` whenever the batches or collapse state change. `App::offset` persists between
frames so the list only scrolls when the cursor reaches an edge (`scroll_to_cursor`), and only visible
rows are built, since a scan can find many thousands; `App::click` uses its offset and
relies on the column layout in `render.rs::row`.

Rendering takes `&mut App` only to record layout (`page`, `list_area`) and clamp `scroll`. Confirm and
Done build pre-wrapped lines (`push_wrapped`) and share `draw_scrollable`; the prompt and key hints
are outside the scrolled area, so they're always visible. Confirm must list every selected batch and,
for duplicates, the *full* absolute path of `Batch.keep` and every item being removed: a delete
confirmation needs the real path, not a shortened one. Key hints are ordered by importance because
narrow terminals cut off the end. `render.rs` tests draw to a `TestBackend`.

All colors come from `theme.rs`, which falls back to the 256-color palette; don't use raw `Color`s
elsewhere. State must stay readable without color (`NO_COLOR`), hence the `▌` cursor marker and the
distinct ○/◐/● symbols. `art.rs` holds the block lettering. Animations derive from elapsed time, never
from frame counts, and run only while `App::is_animating()` raises the redraw rate. Confetti only fills
blank cells and only follows a real cleanup. `util::DIRS_LISTED` feeds the scan screen's live count.

## Safety constraints (do not relax without being asked)
- Scanning is `$HOME`-only; no sudo/system paths.
- Deletion is always via `trash::delete` — never `std::fs::remove_dir_all`/`remove_file`.
- `.git` directories are reported (size shown, `git gc` suggested) but `Category::is_low_risk()`
  must keep returning `false` for `DevKind::GitRepo` so "select all safe" never grabs them.
- `.git` batches are never selectable (`Batch::is_deletable()`), and `clean()` ignores them.
- `Batch.irreplaceable` items must stay out of "select all safe" and category toggles.
- `clean()` must never trash the `keep` copy of a selected duplicate group.
- Duplicate detection must keep the byte-level `verify_identical_subgroups` step — do not "optimize"
  this back down to hash-only comparison.
