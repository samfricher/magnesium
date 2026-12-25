import { memo } from "react";

import { renderInline } from "../render";

export const Line = memo(function Line({ text }: { text: string }) {
  return <span className="line" dangerouslySetInnerHTML={{ __html: renderInline(text) }} />;
});
