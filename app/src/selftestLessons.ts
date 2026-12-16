export type SetUpLesson = { session: string; title: string };

export type LessonWindow = {
  open: () => boolean;
  inFront: () => SetUpLesson | null;
  reopen: (lesson: SetUpLesson) => void;
  start: () => void;
  close: () => void;
  answered: () => boolean;
  until: (what: string, test: () => boolean, limitMs?: number) => Promise<void>;
};

export function setUpLessons(on: LessonWindow) {
  let lesson: SetUpLesson | null = null;
  const inLesson = async () => {
    if (!on.open()) {
      if (lesson) on.reopen(lesson);
      else on.start();
      await on.until("a session's tab", on.open, 5000);
      await on.until("the first reply", on.answered);
    }
    if (lesson === null) {
      await on.until("the lesson's name in its tab", () => on.inFront() !== null, 10_000);
      lesson = on.inFront();
    }
    return lesson!;
  };
  const noneOpen = async () => {
    if (!on.open()) return;
    on.close();
    await on.until("the set-up lesson's tab to close", () => !on.open(), 10_000);
  };
  const keptLesson = async () => {
    if (lesson === null || on.open()) {
      await inLesson();
      await noneOpen();
    }
    return lesson!;
  };
  return { inLesson, keptLesson, noneOpen };
}
