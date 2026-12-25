import { api } from "../bridge";
import { useStable } from "../stable";
import type { ComposerHandle } from "./Composer";

const KINDS = /\.(jpe?g|png|heic|heif|tiff?|webp|bmp|pdf)$/i;
const groupOf = (working: boolean) => (working ? "working" : "attached");

type Given = {
  folder: string;
  boxInFront: () => ComposerHandle | null;
  toWorking: () => boolean;
  onNote: (text: string) => void;
};

export function useAttaching({ folder, boxInFront, toWorking, onNote }: Given) {
  const onPick = useStable(() => api.pickFiles());
  const onAttach = useStable(async (paths: string[], working: boolean) => {
    const saved: string[] = [];
    for (const path of paths) {
      try {
        saved.push(await api.attach(path, groupOf(working), folder));
      } catch (problem) {
        onNote(`${path.split("/").pop()}: ${String(problem).replace(/^Error: /, "")}`);
      }
    }
    return saved;
  });
  const onPasteImage = useStable((name: string, bytes: Uint8Array, working: boolean) => api.attachBytes(name, bytes, groupOf(working), folder));

  const drop = (paths: string[]) => {
    const own = paths.filter((path) => KINDS.test(path));
    const material = paths.filter((path) => !KINDS.test(path));
    if (own.length > 0) {
      const saving = onAttach(own, toWorking());
      const box = boxInFront();
      if (box) box.expect(saving, own.length);
      else void saving.then((saved) => boxInFront()?.add(saved));
    }
    if (material.length > 0) {
      void api.addMaterial(material, folder).then(
        (added) => added.lines.forEach(onNote),
        (problem) => onNote(String(problem)),
      );
    }
  };

  return { drop, tools: { onPick, onAttach, onPasteImage } };
}
