import { useMemo, useState } from "react";

import { api } from "../bridge";
import type { Role } from "../lesson";
import { addMaterial } from "../shell";
import { useStable } from "../stable";
import { fileName } from "../words";

const KINDS = /\.(jpe?g|png|heic|heif|tiff?|webp|bmp|pdf)$/i;
const groupOf = (role: Role) => (role === "answer" ? "working" : "attached");

function pastedName(file: File): string {
  if (file.name && file.name !== "image.png") return file.name;
  return `Pasted ${new Date().toTimeString().slice(0, 5).replace(":", ".")}.${file.type.split("/")[1] ?? "png"}`;
}

export type FilesOnTheWay = { saving: Role[]; pick: (role: Role) => void; paste: (role: Role, pictures: File[]) => void };

type Given = {
  folder: string;
  tab: string;
  front: Role;
  onSaved: (role: Role, saved: string[]) => void;
  onMissed: (role: Role) => void;
  onNote: (text: string) => void;
};

export function useAttaching({ folder, tab, front, onSaved, onMissed, onNote }: Given) {
  const [saving, setSaving] = useState<Role[]>([]);

  const save = useStable(async (role: Role, files: { name: string; keep: () => Promise<string> }[]) => {
    if (files.length === 0) return;
    setSaving((now) => [...now, role]);
    const saved: string[] = [];
    for (const { name, keep } of files) {
      await keep().then(
        (path) => saved.push(path),
        (problem: unknown) => onNote(`${name}: ${String(problem).replace(/^Error: /, "")}`),
      );
    }
    onSaved(role, saved);
    if (saved.length < files.length) onMissed(role);
    setSaving((now) => now.filter((_, at) => at !== now.indexOf(role)));
  });
  const savePaths = (role: Role, paths: string[]) => save(role, paths.map((path) => ({ name: fileName(path), keep: () => api.attach(path, groupOf(role), folder) })));
  const pick = useStable((role: Role) => void api.pickFiles().then((paths) => savePaths(role, paths), (problem: unknown) => onNote(String(problem))));
  const paste = useStable((role: Role, pictures: File[]) => {
    void save(role, pictures.map((file) => ({ name: pastedName(file), keep: () => api.attachBytes(pastedName(file), file, groupOf(role), folder) })));
  });
  const drop = (paths: string[]) => {
    const material = paths.filter((path) => !KINDS.test(path));
    void savePaths(front, paths.filter((path) => KINDS.test(path)));
    if (material.length > 0) void addMaterial(folder, () => api.addMaterial(material, folder), tab);
  };
  const files = useMemo<FilesOnTheWay>(() => ({ saving, pick, paste }), [saving]);
  return { files, drop };
}
