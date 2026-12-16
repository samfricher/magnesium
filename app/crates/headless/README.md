# mg-headless

The window's pages, served to a headless WebKit instead of a Tauri window.

The host is a small program over the same `mg-core` the window uses.
It serves `app/dist` over HTTP on 127.0.0.1.
It puts a stand-in for `__TAURI_INTERNALS__` in the page.
Every window command goes over one WebSocket to the same core calls `src-tauri/src/main.rs` makes.
A unit test fails if the two command lists differ.
Pictures are served from a second local origin, in place of `visual://`.

## Run it

Build once:

    cd app
    npm run build
    CARGO_BUILD_JOBS=4 cargo build -p mg-headless

The window's whole self-test, in N copies at once:

    node scripts/headless.mjs selftest --copies 4 --runs <scratch dir>

A window script (`visuals.mjs`, `visuals-use.mjs`, `visuals-locked.mjs`), in N copies at once:

    node scripts/headless.mjs script visuals.mjs --copies 4 --runs <scratch dir>

Add `--keep` to keep the folders of runs that passed.
`--runtime` names the `magnesium` program; by default it is `target/debug/magnesium` at the root.
Each copy gets its own scratch home, a stub `open` first on its PATH, and its own port.
Nothing opens on the screen.

After a change to the pages only, `npm run build` is the whole rebuild.

## What it does not cover

The host tells the page it is headless through `harness_config`.
What this tier cannot judge is skipped by name, with the reason, in the result:

- The camera. The self-test skips `latePhoto` and `latePhotoLine` ("on the Mac only").
- Timing. Playwright's WebKit lays out a long lesson slower than WKWebView.
  The self-test runs `longLesson` and keeps its numbers, but does not judge its time limit.
- The page's memory, which the window reads from the WebKit process.
  `visuals-locked.mjs` skips its memory checks; a growing picture must still be stopped.
- A worker's own error words. `visuals-locked.mjs` does not judge the words of a block that is not a script.

Not covered at all:

- Native menus, the menu bar and their keys. A script that clicks a menu uses its fallback.
- Window size and place as AppKit sets them. `frame` sets the page's viewport.
- The real `visual://` and `firstframe://` schemes, the WKWebView process, and painting on the GPU.
- Focus and keys as macOS delivers them. The drive ops send synthetic events in both.

## Why the real window still gates a merge

This tier is for iteration: it is fast, quiet and runs in parallel.
It failed on the same checks as the real window for the page faults it was tried on.
It cannot see faults in Tauri, AppKit, the schemes or painting, nor timing as the learner feels it.
So run the real window's self-test and picture scripts once before a merge.
