import { memo, useEffect, useMemo, useState } from "react";

import { inlineHtml, loadFullInline, waitsForFull } from "../inline";

export const Line = memo(function Line({ text, className }: { text: string; className?: string }) {
  const [drawn, setDrawn] = useState(0);
  const waits = waitsForFull(text);
  useEffect(() => {
    if (!waits) return;
    let alive = true;
    void loadFullInline().then(() => alive && setDrawn((n) => n + 1));
    return () => {
      alive = false;
    };
  }, [waits, text]);
  const html = useMemo(() => inlineHtml(text), [text, drawn, waits]);
  return <span className={className ? `line ${className}` : "line"} dangerouslySetInnerHTML={{ __html: html }} />;
});
