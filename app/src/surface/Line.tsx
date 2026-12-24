import { memo, useMemo } from "react";

import { renderInline } from "../render";

export const Line = memo(function Line({ text }: { text: string }) {
  const html = useMemo(() => renderInline(text), [text]);
  return <span className="line" dangerouslySetInnerHTML={{ __html: html }} />;
});
