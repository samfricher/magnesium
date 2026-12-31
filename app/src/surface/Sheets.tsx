import { useState } from "react";

import { api } from "../bridge";
import { addMaterial } from "../shell";
import { change } from "../state";
import { withoutPaths } from "../words";
import { Modal } from "./Layer";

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
  const onKey = (event: React.KeyboardEvent): boolean => {
    const keep = event.key === "Enter" && event.metaKey && text.trim() !== "";
    if (keep) void keepIt();
    return keep;
  };
  return (
    <Modal name="Paste text as material" className=" sheet paste" onClose={close} onKey={onKey}>
      <p className="sheet-name">Text to keep with the material</p>
      <textarea className="paste-field" value={text} placeholder="Paste here" onChange={(event) => setText(event.target.value)} />
      {failed && (
        <p className="record note" role="alert">
          {failed}
        </p>
      )}
      <p className="layer-keys">⌘↩ keep it   esc close</p>
    </Modal>
  );
}
