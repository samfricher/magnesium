const wrong = [
  () => "fine",
  () => ({ kind: "plot", layers: 3 }),
  () => ({ kind: "plot", x: "left", y: null, layers: [{ layer: "curve", points: "points", label: { a: 1 } }] }),
  () => ({ kind: "graph", nodes: "nodes", edges: 4 }),
  () => ({ kind: "graph", nodes: [null], edges: [{ from: "a", to: "b" }] }),
  () => ({ kind: "tree", root: 7 }),
  () => ({ kind: "table", rows: [[{ text: { a: 1 } }], 3] }),
  () => ({ kind: "stack", items: { a: 1 } }),
  () => ({ kind: "text", text: { a: 1 } }),
  () => ({ kind: "code", text: [1, 2], line: {} }),
  () => ({ kind: "tape", cells: "cells", head: "x" }),
  () => plot({ x: [0, 1] }, path(Array.from({ length: 200000 }, (_, n) => [n / 200000, 1]))),
  () => "word ".repeat(100000),
  () => {
    let deep = { kind: "box", title: "x", pieces: [{ kind: "text", text: "x" }] };
    for (let n = 0; n < 2000; n++) deep = { kind: "box", title: "x", pieces: [deep] };
    return deep;
  },
];
visual({ title: "Wrong shapes", controls: { n: [0, wrong.length - 1, 0, 1] }, draw: ({ n }) => [wrong[n]()] });
