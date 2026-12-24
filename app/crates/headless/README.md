# mg-headless

The window's pages, served to a headless WebKit instead of the desktop window. Nothing opens on the screen.

    mg-headless --dist <the built pages> [--port <port>]

It prints the address to open, and the address its pictures come from. `app/scripts/headless-host.mjs` starts it and opens the page; the scripts beside that file use it.

It runs the same `mg-core` as the window, so lessons, marks and files behave the same. `src/shim.js` stands in for Tauri inside the page: a command is posted to `/__headless/ask`, and answers and events come back on `/__headless/events`. Only a page this program served may use either.

What the desktop window does itself has a stand-in here, in `STAND_INS` in `src/commands.rs`: menus, glass, camera, sharing, opening links, showing and closing. `MAGNESIUM_HEADLESS_NOTED` names a file that gets a line for each link opened and each file shared. `MAGNESIUM_HEADLESS_PICK` is the path a file dialog answers with. `MAGNESIUM_APP_FOLDER` names the course to open at the start.

Not covered here: everything in `src-tauri/`, the `visual://`, `firstframe://` and `ipc:` schemes, focus and keys as macOS delivers them, and painting on the GPU.
