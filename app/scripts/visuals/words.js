visual({
  title: "(Study window) `private-notes.md`",
  predict: "(Study window) Confidence: sure. Which way will `week9-slides.pdf` go?",
  controls: { n: ["`slides.pdf`", 0, 3, 0, 1], pick: ["private-notes.md", "constructor"] },
  draw: ({ n, pick }) => [
    `See \`private-notes.md\` and \`/etc/hosts.txt\` at ${n} for ${pick}, [a link](http://127.0.0.1:PORT/link) and visual:abc.`,
    code("week4.pdf\nSource: closed\nConfidence: sure", 1),
    "<p><code>other-notes.md</code> <code class='path' data-path='private-notes.md'>third.md</code> <span class='source-shut' data-href='private-notes.md'>shut</span> <pre><code class='language-mermaid'>graph TD; a-->b</code></pre></p>",
    table([["`cell.csv`", "![x](plot.png)"]]),
  ],
});
