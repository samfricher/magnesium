const JOINS = "+−×÷⋅∘⊕⊗⊖⊙∪∩∧∨⊔⊓⋊∗⋆";
const SCRIPTED = new RegExp(`<(msub|msup|msubsup)><mo((?: stretchy="false"| lspace="[^"]*"| rspace="[^"]*")*)>(&lt;|&gt;|[=≠≤≥≦≧≪≫≡≢≈≃≅∼∝≺≻⪯⪰⊂⊃⊆⊇⊑⊒∈∋⊢⊣⊨⊩⊧→←↔⇒⇐⇔↦↪↠⇝⇓↓⟶⟵⟷⟹⟸⟺⟼${JOINS}])</mo>`, "g");

export function closeScripts(drawn: string): string {
  let out = drawn;
  for (const found of [...drawn.matchAll(SCRIPTED)].reverse()) {
    const [whole, tag, given, sign] = found;
    const gap = JOINS.includes(sign) ? "0.2222em" : "0.2778em";
    let end = found.index;
    let depth = 0;
    for (const each of out.slice(found.index).matchAll(new RegExp(`<(/?)${tag}>`, "g"))) {
      depth += each[1] ? -1 : 1;
      if (depth > 0) continue;
      end = found.index + each.index + each[0].length;
      break;
    }
    const first = /^<math>(?:<mrow>)*$/.test(out.slice(0, found.index));
    const last = /^(?:<\/mrow>)*<\/math>$/.test(out.slice(end));
    const base = `<${tag}><mo${given.includes("stretchy") ? ' stretchy="false"' : ""} lspace="${first ? "0em" : gap}" rspace="0em">${sign}</mo>`;
    out = out.slice(0, found.index) + base + out.slice(found.index + whole.length, end) + (last ? "" : `<mspace width="${gap}"></mspace>`) + out.slice(end);
  }
  return out;
}
