import { useEffect, useState } from "react";

import { useStable } from "../stable";
import type { Core } from "../types";
import type { ComposerHandle } from "./Composer";

const KINDS = /\.(jpe?g|png|heic|heif|tiff?|webp|bmp|pdf)$/i;
const groupOf = (working: boolean) => (working ? "working" : "attached");

type Given = {
  api: Core;
  folder: string;
  active: boolean;
  boxInFront: () => () => ComposerHandle | null;
  toWorking: () => boolean;
  onNote: (text: string) => void;
};

export function useAttaching({ api, folder, active, boxInFront, toWorking, onNote }: Given) {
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

  const [camera, setCamera] = useState(false);
  const lookForCamera = useStable(() => {
    void api.cameraDevices().then(
      (devices) => setCamera(devices.length > 0),
      () => setCamera(false),
    );
  });
  useEffect(() => {
    if (!active) return;
    const later = window.setTimeout(lookForCamera, 1500);
    return () => window.clearTimeout(later);
  }, [active]);
  const takePhoto = useStable((at: { x: number; y: number }, working: boolean) => {
    const to = boxInFront();
    void api.takePhoto(at, groupOf(working), folder).then(
      (paths) => to()?.add(paths),
      (problem) => onNote(String(problem)),
    );
  });

  const drop = (paths: string[]) => {
    const own = paths.filter((path) => KINDS.test(path));
    const material = paths.filter((path) => !KINDS.test(path));
    if (own.length > 0) {
      const to = boxInFront();
      void onAttach(own, toWorking()).then((saved) => to()?.add(saved));
    }
    if (material.length > 0) {
      void api.addMaterial(material, folder).then(
        (added) => added.lines.forEach(onNote),
        (problem) => onNote(String(problem)),
      );
    }
  };

  return { drop, tools: { onPick, onAttach, onPasteImage, onTakePhoto: camera ? takePhoto : undefined, onMenuOpened: lookForCamera } };
}
