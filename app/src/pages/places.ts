import { useState, type FocusEvent } from "react";

export function usePlacesFocus() {
  const [within, setWithin] = useState(false);
  return {
    className: within ? "places within" : "places",
    onFocus: () => setWithin(true),
    onBlur: (event: FocusEvent<HTMLElement>) => {
      if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setWithin(false);
    },
  };
}
