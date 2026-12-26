import { useEffect, useState } from "react";

export const loadSession = () => import("./surface/Session");
export const loadSettings = () => import("./pages/Settings");
export const loadSide = () => import("./surface/SidePanel");

export function useKit<Kit>(load: () => Promise<Kit>, wanted: boolean): Kit | null {
  const [kit, setKit] = useState<Kit | null>(null);
  useEffect(() => {
    if (wanted) void load().then((found) => setKit(() => found));
  }, [wanted]);
  return kit;
}
