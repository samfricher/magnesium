import { useState } from "react";

import { api } from "../bridge";
import { addMaterial } from "../shell";
import { change } from "../state";
import { withoutPaths } from "../words";

export function PasteSheet({ folder }: { folder: string }) {
  const [text, setText] = useState("");
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const close = () => {
    if (!saving) change({ overlay: null });
  };
  const keepIt = async () => {
    if (saving) return;
    setSaving(true);
    try {
      const added = await api.addPastedText(text, folder);
      change({ overlay: null });
      void addMaterial(folder, async () => added);
    } catch (problem) {
      setFailed(withoutPaths(String(problem).replace(/^Error: /, "")));
      setSaving(false);
    }
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    const keep = event.key === "Enter" && event.metaKey && text.trim() !== "";
    if (!keep && event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (keep) void keepIt();
    else close();
  };
  return (
    <>
      <div className="scrim" onMouseDown={close} />
      <div className="layer sheet paste" role="dialog" aria-modal="true" aria-label="Paste text as material">
        <p className="sheet-name">Text to keep with the material</p>
        <textarea autoFocus className="paste-field" value={text} placeholder="Paste here" onChange={(event) => setText(event.target.value)} onKeyDown={onKeyDown} />
        {failed && (
          <p className="record note" role="alert">
            {failed}
          </p>
        )}
        <p className="layer-keys">⌘↩ keep it   esc close</p>
      </div>
    </>
  );
}
