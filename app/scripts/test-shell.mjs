import assert from "node:assert/strict";
import "./resolve-ts.mjs";

const kept = new Map();
const calls = [];
const answers = {
  initial_folder: null,
  window_state: null,
  workspaces: [
    { folder: "/c/Stats", name: "Stats", latest: { session: "a", opened_ms: 1, title: "Intervals" } },
    { folder: "/c/Algebra", name: "Algebra", latest: null },
  ],
};
globalThis.document = { documentElement: { dataset: {}, style: { setProperty() {}, removeProperty() {} } } };
globalThis.localStorage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value) };
globalThis.window = Object.assign(globalThis, {
  innerWidth: 1400,
  addEventListener() {},
  getComputedStyle: () => ({ fontSize: "17px" }),
  matchMedia: () => ({ matches: false, addEventListener() {} }),
  __TAURI_INTERNALS__: {
    transformCallback: () => 1,
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    invoke: async (command, args) => {
      calls.push([command, args]);
      return answers[command] ?? null;
    },
  },
});

const shell = await import("../src/shell.ts");
const { state } = await import("../src/state.ts");
const { loadPrefs } = await import("../src/prefs.ts");
const { docCommandsOff } = await import("../src/docs.ts");

const session = (key, folder, name) => ({ key, kind: "session", folder, session: name, title: name });
const home = (folder) => ({ key: `h${folder}`, kind: "home", folder });
const shown = () => state.tabs.map((tab) => `${tab.kind} ${tab.folder ?? "-"} ${tab.session ?? ""}`.trim());
const saved = () => calls.filter(([command]) => command === "set_window_state").at(-1)[1].value;

const tabs = [home("/c/Stats"), session("s1", "/c/Stats", "a"), session("s2", "/c/Gone", "b"), home("/c/Algebra"), session("s3", "/c/Algebra", "c")];
answers.window_state = { tabs, active: 4, panel: true, seen_ms: Date.now() - 60_000 };
await shell.start();
assert.deepEqual(shown(), ["home /c/Stats", "session /c/Stats a", "home /c/Algebra", "session /c/Algebra c"], "every tab comes back in its place, but for a space taken off the list");
assert.equal(shell.frontTab().session, "c");
assert.equal(state.panel, true);

shell.saveOpen();
answers.window_state = saved();
await shell.start();
assert.deepEqual([shown().length, shell.frontTab().session], [4, "c"], "what is saved is what comes back");

answers.window_state = { ...answers.window_state, seen_ms: Date.now() - 24 * 60 * 60 * 1000 };
await shell.start();
assert.deepEqual(shown(), ["home -", "session /c/Stats a", "session /c/Algebra c"], "a day later the lessons are still there, behind Home");
assert.equal(shell.frontTab().kind, "home");

shell.openSession("/c/Stats", "a", "Intervals");
assert.equal(state.tabs.length, 3, "a lesson that is open is not opened twice");
await shell.closeTab(state.active);
assert.deepEqual([shown(), shell.frontTab().kind], [["home -", "session /c/Algebra c"], "home"]);

shell.openSession("/c/Stats", "a", "Intervals");
shell.goWorkspace(null);
shell.openSettings();
await shell.closeTab("settings");
assert.equal(shell.frontTab().kind, "home", "closing Settings goes back to the tab its button names");

shell.saveOpen();
const savedOnce = saved().seen_ms;
const { now } = Date;
Date.now = () => now() + 10 * 60 * 1000;
shell.saveOpen();
Date.now = now;
assert.ok(saved().seen_ms > savedOnce, "a long sitting in one tab is still a recent one");

shell.prefer({ size: 21 });
assert.deepEqual([loadPrefs().size, loadPrefs().measure], [21, 66], "a chosen setting is kept and the rest stay usual");

const doc = { open: [{ path: "w4.pdf" }], shown: "w4.pdf", expanded: false, lessonFront: false };
const off = (covered) => docCommandsOff(doc, { session: true, panel: true, covered }).sort();
assert.deepEqual(off(false), []);
assert.deepEqual(off(true), ["expand-panel", "flip-panel", "share-document", "zoom-fit-document", "zoom-in-document", "zoom-out-document"], "a check that covers the notes leaves only closing them");

console.log("the window's tabs and settings: ok");
process.exit(0);
