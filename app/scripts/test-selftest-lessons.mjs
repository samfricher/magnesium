import assert from "node:assert/strict";
import { setUpLessons } from "../src/selftestLessons.ts";

function fakeWindow() {
  const lessons = [];
  let front = null;
  let made = 0;
  const touch = (session) => {
    const at = lessons.findIndex((each) => each.session === session);
    const lesson = at === -1 ? { session, title: session } : lessons.splice(at, 1)[0];
    lessons.unshift(lesson);
    return lesson;
  };
  const on = {
    open: () => front !== null,
    inFront: () => (front ? { session: front.session, title: front.title } : null),
    reopen: (lesson) => (front = touch(lesson.session)),
    start: () => (front = touch(`lesson-${++made}`)),
    close: () => (front = null),
    answered: () => front !== null,
    until: async (what, test) => {
      if (!test()) throw new Error(`timed out waiting for ${what}`);
    },
  };
  const section = {
    opensAnother: (session) => {
      front = touch(session);
      front = null;
    },
    mostRecent: () => lessons[0]?.session ?? null,
    started: () => made,
  };
  return { on, section };
}

{
  const { on, section } = fakeWindow();
  const { inLesson, keptLesson } = setUpLessons(on);
  const first = await inLesson();
  on.close();
  section.opensAnother("selftest-long-lesson");
  assert.equal(section.mostRecent(), "selftest-long-lesson");
  assert.deepEqual(await keptLesson(), first, "a lesson another section opened since is not taken for the set-up lesson");
  assert.equal(on.open(), false);
  assert.deepEqual(await inLesson(), first, "the set-up lesson is the one opened again, not the most recent");
  assert.equal(section.started(), 1);
}

{
  const { on, section } = fakeWindow();
  const { keptLesson } = setUpLessons(on);
  section.opensAnother("selftest-long-lesson");
  const kept = await keptLesson();
  assert.notEqual(kept.session, "selftest-long-lesson", "with no set-up lesson yet, one is started rather than the most recent continued");
  assert.equal(on.open(), false);
  assert.deepEqual(await keptLesson(), kept);
  assert.equal(section.started(), 1);
}

{
  const { on } = fakeWindow();
  const { inLesson, keptLesson, noneOpen } = setUpLessons(on);
  on.start();
  const left = await inLesson();
  assert.equal(on.open(), true, "a lesson a section left open is used as it is");
  await noneOpen();
  assert.equal(on.open(), false, "a section that opens its own tab finds the set-up lesson closed");
  await noneOpen();
  await inLesson();
  assert.deepEqual(await keptLesson(), left);
  assert.equal(on.open(), false, "a kept lesson is closed");
}
