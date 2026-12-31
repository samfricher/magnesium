import { useEffect, useLayoutEffect, useState, type RefObject } from "react";

import { keepPlace, placeOf } from "../prefs";
import { fromFootOf, readingSpot } from "../reading";
import { useStable } from "../stable";

const FOOT_SEEN = 48;

type Given = { view: RefObject<HTMLElement>; section: RefObject<HTMLElement>; place: string; active: boolean; inLesson: boolean; earlier: unknown };

export function useReading({ view, section, place, active, inLesson, earlier }: Given) {
  const [spot] = useState(() => readingSpot(() => view.current));
  const [away, setAway] = useState(false);

  const measure = () => {
    const foot = section.current?.querySelector<HTMLElement>(":scope > .foot");
    if (foot && view.current && view.current.clientHeight > 0) setAway(fromFootOf(view.current) > foot.offsetHeight - FOOT_SEEN);
  };
  const settle = useStable(() => {
    if (!active || !inLesson) return;
    spot.settle();
    measure();
  });
  const follow = useStable(() => {
    spot.follow();
    requestAnimationFrame(settle);
  });
  const onScroll = () => {
    if (!active || !inLesson || !view.current) return;
    spot.scrolled();
    keepPlace(place, spot.reader(view.current));
    measure();
  };

  useLayoutEffect(() => {
    if (!active || !inLesson) return;
    spot.restore(placeOf(place));
    measure();
  }, [active, inLesson]);
  useLayoutEffect(settle, [earlier]);
  useEffect(() => {
    if (!view.current || !section.current || !inLesson) return;
    const watch = new ResizeObserver(settle);
    watch.observe(section.current);
    watch.observe(view.current);
    return () => watch.disconnect();
  }, [inLesson]);

  return { away, follow, onScroll };
}
