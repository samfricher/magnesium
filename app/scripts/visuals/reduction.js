const clauses = [["x", "y", "¬z"], ["¬x", "y", "z"], ["¬x", "¬y", "z"]];
const against = (a, b) => a === `¬${b}` || b === `¬${a}`;
const nodes = clauses.flatMap((clause, c) => clause.map((lit, i) => ({ id: `${c}${i}`, label: lit, c, lit, at: [c * 1.5 + (i === 1 ? 0.5 : 0), i * 0.9 + (c === 1 ? 0.35 : 0)] })));
const inside = clauses.flatMap((_, c) => [[0, 1], [1, 2], [0, 2]].map(([i, j]) => [`${c}${i}`, `${c}${j}`]));
const conflicts = nodes.flatMap((a) => nodes.filter((b) => a.c < b.c && against(a.lit, b.lit)).map((b) => [a.id, b.id]));
const truth = { x: true, y: true, z: true };
const holds = (lit) => (lit.startsWith("¬") ? !truth[lit.slice(1)] : truth[lit]);
const picked = clauses.map((clause, c) => `${c}${clause.findIndex(holds)}`);

const steps = [
  ["An instance of 3SAT: a formula $\varphi$ with $k = 3$ clauses. We must build a graph $G$ from it.", 0],
  ["One node for each literal in each clause, so $3k = 9$ nodes.", 1],
  ["Join the three literals of a clause. An independent set can now take **at most one** node from each.", 2],
  ["Join every literal to its negation. An independent set can never hold both $x$ and $\neg x$.", 3],
  ["Take the assignment $x = y = z = 1$. One true literal from each clause gives $3$ nodes with no edge between them.", 4],
  ["So $\varphi$ is satisfiable exactly when $G$ has an independent set of size $k$: $\langle\varphi\rangle \mapsto \langle G, 3\rangle$ is the reduction.", 4],
];

visual({
  title: "3SAT $\leq_p$ INDEPENDENT-SET, one step at a time",
  steps,
  draw({ step }) {
    const [words, stage] = steps[step];
    const shown = [
      ...(stage >= 2 ? inside.map(([a, b]) => [a, b, { on: stage === 2 }]) : []),
      ...(stage >= 3 ? conflicts.map(([a, b]) => [a, b, { on: stage === 3, dashed: true, tone: "second" }]) : []),
    ];
    return [
      words,
      "$\varphi = (x \vee y \vee \neg z) \wedge (\neg x \vee y \vee z) \wedge (\neg x \vee \neg y \vee z)$",
      stage >= 1 && graph({ directed: false, nodes: nodes.map((node) => ({ ...node, on: stage === 4 && picked.includes(node.id) })), edges: shown }),
    ];
  },
});
