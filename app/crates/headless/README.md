# mg-headless

The window's pages, served to a headless WebKit instead of a Tauri window.

The host is a small program over the same `mg-core` the window uses.
It serves the built pages over HTTP on 127.0.0.1, with a stand-in for `__TAURI_INTERNALS__`.
Every window command goes over one WebSocket.

## Run it

Everything, two copies of each, all at once:

    sh app/scripts/check.sh --headless

That runs the window's self-test, `visuals.mjs`, `visuals-use.mjs` and `visuals-locked.mjs`.
A number after it sets the copies: `--headless 1` is the lightest.

One of them, from `app/`:

    node scripts/headless.mjs selftest --copies 4 --runs <scratch dir>
    node scripts/headless.mjs script visuals.mjs --copies 4 --runs <scratch dir>

One part of one of them, from a fresh start, with what it needs set up by the shortest path:

    node scripts/headless.mjs selftest --list
    node scripts/headless.mjs selftest --only what-the-window-saw --runs <scratch dir>
    node scripts/headless.mjs script visuals-use.mjs --only reopen --runs <scratch dir>

The self-test's report gives the time each part took, and every wait of a second or more.

Headless runs set `MAGNESIUM_TEST_CLOCK=0.1`: the product's own timers (the mark looks, the typing pause) and the stand-in tutor's waits run at a tenth of their length, never under 300 ms.
A picture's 12 s idle stop is not scaled: `visuals-locked.mjs` looks again 1.5 s after a picture is drawn and needs the same worker.
The core honours it only under the self-test or the drive harness; a normal launch ignores it. `--real-time` runs them at full length.
The real window's self-test (`check.sh --window`) runs in real time, so the install gate meets the timers as the learner does.

Each run builds the host, the pages and the runtime first, so nothing stale is run.
The pages go into a folder of the run, not into `dist`.
`--host`, `--dist` and `--runtime` name a ready-made one instead, and the last line says so.
A copy that fails keeps its folder; `--keep` keeps them all.
Nothing opens on the screen, and each copy has its own home and port.

WebKit comes with Playwright: `npx playwright-core install webkit`, from `app/`.

## What is the same as the window, and what is not

- Commands that only ask the core are one table, `mg_core::commands::SHARED`. Both hosts answer from it.
- Commands that need the window itself (menus, glass, camera, share, open, show and close) are native there.
  `STAND_INS` in `src/commands.rs` lists them all. A test fails when the two lists part.
- The page's security policy is read from `src-tauri/tauri.conf.json`, with this host's addresses in place of the window's schemes.
  The host refuses to start when that policy names a scheme it has no stand-in for.
- The picture frame, its script and its policy come from `mg_core::visual` in both.
- The pages are the shipped ones. The host puts its own address in place of `visual://localhost/` and `firstframe://localhost/` as it serves them.

So the policies are tested here only with HTTP addresses.
**The real `visual://`, `firstframe://` and `ipc:` schemes are tested in the real window and nowhere else.**

## What it does not cover

Skipped by name, with the reason, in every result:

- The camera.
- The time limit of the self-test's long lesson. Playwright's WebKit lays it out slower than WKWebView. The numbers are kept.
- The page's memory, and that a growing picture is stopped by it. Only the window can read the WebKit process's memory.
- The words a block that is not a script fails with. Playwright's WebKit gives none.

Not covered at all:

- Anything in `src-tauri/`: menus, the menu bar and its keys, window size and place, the schemes.
- Painting on the GPU, and the launch picture.
- Focus and keys as macOS delivers them.

`visuals-use.mjs` fails when a frame takes over 100 ms. Eight copies of it at once can trip that on a busy Mac; two do not.

## The real window still gates a merge

Use this for every iteration: it is quiet and runs in parallel.
Then run the real window once before a merge: `sh app/scripts/check.sh --window`, and the picture scripts when pictures changed.
