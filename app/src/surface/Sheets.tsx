import { useState } from "react";

import { api } from "../bridge";
import { addMaterial } from "../shell";
import { change } from "../state";

export function PasteSheet({ folder }: { folder: string }) {
  const [text, setText] = useState("");
  const close = () => change({ overlay: null });
  const onKeyDown = (event: React.KeyboardEvent) => {
    const keep = event.key === "Enter" && event.metaKey && text.trim() !== "";
    if (!keep && event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    close();
    if (keep) void addMaterial(() => api.addPastedText(text, folder));
  };
  return (
    <>
      <div className="scrim" onMouseDown={close} />
      <div className="layer sheet paste" role="dialog" aria-modal="true" aria-label="Paste text as material">
        <p className="sheet-name">Text to keep with the material</p>
        <textarea autoFocus className="paste-field" value={text} placeholder="Paste here" onChange={(event) => setText(event.target.value)} onKeyDown={onKeyDown} />
        <p className="layer-keys">⌘↩ keep it   esc close</p>
      </div>
    </>
  );
}
