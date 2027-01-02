import { useRef, useState, type RefObject } from "react";

import { docsOf, keepDocs, useDocs, withClosed, withOpened, type Docs } from "../docs";
import type { SourceRef } from "../sources";
import { useStable } from "../stable";
import { change, useShell } from "../state";
import type { Cited, DocHandle } from "./DocView";

const AFTER_DRAWN_MS = 100;

type Given = {
  docsKey: string;
  root: RefObject<HTMLElement>;
  active: boolean;
  visible: boolean;
  covered: boolean;
  show: () => void;
  toPage: () => void;
};

export type DocsBeside = {
  docsKey: string;
  docs: Docs;
  find: Cited | null;
  filling: boolean;
  picking: boolean;
  view: { current: DocHandle | null };
  set: (change: Partial<Docs>) => void;
  pick: (picking: boolean) => void;
  open: (source: SourceRef) => void;
  close: (path: string) => void;
  toLesson: () => boolean;
  command: (name: string) => void;
};

export function useDocsBeside({ docsKey, root, active, visible, covered, show, toPage }: Given): DocsBeside {
  const docs = useDocs(docsKey);
  const [find, setFind] = useState<Cited | null>(null);
  const picking = useShell().overlay?.kind === "document" && active;
  const pick = (picks: boolean) => change({ overlay: picks ? { kind: "document" } : null });
  const view = useRef<DocHandle | null>(null);

  const set = useStable((change: Partial<Docs>) => keepDocs(docsKey, change));
  const filling = docs.expanded && !docs.lessonFront && !covered;
  const inPanel = () => root.current?.querySelector(".panel.side")?.contains(document.activeElement) === true;
  const goTo = (doc: boolean) => window.setTimeout(() => (doc ? !covered && view.current?.focus() : toPage()), AFTER_DRAWN_MS);

  const open = useStable((source: SourceRef) => {
    set(withOpened(docsOf(docsKey), source.path, source.page));
    setFind(source.find ? { path: source.path, text: source.find } : null);
    show();
  });
  const close = useStable((path: string) => {
    const left = withClosed(docs, path);
    if (inPanel()) goTo(left.shown !== null);
    set(left);
  });
  const toLesson = () => {
    const front = visible && filling;
    if (front) set({ lessonFront: true });
    if (!front && !inPanel()) return false;
    toPage();
    return true;
  };
  const command = (name: string): void => {
    switch (name) {
      case "open-document":
        show();
        set({ lessonFront: false });
        return pick(true);
      case "expand-panel":
        show();
        if (covered) return;
        set({ expanded: !filling, lessonFront: false });
        return void goTo(!filling);
      case "flip-panel":
        if (visible && docs.expanded) set({ lessonFront: filling });
        else if (!visible) set({ lessonFront: false });
        show();
        return void goTo(visible && docs.expanded ? !filling : !visible || !inPanel());
      case "close-document":
        return docs.shown === null ? undefined : close(docs.shown);
      case "share-document":
        return root.current?.querySelector<HTMLElement>('[data-drive="share-document"]')?.click();
      case "zoom-in-document":
        return covered ? undefined : view.current?.zoom(1);
      case "zoom-out-document":
        return covered ? undefined : view.current?.zoom(-1);
      case "zoom-fit-document":
        return covered ? undefined : view.current?.zoom(0);
    }
  };
  return { docsKey, docs, find, filling, picking, view, set, pick, open, close, toLesson, command };
}
