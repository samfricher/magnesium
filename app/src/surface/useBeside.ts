import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";

import { docsOf, isVisual, keepDocs, moveDocs, onLooked, sessionDocsKey, tellLooked, withClosed, withOpened, type Docs } from "../docs";
import { fromMemory, linksOpenBeside, lookedAt, sourceOf, turnMemory, type SessionState } from "../lesson";
import type { OpenTask } from "../openTask";
import { flushPlaces, keepPlace, placeOf, type Memory } from "../prefs";
import type { SourceRef } from "../sources";
import { useLatest, useMoved, useStable } from "../stable";
import type { Core, Paper } from "../types";
import { pictureAt } from "../visual/store";
import type { MemoryControl } from "./AnswerRow";
import type { Cited, DocHandle } from "./DocView";

type Given = {
  api: Core;
  folder: string;
  session: string | null;
  tab: string;
  place: string;
  active: boolean;
  panel: boolean;
  papers: Paper[];
  state: SessionState;
  task: OpenTask | null;
  reply: string;
  inLesson: boolean;
  settled: boolean;
  box: RefObject<HTMLElement>;
  toWords: () => void;
  onNote: (text: string) => void;
  onShowPanel: () => void;
  onDocsChange: () => void;
};

export function useBeside(given: Given) {
  const { api, folder, active, panel, place, state, task, inLesson, onShowPanel, toWords } = given;

  const key = sessionDocsKey(folder, given.session, given.tab);
  const [docs, drawDocs] = useState<Docs>(() => docsOf(key));
  const docsNow = useLatest(docs);
  useMoved(key, moveDocs);
  const setDocs = useStable((next: Docs) => {
    docsNow.current = next;
    drawDocs(next);
    keepDocs(key, next);
    given.onDocsChange();
  });

  const [cited, setCited] = useState<{ find: Cited | null; goTo: number }>({ find: null, goTo: 0 });
  const [picking, setPicking] = useState(false);
  useEffect(() => {
    if (!active) setPicking(false);
  }, [active]);
  const view = useRef<DocHandle | null>(null);

  const papers = given.papers.map((paper) => paper.path).join("\0");
  const isPaper = useCallback((path: string) => papers.split("\0").includes(path) || /(^|\/)papers?\//i.test(path), [papers]);

  const [kept, drawKept] = useState<Memory | null>(() => placeOf(place).memory);
  const keptNow = useLatest(kept);
  const keepMemory = (next: Memory | null) => {
    keptNow.current = next;
    drawKept(next);
    keepPlace(place, { memory: next });
    flushPlaces();
  };
  const text = task?.text ?? null;
  useEffect(() => {
    if (given.settled && text !== null && kept !== null && kept.task !== text) keepMemory(null);
  }, [given.settled, kept, text]);
  const looked = useStable(() => {
    const next = task ? lookedAt(task, keptNow.current) : null;
    if (next !== null && next !== keptNow.current) keepMemory(next);
  });
  useEffect(() => onLooked(folder, looked), [folder]);

  const on = fromMemory(task, kept);
  const practice = task?.check === true && !on;
  const turn = useStable((next: boolean) => task && keepMemory(turnMemory(task, keptNow.current, next)));
  const memory = useMemo<MemoryControl | null>(() => (text === null ? null : { on, practice, turn }), [text === null, on, practice]);

  const { shown } = docs;
  const drawnInReply = shown !== null && isVisual(shown) && given.reply.includes(pictureAt(shown)?.source ?? shown);
  const material = inLesson && shown !== null && !isPaper(shown) && !drawnInReply;
  const closed = on && material;
  const covered = closed && panel;
  const looking = material && !on && panel && active && task?.known === true;
  useEffect(() => {
    if (looking) tellLooked(folder);
  }, [looking, text, folder]);

  const fills = docs.expanded && (docs.lessonFront || !covered);
  useEffect(given.onDocsChange, [fills, covered]);

  const onSource = useStable((source: SourceRef) => {
    if (isVisual(source.path)) {
      const others = docsNow.current.open.filter((doc) => !isVisual(doc.path));
      setDocs(withOpened({ ...docsNow.current, open: others }, source.path, null));
      return onShowPanel();
    }
    void api.source(source.path, folder).then(
      () => {
        setDocs(withOpened(docsNow.current, source.path, source.page));
        setCited(({ goTo }) => ({ find: source.find ? { path: source.path, text: source.find } : null, goTo: goTo + 1 }));
        onShowPanel();
      },
      (problem) => given.onNote(String(problem)),
    );
  });

  const later = (run: () => void, ms: number) => window.setTimeout(run, ms);
  const toDoc = useStable(() => {
    if (!covered) view.current?.focus();
  });
  const toDocOr = (doc: boolean) => (doc ? toDoc() : toWords());
  const expand = (expanded: boolean) => {
    setDocs({ ...docsNow.current, expanded, lessonFront: false });
    later(() => toDocOr(expanded), 80);
  };
  const inPanel = () => given.box.current?.querySelector(".panel.side")?.contains(document.activeElement) === true;

  const flip = () => {
    if (!panel) {
      onShowPanel();
      setDocs({ ...docs, lessonFront: false });
      for (const ms of [80, 400, 1200]) later(toDoc, ms);
    } else if (docs.expanded && (!covered || docs.lessonFront)) {
      setDocs({ ...docs, lessonFront: !docs.lessonFront });
      later(() => toDocOr(docs.lessonFront), 60);
    } else toDocOr(!inPanel());
  };
  const close = (path: string) => {
    const hadKeys = document.activeElement?.closest(".panel.side") != null;
    const left = withClosed(docs, path);
    setDocs(left);
    if (hadKeys) later(() => toDocOr(left.shown !== null), 120);
  };
  const command = (name: string): boolean => {
    switch (name) {
      case "expand-panel":
        if (!panel) onShowPanel();
        if (!closed) expand(!docs.expanded || docs.lessonFront);
        return true;
      case "flip-panel":
        flip();
        return true;
      case "close-document":
        if (shown) close(shown);
        return shown !== null;
      case "share-document":
        given.box.current?.querySelector<HTMLElement>('[data-drive="share-document"]')?.click();
        return true;
      case "open-document":
        if (!panel) onShowPanel();
        if (docs.expanded && docs.lessonFront) setDocs({ ...docs, lessonFront: false });
        setPicking(true);
        return true;
      case "zoom-in-document":
      case "zoom-out-document":
      case "zoom-fit-document":
        if (covered) return true;
        view.current?.zoom(name === "zoom-in-document" ? 1 : name === "zoom-out-document" ? -1 : 0);
        return view.current !== null;
    }
    return false;
  };
  const lessonToFront = (): boolean => {
    if (!panel || !docs.expanded || docs.lessonFront || covered) return false;
    setDocs({ ...docs, lessonFront: true });
    return true;
  };

  return {
    docs,
    docsDrawn: fills === docs.expanded ? docs : { ...docs, expanded: false },
    fills,
    covered,
    inPanel,
    lessonToFront,
    command,
    onSource,
    isPaper,
    linksOpen: linksOpenBeside(state, on),
    source: sourceOf(task, kept),
    memory,
    panel: {
      docs,
      goTo: cited.goTo,
      find: cited.find,
      expanded: fills,
      onDocs: setDocs,
      onExpand: expand,
      handle: (found: DocHandle | null) => void (view.current = found),
      picking: picking && active,
      onPicking: setPicking,
      memory: covered ? memory : null,
    },
  };
}
