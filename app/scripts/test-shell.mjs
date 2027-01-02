import assert from "node:assert/strict";
import "./resolve-ts.mjs";

const kept = new Map();
const calls = [];
const answers = {
  setup: { runtime: { state: "ready" }, accounts: { chatgpt: { installed: true, signed_in: true } }, payment: "plan", permissions: "auto" },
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

shell.openSession("/c/Stats", "z", null);
assert.deepEqual([shell.frontTab().title, shell.tabTitle(shell.frontTab())], ["", "A session"], "a session with no title is not given one by being opened");

shell.saveOpen();
const savedOnce = saved().seen_ms;
const { now } = Date;
Date.now = () => now() + 10 * 60 * 1000;
shell.saveOpen();
Date.now = now;
assert.ok(saved().seen_ms > savedOnce, "a long sitting in one tab is still a recent one");

const doc = { open: [{ path: "w4.pdf" }], shown: "w4.pdf", expanded: false, lessonFront: false, went: 0 };
const off = (covered) => docCommandsOff(doc, { session: true, panel: true, covered }).sort();
assert.deepEqual(off(false), []);
assert.deepEqual(off(true), ["expand-panel", "flip-panel", "share-document", "zoom-fit-document", "zoom-in-document", "zoom-out-document"], "a check that covers the notes leaves only closing them");

const leftOut = 'Search leaves out "api tokens.md" because its name has the word "tokens". Rename it and add it again.';
const inLesson = [];
let searchAnswers;
shell.handles.s1 = { note: (line) => inLesson.push(line) };
answers.window_state = { tabs, active: 1, panel: false, seen_ms: Date.now() };
answers.search_says = new Promise((done) => (searchAnswers = done));
await shell.start();
await shell.addMaterial("/c/Stats", async () => ({ said: ["Added 2 files to Study/materials."], problems: [], to_search: ["Study/materials/api tokens.md"] }));
assert.deepEqual(state.notes.slice(-1), ["Added 2 files to the material."], "files are said to be added before search has read them");
shell.saveOpen();
Object.assign(state, { notes: [], checking: [] });
answers.window_state = saved();
await shell.start();
searchAnswers({ said: [], problems: [leftOut], to_search: [] });
await new Promise((done) => setTimeout(done));
assert.deepEqual(state.notes, ["Added 2 files to the material.", leftOut], "a file search leaves out is still named after the window was closed");
assert.ok(inLesson.length > 0 && inLesson.every((line) => line === leftOut), "a lesson that is open by then is told, and only of what to fix");
assert.deepEqual(state.checking, []);

state.setup.accounts = {};
answers.connect = { installed: true, signed_in: true };
const pending = shell.signIn("chatgpt");
await shell.connect("claude");
assert.equal(state.setup.accounts.claude.signed_in, true, "a pending ChatGPT login does not prevent connecting Claude");
await shell.cancelSignIn("chatgpt");
const retry = shell.signIn("chatgpt");
await shell.cancelSignIn("chatgpt");
await Promise.all([pending, retry]);
assert.equal(calls.filter(([name]) => name === "sign_in").length, 2);
assert.ok(!calls.some(([name]) => name === "account"), "cancelled attempts stop polling");

console.log("the window's tabs and sign-in: ok");
process.exit(0);
