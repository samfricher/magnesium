import { useEffect, useRef } from "react";

export function useTimer(): (run: () => void, ms: number) => void {
  const timer = useRef<number>();
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return (run, ms) => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(run, ms);
  };
}
