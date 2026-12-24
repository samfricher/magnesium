import { useState } from "react";

import { keyName, type KeyAction } from "../prefs";
import { frontTab, run } from "../shell";
import { change, useShell } from "../state";
import { displayName } from "../words";
import { Layer, type Row } from "./Layer";

export function Commands() {
  const { prefs, spaces, panel } = useShell();
  const [switching, setSwitching] = useState(false);
  const close = () => change({ overlay: null });
  const act = (command: string, arg?: string) => () => {
    close();
    run(command, arg);
  };
  const row = (command: KeyAction, label: string, text: string, drive?: string): Row => ({ id: command, label, text, hint: keyName(prefs.keys[command]), drive, run: act(command) });
  if (switching) {
    const rows = spaces.map((space): Row => {
      const name = displayName(space.name);
      return { id: space.folder, thing: true, label: name, text: `${space.name} ${name}`, drive: `switch-${name}`, run: act("go", space.folder) };
    });
    rows.push(row("open-workspace", "Open a folder…", "open folder choose another"));
    return <Layer key="switch" name="Switch space" placeholder="A space" rows={rows} onClose={close} />;
  }
  const inSession = frontTab().kind === "session";
  const rows = [
    row("home", "Home", "home start spaces workspaces library", "command-home"),
    { id: "switch", label: "Switch space…", text: "switch space workspace course folder open another go", drive: "command-switch", run: () => setSwitching(true) },
    row("new-tab", "New tab", "new tab home", "command-new-tab"),
    row("new-session", "New session", "new session lesson start", "command-new-session"),
    inSession && row("model", "Model and effort…", "model effort opus sonnet haiku fable claude change switch", "command-model"),
    inSession && row("close-session", "Close session", "close session stop end tab", "command-close-session"),
    row("settings", "Settings", "settings preferences font size colour keys engine", "command-settings"),
    inSession && row("plan", panel ? "Hide plan" : "Show plan", "plan show hide panel tasks documents", "command-plan"),
  ];
  return <Layer key="commands" name="Commands" placeholder="A command" rows={rows.filter((each) => each !== false)} onClose={close} />;
}
