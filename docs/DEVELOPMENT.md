# Development

Building, packaging, benchmarking and CI details. For setup on each platform and the
contribution rules, start with [CONTRIBUTING.md](../CONTRIBUTING.md).

## Build and run on Windows

Requirements: Windows 10/11, the MSVC build tools (Visual Studio Build Tools with the
"Desktop development with C++" workload) and rustup. The toolchain version is pinned in
`rust-toolchain.toml` and installs itself on the first build.

```powershell
cargo build --release -p zenkai -p zenkai-mcp -p zenkai-pdf-host -p zenkai-values-host -j 4
.\target\release\zenkai.exe                    # empty workbook
.\target\release\zenkai.exe path\to\book.xlsx  # open a file
```

`-j 4` keeps the first build (GPUI is large) from saturating the machine; drop it on a
dedicated build box. The release binary is `target\release\zenkai.exe`. Run from there, it is
not in the install layout (see Packaging), so the updater stays off and Check for Updates opens
the Releases page.

PDFs are read by `zenkai-pdf-host.exe`, a separate process, so a crash inside pdfium cannot take Zenkai down. It and `pdfium.dll` are loaded from the folder of `zenkai.exe` only.
Without either, everything else works and the PDF tab says the viewer is unavailable. To read
PDFs from a development build, build the host and put the pinned DLL next to the exe:

```powershell
powershell -File packaging\windows\fetch-pdfium.ps1 -Destination target\release
```

## Build and run on Linux and macOS

Requirements: rustup. The toolchain version is pinned in `rust-toolchain.toml` and installs
itself on the first build. On Ubuntu/Debian, install a C toolchain and the GPUI system
packages first:

```sh
sudo apt-get update
sudo apt-get install -y --no-install-recommends build-essential pkg-config \
  libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libwayland-dev \
  libfontconfig1-dev libfreetype-dev libvulkan1
```

On macOS (Apple Silicon; official macOS builds target `arm64`), install Xcode with the Metal
toolchain (`xcodebuild -downloadComponent MetalToolchain` if
`xcrun -sdk macosx metal --version` fails).

Then build and run the release binary:

```sh
cargo build --release -p zenkai -p zenkai-mcp -p zenkai-pdf-host -p zenkai-values-host -j 4
./target/release/zenkai                    # empty workbook
./target/release/zenkai path/to/book.xlsx  # open a file
```

`-j 4` keeps the first build (GPUI is large) from saturating the machine; drop it on a
dedicated build box. The release binary is `target/release/zenkai`.

Platform differences from Windows:

- **PDF viewing:** PDFs do not open yet on Linux or macOS (see #269). `crates/pdf-host`
  currently looks up `zenkai-pdf-host.exe` and `pdfium.dll`, so placing a native `libpdfium`
  next to `zenkai` does not enable PDF viewing. Everything else works and the PDF tab reports
  that the viewer is unavailable.
- **Updates:** There is no launcher or auto-updater on Linux or macOS in any layout. Check for
  Updates still checks GitHub and shows the update notice, and Update now opens the Releases
  page.
- **Tray and single instance:** System tray integration (`tray`) is Windows-only, so there is
  no tray icon or single-instance handoff. Closing the window quits Zenkai, and running
  `zenkai` again starts a new process.

## Agents over MCP

Zenkai can let an MCP client, such as Claude Code, read and edit the workbook that is open,
live: changes recalculate, show at once and undo with Ctrl+Z; nothing is saved by the
agent. Turn on Settings (Ctrl+,) > "Allow MCP clients outside Zenkai", then register the
relay that ships at the root of the install, next to the launcher, or next to `zenkai.exe` in a
development build (the Settings page shows the exact command):

```powershell
claude mcp add zenkai -- "C:\path\to\zenkai-mcp.exe"
```

`zenkai-mcp.exe` only relays stdio to a named pipe that is random per run, limited to the
current user and guarded by a token written to `%LOCALAPPDATA%\Zenkai\mcp-endpoint.txt`
while the bridge runs. Tools: `list_workbooks`, `list_sheets`, `get_selection`,
`read_range`, `find`, `write_cells`, `set_formula`, `format_range`. Writes ask for
approval by default (Alt+Y allows; Enter or Esc denies); files downloaded from the internet keep
agents read-only, as Excel's Protected View does (Ctrl+Shift+E lifts it for the open
file). Cell content reaches the agent marked as
untrusted data.

## Packaging

```powershell
powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1
```

Builds with the `dist` profile (fat LTO, one codegen unit, stripped; slower than
`--release`, which stays the profile for development and the benchmark).
`packaging\windows\package.ps1` then lays out the install once and packs that same folder
twice, into `dist\`:

```
zenkai.exe            the launcher (crates/launcher); no update ever replaces it
zenkai-mcp.exe        the relay agents register
LICENSE, README.md
app\                  the only folder an update replaces
  zenkai.exe          the app
  zenkai-pdf-host.exe
  zenkai-values-host.exe
  pdfium.dll, pdfium-LICENSE.txt
```

- `zenkai-<version>-windows-x64.zip`: portable, that folder.
- `zenkai-<version>-windows-x64-setup.exe`: only when `iscc` (Inno Setup 6.3 or later)
  is on PATH. Installs for the current user only, without admin rights, in
  `%LOCALAPPDATA%\Programs\Zenkai`, where the updater can swap `app\` without elevation. Adds a
  Start Menu entry, and optionally a desktop icon and an "Open with" entry for `.xlsx`, `.csv`,
  `.tsv`, Markdown and PDF files (it never becomes the default program). Shortcuts and file types
  point at the launcher. The folder is fixed (no folder page). Reinstalling, and the
  uninstaller, remove `app\`, `app.old\` and `.update\`, only from a folder that holds the
  launcher and `app\zenkai.exe`; the uninstaller keeps `%LOCALAPPDATA%\Zenkai` (settings and
  recovery files).

At run time the install also has `app.old\` during an update, and `.update\`, where the
launcher keeps its lock, the `confirmed` marker, the extracted `new-<version>\`, a
`rejected-<pid>\` version that did not start, a notice for the app and `launcher.log`. The
launcher takes every path from its own folder, never from its arguments.

"Restart now" checks the install first (not a network path; the root writable, probed with a
`.zenkai-write-check-<pid>` file that Windows deletes when its handle closes), verifies and
extracts the download again into `new-<version>\`, closes the app through the normal close and
starts `zenkai.exe --apply=<version> --restarted`, so the session comes back on the new version.

The release workflow does the same on a tag: it installs a pinned Inno Setup, builds the zip
and the installer with `package.ps1`, publishes `<setup>.exe.sha256` next to them, and first
runs `packaging\windows\test-install.ps1`, which installs silently, checks the layout and
that it is writable, reinstalls over an update's leftovers and uninstalls. That script really
installs into the current user's profile; run it only on a runner or a test account.

The version comes from `crates/app/Cargo.toml`. The icon, `crates/app/zenkai.ico`, is
embedded in both the app and the launcher, so replacing that one file changes both. Release
builds have no console window and log to `%LOCALAPPDATA%\Zenkai\zenkai.log` (`RUST_LOG` sets
the level).

The Windows build is not signed with Authenticode. SmartScreen shows "Windows protected your PC": click "More info", then "Run anyway".

Release builds cover Windows x64, Linux x64 and macOS on Apple silicon (arm64) only. Viewing PDF files works only on Windows for now, because the PDF library is bundled only there.

## Tests and checks

Setup, `cargo fmt`, `clippy` and `test` are in [CONTRIBUTING.md](../CONTRIBUTING.md). Also run
`cargo deny check` (`cargo install cargo-deny --locked`) when dependencies change.

### check.sh

`scripts/dev/check.sh` (bash; Git Bash on Windows) checks a worktree without building in it:

```bash
scripts/dev/check.sh quick                        # fmt --check, clippy -D warnings
scripts/dev/check.sh test -- <nextest filter>     # quick, then the matching tests, no doctests
scripts/dev/check.sh full                         # quick, every test, doctests, vendor suites
scripts/dev/check.sh quick --worktree <path> --crates zenkai-engine,zenkai
```

- Crates: the workspace members changed since `git merge-base HEAD origin/next` (or
  `origin/main`), plus the members that depend on them. A changed path outside every member
  that is not documentation (`*.md`, `docs/`, `.github/`, `scripts/pr/`) selects all of them.
  `--crates` overrides. With no crate selected, `test` and `full` print `== no crates selected`.
- Vendor suites run in `full` only, and only when `vendor/` changed, with `--crates` too.
- It builds a snapshot: the worktree's tree with uncommitted and untracked files, loaded into
  one build checkout. Only the files that differ are rewritten, so cargo rebuilds only what
  changed. The real index is untouched; the worktree can keep changing while it waits.
- Build root: `ZENKAI_BUILD_ROOT`, default `C:/yien-compiled/zenkai/src` on Windows and
  `~/.cache/zenkai-check` elsewhere. It holds `tree/` (a detached `git worktree`), `target/`,
  `logs/<branch>-<step>.log` and `lock/`. Never inside OneDrive.
- One check at a time per machine: the script takes `lock/` and waits while another check
  holds it. A lock is taken over when its process is gone, when it is older than 3 hours
  (Windows reuses pids), or when it has no owner after 5 minutes. Do not run `cargo` beside it.
- Output: one `==` line per step, the first 40 error lines and the log path on failure; exit
  code 1 on any failure, 2 on a usage or setup error.
- Needs `jq` and, for `test` and `full`, cargo-nextest: `cargo install cargo-nextest --locked`.
  `ZENKAI_CHECK_JOBS` sets the parallel jobs (default 16).

The calculation engine is IronCalc's `ironcalc_base` 0.8.3, vendored in
`vendor/ironcalc_base` with Zenkai's changes (incremental recalculation) and built in
place of the crates.io release through `[patch.crates-io]`. It sits outside the
workspace, so the commands above do not cover it; after changing it, also run its own
test suite, together with `vendor\ironcalc` once it exists, which is also outside the
workspace; staging runs every vendor crate present:

```powershell
cargo test -j 4 --manifest-path vendor\ironcalc_base\Cargo.toml --target-dir target\vendor
```

## Benchmark

```powershell
cargo build --release -p zenkai-bench -j 4
.\target\release\zenkai-bench.exe run bench\fixtures 1   # generates fixtures on first run
.\target\release\zenkai-bench.exe coverage               # function coverage table
```

Compatibility corpus (`docs/COMPATIBILITY.md`):

```powershell
.\target\release\zenkai-bench.exe compat-generate fixtures\compat
.\target\release\zenkai-bench.exe compat fixtures\compat docs\COMPATIBILITY.md
```

Fixture 3 (20k lookups against 10k rows) takes several minutes per engine; see
`docs/BENCHMARK.md`.

Regression check against the saved baseline (IronCalc, median of 5 runs; exits non-zero
if a time or memory metric is more than 15% worse or missing, or if any run computes wrong
values or loses data on round trip):

```powershell
.\target\release\zenkai-bench.exe check bench\fixtures bench\baseline.csv bench-current.csv
```

`bench-current.csv` has the same format as `bench\baseline.csv`; copy it over the
baseline to accept new numbers. Fixture 3 is not in the baseline: one run takes minutes.

xlsx readers (IronCalc's and the fast one, which the Settings switch "Fast xlsx reader" or
`ZENKAI_XLSX_READER=fast` turns on):

```powershell
.\target\release\zenkai-bench.exe strings-file strings.xlsx    # a million distinct shared strings, to time their read
.\target\release\zenkai-bench.exe reader-bench big.xlsx 3        # median read/open time and peak memory of each
.\target\release\zenkai-bench.exe reader-compare fixtures\compat # field-by-field comparison of both
$env:ZENKAI_READER_CORPUS = "C:\files;D:\big.xlsx"; cargo test -p zenkai-engine --test reader_differential
```

Where the time and heap of AutoFilter commands go on a large file: it opens the file, filters
the first sheet by one value of a column, changes it to every value but that one, clears,
filters by another, copies the visible cells and turns the filter off, with undo after the
change, the clear and both filters, and redo of the clear. Each stage prints its time and heap growth, the
engine's `filter_*` and `copy_*` spans inside it, and the UI-thread view rebuild that follows
each edit. After the first filter, `wheel_top` and `wheel_middle` replay 200 wheel notches from
the top and from row 500,000: the rows the grid finds, the cells the app reads and the grid's
cache merge per notch, with `per_step_ms`, `merge_ms`, `cells_per_step` and `ranges_per_step`. The stage fails if a notch rebuilds
the hidden row index or runs a filter span:

```powershell
.\target\release\zenkai-bench.exe scale-stage filter big.xlsx B City03 C P-00012
```

Where the time of Replace All goes: it finds and replaces a text in one column, or in the
whole first sheet with `sheet`, through the function the button calls, then undoes and redoes
it. `--session` first writes lookups and totals over the columns, a formula filled down column
G and an edit of D2; `--filter` hides the rows that do not hold a value; `--rest` ends by
hibernating the workbook to a file, with the replace in its history, and waking it. The stage prints the
`replace_*` spans, the kind of recalculation and the cells replaced and skipped. It fails if
the count differs from what Find finds, if undo or redo does not give back every cell, or if
the workbook was recalculated in full:

```powershell
.\target\release\zenkai-bench.exe scale-stage replace big.xlsx B City10 CityX --session
.\target\release\zenkai-bench.exe scale-stage replace big.xlsx B City CityX --filter C P-00012
```

Where the time and heap of inserting and deleting one row go on a large file: it opens the
file, inserts a row at row 2 of the first sheet, undoes, redoes and undoes it, then deletes
row 2 and undoes that. `--formulas` first fills the column after the last used one with
`=D2*2`, `=D3*2`... down to the last row, at most 1,000,000 formulas. Each step prints its
time, its heap growth and `warm_used_areas_ms`. Undo and redo print `edit_ms` and `recalc_ms`
apart; the engine does not time the recalculation of the insert and the delete themselves, so
those print `edit_and_recalc_ms`, and `insert_redo` is the insert with both parts told apart.
The last line is the peak memory of the whole run. Every cell is compared with the opened file
after each step, outside its time, and the stage fails if one differs; use a sheet without
tables, whose calculated columns fill the inserted row:

```powershell
.\target\release\zenkai-bench.exe scale-stage rows big.xlsx
.\target\release\zenkai-bench.exe scale-stage rows big.xlsx --formulas
```

Where the time and heap of a sort go: it makes a table of ten columns whose first one holds
different numbers out of order, sorts it by that column, then undoes and redoes the sort.
`--formulas` makes the last three columns formulas that read their own row. 100,000 rows are
the 1,000,000 cells a sort takes. Each step prints its time, its heap growth and the peak
memory of the run so far. Every cell is compared with the expected one after each step, outside
its time, and the stage fails if one differs:

```powershell
.\target\release\zenkai-bench.exe scale-stage sort --rows 100000
.\target\release\zenkai-bench.exe scale-stage sort --rows 100000 --formulas
```

Where the time and heap of putting one formula in a whole column go: it opens the file and
fills the column after the last used one of the first sheet with `=D2*2`, `=D3*2`... with
Ctrl+D (`down`), the fill handle (`handle`), Ctrl+Enter (`enter`) or one copied cell pasted
over the selection (`paste`), then undoes and redoes it, and fails if a row differs. `--rows`
fills fewer rows. The bench counts every allocation, which slows a fill down:
`measure_fill_file` takes the same arguments, prints no heap and gives the times of the app:

```powershell
.\target\release\zenkai-bench.exe scale-stage fill big.xlsx down
.\target\release\measure_fill_file.exe big.xlsx down
```

`scale-stage reads <file>` times 2,000,000 cells of the first sheet read at random, then as many
in order, which is what the layout of the cells costs apart from any edit.

What formulas that total a long range cost: over a million numbers in column A it fills
`=A1/SUM(A:A)` down `--shares` rows and the running sum `=SUM($A$1:A1)` down `--running` rows,
and prints the time of each fill. Reading the range in every formula, 100 shares and 20,000
running rows are about 300 million cell reads; 100,000 running rows would be 5 billion, so raise
it only on a build that shares the totals:

```powershell
.\target\release\zenkai-bench.exe scale-stage totals --shares 100 --running 20000
```

What formulas that spill cost beside a table they search: it puts `--rows` keys with two values each
in A:C, fills an XLOOKUP that spills both values down `--lookups` rows, then edits the table, and
prints the time of both. The lookups share one index of the keys; without it, these are about 500
million cell reads for each calculation:

```powershell
.\target\release\zenkai-bench.exe scale-stage spills --lookups 10000 --rows 100000
```

What formulas that order a range cost: over `--rows` numbers in column A it times one RANK, one
MEDIAN and one LARGE alone, then `--formulas` of each filled down in one step, then an edit of one
number. Formulas over the same range share its order; without it, 10,000 formulas over 100,000 rows
are 1,000 million cell reads for each function, and 100,000 formulas ten times that, so raise it
only on a build that shares it:

```powershell
.\target\release\zenkai-bench.exe scale-stage ranks --formulas 10000 --rows 100000
```

## CI

GitHub Actions, in `.github/workflows/`:

- `ci.yml` (pull requests and pushes to `main` and `next`, skipped when only docs, `scripts/pr`,
  Markdown, `.claude` or `.agents` change; each push to `next` runs to the end): draft PRs run `cargo fmt --check`, `cargo clippy
  --all-targets -- -D warnings`, `cargo nextest run` and `cargo test --doc` on Linux and
  Windows, plus the `vendor/` crates' own tests when `vendor/` changed. Ready PRs and pushes
  to `next` run the same on Linux, Windows and macOS. A push to `main` only warms the cache on all three: it runs
  clippy and builds the test artifacts (`cargo test --workspace --no-run`); runs on `main` are
  never cancelled. The cache is saved on `main` and `next`. A manual dispatch runs everything
  on macOS. Jobs time out after 45 minutes.
- `deny.yml` (PRs that change `Cargo.toml`, `Cargo.lock` or `deny.toml`, weekly, and manual
  runs): `cargo deny check` on Linux.
- `redproof.yml` (pull requests that change Rust files under `crates/` or `vendor/`): takes each
  changed function back to its old body, runs the PR's new tests and lists in the run summary the
  functions that no new test notices. Information only: gaps never fail the job. It leaves out
  `crates/app` and `crates/grid`, whose GPUI build is too long for it. To run it locally, see
  [redproof](https://github.com/EmilioGiordano/basegraph/blob/main/tools/redproof/README.md).
- `bench.yml` (manual runs only): builds the benchmark in release on Windows and runs the
  baseline check above. Each run uploads its numbers as the `bench-current` artifact.
- `app-build.yml` (manual runs): joins the pull requests given on `main` and builds the Windows
  app in release, to try them by hand: `gh workflow run app-build.yml -f prs="828 829"`. The
  `zenkai-test-build` artifact holds the programs, without `pdfium.dll`, and a `commit.txt`
  with the commits. It refuses pull requests from forks, whose code would run beside the cache
  of `main`. It is not signed and is kept 7 days. It also runs on PRs that change it.
- `release.yml` (`v*` tags): builds and packages every platform, signs the update zips in a
  separate job behind the `release-signing` environment, and publishes the release. The
  signing keys and the release procedure are in [`RELEASING.md`](RELEASING.md).

The baseline in `bench\baseline.csv` comes from the Phase 0 run on a desktop machine, not
from a CI runner, so the timing gate fails until it is refreshed: copy the `bench-current`
artifact of any `bench.yml` run (the artifact is uploaded even when the check fails) over
`bench\baseline.csv` and commit it.

## Pull requests

The scripts in `scripts/pr` (bash, `gh`, `jq`) open draft PRs, post reviews and reply in
threads; the standards are in `AGENTS.md`. `scripts/pr/test.sh` checks them in dry-run.

`.gitattributes` merges `CHANGELOG.md`, the locale catalogs and `vendor/README.md` by union,
keeping the lines of both sides. A key changed on both sides of a catalog comes out twice and
the i18n test `both_catalogs_parse` fails on it. After a union merge, the lead reads the
`CHANGELOG.md` diff.
