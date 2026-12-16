import type { News } from "./known";

export type Going = { with: (news: News | null) => void; ended: (answered: boolean) => void };

export function pictureGoing(): Going {
  let going: News | null = null;
  return {
    with: (news) => {
      going = news;
    },
    ended: (answered) => {
      const was = going;
      going = null;
      if (was && answered) was.told();
    },
  };
}
