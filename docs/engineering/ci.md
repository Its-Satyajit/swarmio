# Continuous integration

> **Status: disabled** (2026-12-20).
>
> `gh workflow disable CI` parked the workflow. Nothing in this repository is
> released or public yet, so a full run on every push - roughly nine minutes of
> runner time, twice when the screenshot gate is on - buys nothing: the checks
> are the same ones the author runs locally before committing, and nobody else
> is merging.
>
> Re-enable it when one of these becomes true:
>
> - a release is tagged, or a package/artifact is published from this repo;
> - the repository becomes public and contributors rely on the checks;
> - a second person starts committing and the gate is wanted before merging.
>
> To bring it back: `gh workflow enable CI` (or Actions → CI → Enable workflow),
> bump the baseline cache key if the UI changed while it was off, then push or
> dispatch a run and confirm both jobs. Until then, run the same commands
> locally (`cargo fmt --check`, `cargo clippy --tests`, `cargo test`, and the
> screenshot gate below).

`.github/workflows/ci.yml` - when enabled - runs on every push to `master`, on
pull requests, and on demand (`workflow_dispatch`). It has three jobs.

## `checks` - always on

1. Install system packages: `libmpv-dev` (the binary links `-lmpv`), `mpv`,
   SQLite and OpenSSL development headers (pkg-config), `libxkbcommon-dev` and
   `libxkbcommon-x11-dev` for GPUI's X11 backend, and `ffmpeg` for test
   fixtures.
2. CPython 3.13 for the qBittorrent search-plugin runtime (Nova 3 pins it).
3. `cargo fmt --check` and `scripts/check_unsafe_boundary.py`.
4. `cargo clippy --locked --all-targets --all-features -- -D warnings`. There is
   no separate `cargo check` step: clippy type-checks every target and feature
   set as part of its own pass, and the two share no artifacts, so a check step
   only repeats the work under a second compiler wrapper.
5. `cargo doc --locked --no-deps --all-features`.
6. `cargo nextest run --locked --all-features`. nextest gives each test its own
   process, so the suites that own a GPUI window or a libmpv instance can be
   held to one test at a time while everything else keeps the thread pool - and
   the two resource groups run side by side. `.config/nextest.toml` declares
   the split; [Test runner](#test-runner) has the measurements and the reason a
   single serial block is not needed.

`Swatinem/rust-cache` caches `target/`, so only changed crates rebuild (see
[Caching in CI](#caching-in-ci)).

The workflow asks for `contents: read` only, and a new push to a pull request
cancels the run it supersedes (`concurrency`, `master` excluded).

## `checks-windows` - clippy and tests (Windows)

Runs on `windows-2022` with `pwsh`. Steps: CPython 3.13, Rust stable with
clippy, `choco install ffmpeg` for the media fixtures, then
`./scripts/fetch-mpv-windows.ps1` to download the shinchiro mpv-dev archive,
extract `libmpv-2.dll` and generate `mpv.lib` with the runner's VS build tools
(`build.rs` copies the DLL next to the binaries). Then
`cargo clippy --locked --all-targets --all-features -- -D warnings` and
`cargo test --locked` with `RUST_TEST_THREADS: 1`.

## `visual` - the screenshot gate

Runs when the repository variable `SWARMIO_VISUAL_GATE` is `1` (it is enabled). It
compares the rendered PNGs from `tests/ui_screenshots.rs` against a baseline.

Baselines are **not** committed (`target/ui-screens/baseline/`) because
anti-aliasing differs between GPU drivers, so the job keeps them in the Actions
cache:

- cache key `swarmio-ui-baseline-<os>-v3` (bump the suffix to force a re-seed);
- cache miss → seed with `SWARMIO_UPDATE_SCREENSHOTS=1` and let the cache save them;
- cache hit → run the tests normally, so a visual change fails the job with the
  changed share of pixels and the box that moved.

Verified 2026-12-20: every shot renders on the runner, a run with the cache
seeded matched the baseline, and a deliberately widened indent in the torrent
tree failed the gate with `04-torrent-details: 1.52% of pixels changed (limit
0.20%)` while every other shot still matched.

To re-seed after an intentional UI change, delete the cache entry
(Actions → Caches) or bump the `-v1` suffix, then re-run. The same numbers are
printed for local runs:

```sh
SWARMIO_UPDATE_SCREENSHOTS=1 cargo test --test ui_screenshots -- --ignored --nocapture
```

## Known issues

- One `debug_ui` run on a 2-core runner crashed with `SIGSEGV` after five tests
  while twenty-odd GPUI windows and libmpv instances were starting in parallel;
  the same commit passed on a re-run. The suites now run one test at a time
  there, which has not been seen to crash since - the underlying crash is not
  understood, so treat a repeat as a bug to investigate, not as noise.
- The Discover shot needs the plugin runtime; the job installs CPython 3.13 for
  it. Without it, the shot times out waiting for the test plugin.
- Two tests are timing-sensitive on a starved CPU (seen with `taskset -c 0,1`;
  on a normal machine they pass):
  `failure_flows::removing_torrent_during_playback_stops_cleanly_and_keeps_files`
  (asserts the player is `Idle` after a single `process_events()`) and
  `search_plugins::coordinator_auto_updates_on_startup_and_manual_command_updates`
  (the 61 s timeout path). Both fail on the old and the new configuration alike;
  investigate the assertion, not the scheduler.

## `Release` workflow (`.github/workflows/release.yml`)

Tag-driven and independent of whether the `CI` workflow is enabled.

### Cutting a release

1. Bump `version` in `Cargo.toml` and commit it (`cargo build` updates
   `Cargo.lock`). The app title, the updater and the provider user agent all
   read `CARGO_PKG_VERSION`, so this is the only copy to change.
2. Tag the commit and push the tag:

   ```sh
   git tag v0.4.5 && git push origin v0.4.5
   ```

3. The workflow builds and publishes on its own. A manual run is
   `gh workflow run Release -f tag=v0.4.5`.

### What runs

| Job | Runner | What it does |
| --- | --- | --- |
| `preflight` | `ubuntu-26.04` | Fails in seconds when the tag is not `v<Cargo.toml version>` |
| `linux` (x86_64) | `ubuntu-26.04` | `scripts/package-linux.sh` |
| `linux` (aarch64) | `ubuntu-26.04-arm` | same script, native arm64 runner |
| `windows` (x86_64) | `windows-2025` | `scripts/package-windows.ps1` (provisions libmpv itself) |
| `windows` (arm64) | `windows-11-arm` | same script, picks the `mpv-dev-aarch64` archive |
| `publish` | `ubuntu-26.04` | `gh release create/upload`, `SHA256SUMS`, both installer scripts |

The Windows archive is unsigned (SmartScreen warns on first launch).

### Why it is shaped this way

- **`preflight` first.** A tag that disagrees with `Cargo.toml` would ship a
  binary reporting the wrong version, and the updater compares that string
  against the release tag. Checking it costs seconds; finding out after the
  four release builds costs the better part of an hour.
- **Four builds in parallel, all native.** No emulation, no cross-compiling:
  each runner installs (or, on Windows, downloads) the libmpv for its own
  architecture. The aarch64 runners carry the same `lto = "thin"`,
  `codegen-units = 1` profile; the 2-vCPU Linux arm64 runner is the slowest
  leg, hence 90 minutes of timeout instead of GitHub's default six hours.
- **`Swatinem/rust-cache` on every build job.** Dependencies are unchanged
  between most tags, so only the crate itself rebuilds.
- **`publish` waits for all four.** Artifacts are merged into one folder and
  hashed together, so a partial release never lands.

## What CI does not cover

- macOS builds: no runner is configured and `scripts/package-macos.sh` is an
  untested draft (see [cross-platform.md](cross-platform.md)).
- Live GUI checks that need a real display server, GPU code path or audio
  device; those stay manual. `docs/DEBUG_BRIDGE.md` describes the tooling.

## Local build cache

`.cargo/config.toml` links with `lld` (`-fuse-ld=lld`), which is the single
biggest win for the dev loop: each of the 21 integration-test binaries links
the whole gpui + wgpu stack and every link is expensive with GNU ld. Drop the
`rustflags` line if `lld` is not installed.

Cargo 1.100 keeps one directory per compilation unit under
`target/<profile>/build/<pkg>/<hash>/`, and a fresh hash for every rebuild with
a different flag, feature or env value. Nothing prunes the old ones: the cache
reached 65 GB in eight days (719 units of this crate alone, 811 copies of the
app binary). `scripts/tidy-target.sh` removes units older than `--days`
(default 3) while keeping the newest `--keep` (default 1) per package, and old
`target/<profile>/incremental/` sessions. `--dry-run` reports before deleting.

`--install` writes and enables the user timer
`swarmio-tidy.timer` (daily, idle IO); `--uninstall` removes it.
Without systemd, run the script from cron instead.

### Put `target/` on an SSD

A build tree is thousands of small reads and writes, which a rotational disk
handles badly. When the project directory lives on an HDD, point Cargo's output
at a faster filesystem and move `target/` there:

```fish
# ~/.config/fish/config.fish - scoped to this project, not every crate on the
# machine. Set the variable globally if you prefer (`set -gx CARGO_TARGET_DIR`).
function swarmio_target_dir --on-variable PWD
    if test -f Cargo.toml; and grep -qs '^name = "swarmio"' Cargo.toml
        if test -d "$HOME/.cache/swarmio-target"
            set -gx CARGO_TARGET_DIR "$HOME/.cache/swarmio-target"
        end
    else if set -q CARGO_TARGET_DIR; and test "$CARGO_TARGET_DIR" = "$HOME/.cache/swarmio-target"
        set -e CARGO_TARGET_DIR
    end
end
swarmio_target_dir
```

```sh
# ~/.bashrc
export CARGO_TARGET_DIR="$HOME/.cache/swarmio-target"
```

Copy the existing tree over rather than starting cold, then delete the old one:

```sh
mkdir -p ~/.cache/swarmio-target
cp -a target/. ~/.cache/swarmio-target/
rm -rf target
```

Measured on this project (12 cores, `lld`, project on an HDD, cache on an SSD):

| Step | HDD | SSD |
| --- | ---: | ---: |
| rebuild the test binaries after one changed source file | 17.1 s | 7.3 s |
| rebuild the app binary after one changed source file | 5.0 s | 4.2 s |
| run the whole test suite | 2 m 08 s | 1 m 54 s |

A cold build of the dependency tree plus all 21 test binaries takes 12 m on the
SSD, so it is worth copying the tree across instead of rebuilding it.

### Why the first `cargo build` after `cargo test` costs two minutes

`gpui-ce` carries a `test-support` feature that only the dev-dependency asks
for (`cargo tree -e features -i gpui-ce`). Since the 2024 edition's feature
resolver keeps dev-dependency features out of normal builds, Cargo compiles the
GPUI/wgpu stack twice: once with `test-support` for the test binaries, once
without it for `cargo run`. Moving the GPUI window harness into a normal
feature would put the test platform into the shipped binary, so this is the
price of not doing that.

The duplicate is **per target directory, not per cycle**: once both variants
live in the tree, `cargo build` -> `cargo test --no-run` is 4-8 s, because only
the crate itself is recompiled and the dependencies are shared. That is why
copying a warm tree (above) matters more than any flag.

`cargo check` and `cargo clippy` do keep their own artifacts (a different
compiler wrapper, and metadata-only), so switching between them and `cargo
build` always recompiles the crate, around 12 s for the whole target set.

### Linker

`lld` (`.cargo/config.toml`) is what keeps a link cheap. Timed by replaying the
rustc invocation Cargo prints with `cargo build -v`, on a warm incremental
cache, so the codegen repeats and only the linker differs:

| Target | `ld.lld` (current) | `ld` (bfd) | `mold` 3.1.0 | codegen only |
| --- | ---: | ---: | ---: | ---: |
| `debug_ui` test binary | 0.66-0.67 s | 3.72 s | 0.61-0.86 s | 0.66 s |
| `swarmio` app binary | 0.56 s | not measured | 0.52-0.72 s | 0.24 s |

The last column is the same command with `-C linker=/bin/true`, i.e. no link at
all; the difference to a real link is the linker's own cost. On this binary
that is ~0.3 s with lld, and **mold lands inside the run-to-run noise of lld**,
so it is not worth being the default: it is another package on every machine
and switching to it invalidates every unit in the tree once. GNU `ld` is the
only alternative that measurably loses (~3 s per link, a minute across the 21
test binaries).

To try another linker without editing the committed config:

```sh
cargo build --config 'target."cfg(target_os = \"linux\").rustflags=["-C","link-arg=-fuse-ld=mold"]'
```

## Test runner

`cargo nextest` is the runner: `cargo nextest run --locked --all-features`
(install once with `paru -S cargo-nextest`, or `cargo install cargo-nextest`).
It starts one process per test and schedules them itself, which is what makes
the split below possible. `cargo test-all` still works and is the fallback,
but it serialises eight suites that do not all need it.

### Resource groups, not one serial block

Eight suites cannot share the graphics stack safely, so they cannot simply run
in parallel. They also do not need the *same* resource, which is what the
old single serial block got wrong:

| Group | Suites | Resource |
| --- | --- | --- |
| `gpu` | `debug_ui`, `ui_screenshots`, `frame_budget` | GPUI test windows, headless wgpu renderer |
| `mpv` | `software_render`, `local_playback`, `streaming`, `queue_and_playback`, `media_pipeline`, `thumbnails`, `smoke` | a libmpv instance |

Each group runs one test at a time (`max-threads = 1`), but the two groups
run **alongside each other**, and every other suite keeps the full thread
pool. `.config/nextest.toml` declares it; keep its filters in sync with
`tests/`.

### Measured

SSD tree, 12 cores, 542 tests, `--all-features`:

| Runner | Settings | Wall time |
| --- | --- | ---: |
| `cargo test` | everything serialised (`RUST_TEST_THREADS=1`, old CI) | 6 m 32 s |
| `cargo test` | eight suites serial, rest parallel | 3 m 50 s |
| `cargo nextest` | one serial group for all eight suites | 3 m 16 s |
| **`cargo nextest`** | **`gpu` + `mpv` groups, concurrent** (current) | **1 m 43 s** |
| `cargo nextest` | no groups at all | 47 s |

The unrestricted 47 s stays off the table: that is the configuration that
produced the SIGSEGV. The resource split buys the same safety for 1 m 43 s, and
it is stable - six consecutive runs, 103.5-104.1 s, 542/542 passed each time.

Checked on a constrained machine too (`taskset -c 0,1 --test-threads 2`, the
shape of the 2-core runner): 209-230 s, with one test failing intermittently
on both the old and the new configuration -
`failure_flows::removing_torrent_during_playback_stops_cleanly_and_keeps_files`
asserts the player is `Idle` after one `process_events()` and loses that race
when the CPU is starved. Pre-existing timing sensitivity, not contention; it is
recorded under Known issues.

## Cargo aliases

`.cargo/config.toml` defines the three commands the workflow runs, with the
same flags, so a green local run means the same thing as a green CI run:

```sh
cargo lint        # clippy --locked --all-targets --all-features -- -D warnings
cargo test-all    # test --locked --all-features
cargo doc-check   # doc --locked --no-deps --all-features
```

## Caching in CI

`Swatinem/rust-cache` is the right tool here: it keys the cache on
`Cargo.lock`, the toolchain version and the job, restores `~/.cargo` plus
`target/`, and writes the cache back only from `master` (`save-if:`), because a
pull request's cache is scoped to its own branch and would never be read again.

`sccache` is deliberately not used: it would duplicate what rust-cache already
does for a single-crate repository, and its hit rate on the GitHub-hosted
runners (fresh `target/` each run, same `Cargo.lock`) is what rust-cache
already gets for free.

`CARGO_INCREMENTAL=0` is set workflow-wide: a runner never reuses an incremental
session, and the gigabytes it adds to the cache would only slow the save.
