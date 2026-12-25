type Table = Record<string, string>;

const table = (...from: Table[]): Table => Object.assign(Object.create(null), ...from);
const swapped = (from: Table): Table => table(Object.fromEntries(Object.entries(from).map(([key, value]) => [value, key])));
const zip = (from: string, to: string): Table => table(Object.fromEntries(Array.from(from, (char, n) => [char, to[n]])));
const words = (list: string): Set<string> => new Set(list.split(" "));

const GREEK = table({
  alpha: "α", beta: "β", gamma: "γ", delta: "δ", epsilon: "ε", zeta: "ζ", eta: "η", theta: "θ", iota: "ι", kappa: "κ",
  lambda: "λ", mu: "μ", nu: "ν", xi: "ξ", pi: "π", rho: "ρ", sigma: "σ", tau: "τ", upsilon: "υ", phi: "φ", chi: "χ",
  psi: "ψ", omega: "ω", Gamma: "Γ", Delta: "Δ", Theta: "Θ", Lambda: "Λ", Xi: "Ξ", Pi: "Π", Sigma: "Σ", Phi: "Φ", Psi: "Ψ", Omega: "Ω",
});
const ROOTS = words("sqrt root");
const FUNCS = new Set([...ROOTS, ...words("sin cos tan sec csc cot asin acos atan arcsin arccos arctan sinh cosh tanh ln log exp max min")]);
const BIG = words("sum prod int lim");
const INFINITE = words("inf infinity oo");
const KEYWORDS = new Set([...BIG, ...INFINITE, "to", "from", "choose", "given"]);
const NAMED_FUNCS = "Pr Var Cov Corr SD SE Bias Bin Exp Poisson Geom Unif Normal Bern";
const UPRIGHT = words(`MSE SSE SST SSR SS MS CI df ${NAMED_FUNCS}`);
const APPLIES = words(`f g h F G P E L M N Phi phi Gamma ${NAMED_FUNCS}`);
const STOP = words(
  "am an as at be by do go he if in is it me my no of ok on or so up us we hi ha oh ah um eh yo ya id ie eg vs that what chat yes idk why how the and not cm mm km kg ml hr ft lb oz",
);
const COUNTED = words("page pages pp p question q part step week chapter section slide problem exercise lecture version attempt try");
const NEVER = words("N/A n/a I/O 24/7 w/o and/or");
const DATE = /^\d{1,4}\/\d{1,2}\/\d{2,4}$/;

const MARK_OF = table({ bar: "̄", hat: "̂", tilde: "̃", dot: "̇", vec: "⃗" });
const MARKS = table(swapped(MARK_OF), { "̅": "bar" });
const ACCENTS = Object.keys(MARK_OF);
const ACCENTED = new RegExp(`^(.+)(${ACCENTS.join("|")})$`);
const RAISED = zip("⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻ⁿⁱ", "0123456789+-ni");
const LOWERED = zip("₀₁₂₃₄₅₆₇₈₉₊₋ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ", "0123456789+-aehijklmnoprstuvx");

const TYPED = table({ "<=": "≤", ">=": "≥", "!=": "≠", "+-": "±", "->": "→", "~~": "≈" });
const BUILT_WORDS = table(GREEK, { sqrt: "√", prod: "∏", int: "∫", inf: "∞", infinity: "∞", oo: "∞" });

export type MathsFound = { tex: string; type: string | null; put: string; tight: boolean };
type Row = MathsFound & { names: string };

const row = (tex: string, type: string | null, names: string, put = `${type} `): Row => ({ tex, type, names, put, tight: !put.endsWith(" ") });

const FIND: Row[] = [
  row("\\bar{x}", "xbar", "bar mean average sample overline"),
  row("\\hat{p}", "phat", "hat estimate estimator proportion"),
  row("\\sqrt{n}", "sqrt n", "square root radical", "sqrt "),
  row("\\frac{a}{b}", "a/b", "fraction over divide divided ratio", "/"),
  row("x^{2}", "x^2", "power squared exponent superscript raised", "^"),
  row("x_{1}", "x1", "subscript index below", "_"),
  row("\\sum_{i=1}^{n}", "sum i=1 to n", "sum summation total add capital sigma"),
  row("\\int_{0}^{1}", "int 0 to 1", "integral area antiderivative"),
  row("\\infty", "inf", "infinity infinite"),
  row("\\le", "<=", "less than or equal at most"),
  row("\\ge", ">=", "greater than or equal at least"),
  row("\\ne", "!=", "not equal unequal different"),
  row("\\approx", "~~", "approximately about roughly almost equal"),
  row("\\pm", "+-", "plus or minus"),
  row("\\to", "->", "arrow to tends approaches goes"),
  row("\\sim", "~", "distributed as similar tilde follows"),
  row("\\binom{n}{k}", "n choose k", "choose combinations binomial coefficient", " choose "),
  row("\\prod_{i=1}^{n}", "prod i=1 to n", "product multiply capital pi"),
  row("\\lim_{x \\to 0}", "lim x->0", "limit approaches"),
  row("|x|", "|x|", "absolute value modulus magnitude bars", "|"),
  row("\\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}", "[1,2;3,4]", "matrix array", "[1,2;3,4]"),
  row("\\tilde{x}", "xtilde", "tilde median"),
  row("\\dot{x}", "xdot", "dot time derivative"),
  row("\\vec{x}", "xvec", "vector arrow"),
  row("\\chi^{2}", "chi^2", "chi squared square chisq chi2 chisquare"),
];

const SIGNS: Row[] = [
  row("\\times", null, "times multiply cross product", "×"),
  row("\\cdot", null, "dot product multiply centre", "·"),
  row("\\div", null, "divide division", "÷"),
  row("\\in", null, "in element of belongs member", "∈"),
  row("\\notin", null, "not in not element", "∉"),
  row("\\cup", null, "union or", "∪"),
  row("\\cap", null, "intersection and both", "∩"),
  row("\\subset", null, "subset contained", "⊂"),
  row("\\varnothing", null, "empty set nothing null emptyset", "∅"),
  row("\\partial", null, "partial derivative", "∂"),
  row("\\nabla", null, "nabla gradient del", "∇"),
  row("{}^{\\circ}", null, "degree degrees deg angle", "°"),
  row("\\Rightarrow", null, "implies so then", "⇒"),
  row("\\Leftrightarrow", null, "if and only if equivalent iff", "⇔"),
  row("\\forall", null, "for all every", "∀"),
  row("\\exists", null, "exists there is some", "∃"),
  row("\\propto", null, "proportional to", "∝"),
  row("\\perp", null, "perpendicular independent orthogonal", "⊥"),
  row("\\therefore", null, "therefore hence", "∴"),
  row("\\mathbb{R}", null, "real numbers reals", "ℝ"),
  row("\\mathbb{N}", null, "natural numbers naturals counting", "ℕ"),
  row("\\mathbb{Z}", null, "integers whole numbers", "ℤ"),
  row("\\mathbb{Q}", null, "rational numbers rationals", "ℚ"),
];
const SIGN_TEX = table(Object.fromEntries(SIGNS.map(({ put, tex }) => [put, tex])));
const STANDS = "∅∂∇∀∃∴ℝℕℤℚ";
const RELATIONS = "∈∉⊂⇒⇔∝⊥";
const JOINS = "∪∩°";

const GREEK_USES = table({
  mu: "mean population", sigma: "standard deviation spread std stddev sd", pi: "circle", alpha: "significance level", beta: "slope coefficient",
  lambda: "rate", theta: "angle parameter", rho: "correlation", chi: "chi squared", epsilon: "error small", delta: "change small", Delta: "change difference",
  Sigma: "covariance", nu: "degrees of freedom", tau: "time", omega: "frequency", phi: "angle", gamma: "gamma",
});
const FIND_ALL: Row[] = [
  ...FIND,
  ...Object.keys(GREEK).map((name) => row(`\\${name}`, name, `${name} greek ${/^[A-Z]/.test(name) ? "capital upper" : ""} ${GREEK_USES[name] ?? ""}`)),
  ...SIGNS,
];

const RELS = table({ "=": "=", "==": "=", "<": "<", ">": ">", "<=": "\\le", ">=": "\\ge", "!=": "\\ne", "~~": "\\approx", "~": "\\sim", "->": "\\to" });
for (const sign of RELATIONS) RELS[sign] = SIGN_TEX[sign];
const BINDS = new Set(["+", "-", "*", "/", "^", "+-", "∪", "∩", ...Object.keys(RELS)]);

type Tok = {
  k: "num" | "sym" | "fn" | "kw" | "op" | "text";
  v: string;
  sp: boolean;
  kind?: "letter" | "greek" | "upright" | "sign";
  accent?: string;
  loose?: boolean;
  bang?: boolean;
};
type Placed = Tok & { at: number; end: number };

const CHARS: Record<string, Omit<Tok, "sp">> = Object.create(null);
for (const [name, letter] of [...Object.entries(GREEK), ["epsilon", "ϵ"], ["phi", "ϕ"]]) CHARS[letter] = { k: "sym", v: name, kind: "greek" };
for (const sign of STANDS) CHARS[sign] = { k: "sym", v: sign, kind: "sign" };
for (const sign of RELATIONS + JOINS) CHARS[sign] = { k: "op", v: sign };
for (const [char, v] of Object.entries(table(swapped(TYPED), zip("−–×·⋅÷∣", "--***/|")))) CHARS[char] = { k: "op", v };
for (const [char, v] of [["∑", "sum"], ["∏", "prod"], ["∫", "int"], ["∞", "inf"]]) CHARS[char] = { k: "kw", v };
CHARS["√"] = { k: "fn", v: "sqrt" };

const stopped = (word: string): boolean => STOP.has(word.toLowerCase());
const isBig = (tok: Tok): boolean => tok.k === "kw" && BIG.has(tok.v);

function accented(word: string): { stem: string; accent: string } | null {
  const [, stem, accent] = ACCENTED.exec(word) ?? [];
  return stem && !stopped(word) && (/^[A-Za-z]$/.test(stem) || GREEK[stem]) ? { stem, accent } : null;
}

function letters(run: string, sp: boolean, alone: boolean): Tok[] | null {
  const mark = accented(run);
  if (stopped(run)) return null;
  if (KEYWORDS.has(run)) return [{ k: "kw", v: run, sp }];
  if (GREEK[run]) return [{ k: "sym", v: run, sp, kind: "greek" }];
  if (FUNCS.has(run)) return [{ k: "fn", v: run, sp }];
  if (UPRIGHT.has(run)) return [{ k: "sym", v: run, sp, kind: "upright" }];
  if (mark) return [{ k: "sym", v: mark.stem, sp, kind: GREEK[mark.stem] ? "greek" : "letter", accent: mark.accent }];
  if (run.length > 2 && !/^[A-Z]{3}$/.test(run)) return null;
  return Array.from(run, (v, n) => ({ k: "sym", v, sp: sp && n === 0, kind: "letter", loose: alone && run.length > 1 }));
}

const RAISED_RUN = new RegExp(`[${Object.keys(RAISED).join("")}]+`, "g");
const LOWERED_RUN = new RegExp(`[${Object.keys(LOWERED).join("")}]+`, "g");
const plainly = (word: string): string =>
  word
    .replace(RAISED_RUN, (run) => `^(${Array.from(run, (char) => RAISED[char]).join("")})`)
    .replace(LOWERED_RUN, (run) => `_(${Array.from(run, (char) => LOWERED[char]).join("")})`)
    .replace(/(?![A-Za-z])\p{L}/gu, (char) => char.normalize("NFD"))
    .replace(/(?<![A-Za-z_]|_\()S(xx|xy|yy)(?![A-Za-z])/g, "S_($1)");

const NUMBER = /(?:\d+(?:\.\d+)?|(?<!\d)\.\d+)(?:[eE][+-]?\d+(?![\d.A-Za-z]))?/;
const LABEL = /(?<=_\(?)[A-Za-z]{3,}/;
const OPERATOR = /<=|>=|!=|\+-|->|~~|\*\*|==|'(?![A-Za-z])|[-+*/^_=<>()[\]{}|,;!~%]/;
const PIECE = new RegExp(`(${NUMBER.source})|(${LABEL.source})|([A-Za-z]+)|(${OPERATOR.source})|([^])`, "gu");

function wordTokens(word: string): Tok[] | null {
  const out: Tok[] = [];
  for (const [all, number, label, run, operator, char] of word.matchAll(PIECE)) {
    const sp = out.length === 0;
    if (number) {
      if (/^0\d/.test(number)) return null;
      out.push({ k: "num", v: number, sp });
    } else if (label && !GREEK[label]) out.push({ k: "sym", v: label, sp, kind: "upright" });
    else if (label || run) {
      const found = letters(all, sp, all === word);
      if (!found) return null;
      out.push(...found);
    } else if (operator) out.push({ k: "op", v: operator === "**" ? "^" : operator, sp, bang: operator === "!=" });
    else if (MARKS[char]) {
      const last = out[out.length - 1];
      if (last?.k !== "sym" || last.accent) return null;
      last.accent = MARKS[char];
    } else if (CHARS[char]) out.push({ ...CHARS[char], sp });
    else return null;
  }
  return out;
}

function timesTen(toks: Placed[]): Placed[] {
  const between = (tok: Placed, n: number) => tok.k === "sym" && /^x$/i.test(tok.v) && !tok.accent && (toks[n - 1]?.k === "num" || (tok.sp && toks[n - 1]?.v === ")")) && toks[n + 1]?.k === "num" && (tok.sp || toks[n + 1].v === "10") && toks[n + 1].sp === tok.sp;
  const powers = toks.some((tok, n) => between(tok, n) && toks[n + 1].v === "10" && toks[n + 2]?.v === "^" && !toks[n + 2].sp);
  return toks.map((tok, n) => (powers && between(tok, n) ? { k: "op", v: "*", sp: tok.sp, at: tok.at, end: tok.end } : tok));
}

const KEPT = "\\$\\$[^]*?\\$\\$|\\$[^$\\n]*\\$|`[^`\\n]*`|\\\\[A-Za-z]+\\S*|https?:\\S+";
const WORD = new RegExp(`(${KEPT})|(?:(?!${KEPT})\\S)+`, "g");

function tokens(src: string): Placed[] {
  const out: Placed[] = [];
  let counted = false;
  for (const found of src.matchAll(WORD)) {
    const at = found.index;
    const all = found[0];
    const word = all.replace(/(?<=[^])[.?:]+$/, "");
    const numbered = counted && /^\d+\/\d+[.,;:?!)]*$/.test(all);
    counted = !found[1] && COUNTED.has(all.toLowerCase().replace(/[.:]+$/, ""));
    const made = found[1] || numbered || NEVER.has(word) || DATE.test(word) ? null : wordTokens(plainly(word));
    const end = at + (made ? word.length : 0);
    for (const tok of made ?? []) out.push({ ...tok, at, end });
    if (end < at + all.length) out.push({ k: "text", v: "", sp: true, at: end, end: at + all.length });
  }
  return settled(timesTen(out));
}

function settled(toks: Placed[]): Placed[] {
  const out: Placed[] = [];
  const binds = (tok: Tok | undefined) => tok?.k === "op" && BINDS.has(tok.v);
  for (let i = 0; i < toks.length; i++) {
    const tok = toks[i];
    if (!tok.loose) {
      out.push(tok);
      continue;
    }
    const word = toks.filter((each) => each.loose && each.at === tok.at);
    const before = out[out.length - 1];
    const differential = tok.v === "d" && out.some((each) => each.k === "kw" && each.v === "int");
    const within = before && before.k !== "text" && out.some((each, n) => isBig(each) && out[n + 1]?.k !== "text");
    const led = word.length === 2 && (differential || before?.k === "fn" || within);
    if (led || binds(toks[i - 1]) || binds(toks[i + word.length])) out.push(...word);
    else out.push({ ...tok, k: "text" });
    i += word.length - 1;
  }
  return out;
}

type Nodes = Record<"inf" | "hole", object> &
  Record<"neg" | "post", { v: string; a: N }> &
  Record<"add" | "mul", { v: string; a: N; b: N }> &
  Record<"frac" | "pow" | "sub" | "given" | "binom", { a: N; b: N }> & {
    num: { v: string };
    sym: { v: string; kind: Tok["kind"]; accent?: string };
    group: { a: N; open: string; close: string };
    list: { items: N[] };
    matrix: { rows: N[][]; open: string };
    abs: { a: N };
    fn: { v: string; args: N[]; called: boolean; base?: N; power?: N };
    apply: { f: N; primed: boolean; args: N };
    rel: { ops: string[]; parts: N[] };
    big: { v: string; over?: N; lo?: N; hi?: N; body: N };
  };
type N = { [K in keyof Nodes]: { t: K } & Nodes[K] }[keyof Nodes];

class Unread extends Error {}

const unread = (): never => {
  throw new Unread();
};

function attempt<T>(read: () => T): T | null {
  try {
    return read();
  } catch (error) {
    if (error instanceof Unread) return null;
    throw error;
  }
}

const turns = (tok: Tok): number => (tok.k !== "op" ? 0 : "([{".includes(tok.v) ? 1 : ")]}".includes(tok.v) ? -1 : 0);
const itemsOf = (node: N): N[] => (node.t !== "group" ? [node] : node.a.t === "list" ? node.a.items : [node.a]);
const asOne = (items: N[]): N => (items.length === 1 ? items[0] : { t: "list", items });

function value(node: N): number {
  if (node.t === "num") return Number(node.v);
  if (node.t === "sym") return node.v === "e" && !node.accent ? Math.E : NaN;
  if (node.t === "group") return value(node.a);
  if (node.t === "neg" && node.v === "-") return -value(node.a);
  if (node.t === "frac") return value(node.a) / value(node.b);
  if (node.t === "pow") return value(node.a) ** value(node.b);
  if (node.t === "mul") return value(node.a) * value(node.b);
  if (node.t === "add" && (node.v === "+" || node.v === "-")) return value(node.a) + (node.v === "+" ? 1 : -1) * value(node.b);
  if (node.t !== "post" || node.v !== "!") return NaN;
  const n = value(node.a);
  return Number.isInteger(n) && n >= 0 && n <= 170 ? Array.from({ length: n }, (_each, k) => k + 1).reduce((a, b) => a * b, 1) : NaN;
}

function comesTo(left: N, right: N): boolean {
  const [made, said] = [value(left), value(right)];
  const lead = right.t === "mul" && right.b.t === "pow" && value(right.b.a) === 10 ? right.a : right;
  const digits = lead.t === "num" ? lead.v.replace(/[eE].*/, "") : "";
  const decimals = digits.split(".")[1]?.length ?? 0;
  const rounds = decimals > 0 && digits.replace(/[0.]*/, "").length > 1 ? (0.5 * 10 ** -decimals * said) / Number(digits) : 0;
  return Math.abs(made - said) <= Math.abs(rounds) + 1e-9 * Math.abs(made);
}

function parse(run: Tok[]): { top: N; whole: boolean } {
  let toks = run;
  let at = 0;
  let holes = 0;
  let inBars = false;
  let inInt = false;
  let grouped = -1;

  const next = (): Tok | undefined => toks[at];
  const done = () => at >= toks.length;
  const is = (v: string, k: Tok["k"] = "op") => next()?.k === k && next()!.v === v;
  const hugs = (v: string) => is(v) && !next()!.sp;
  const take = (v: string, k: Tok["k"] = "op") => is(v, k) && (at += 1) > 0;
  const hole = (): N => {
    holes += 1;
    return { t: "hole" };
  };
  const isD = (n: number) => toks[n]?.k === "sym" && toks[n].v === "d" && !toks[n].accent;
  const dOf = (n: number) => isD(n) && toks[n + 1]?.k === "sym" && !toks[n + 1].sp && toks[n + 1].kind !== "upright";
  const differential = () => inInt && dOf(at) && !peek(derivative);
  const starts = () => {
    const tok = next();
    if (!tok || tok.k === "text") return false;
    if (tok.k === "kw") return BIG.has(tok.v) || INFINITE.has(tok.v);
    if (tok.k === "op") return turns(tok) === 1 || (tok.v === "|" && !inBars);
    return !differential();
  };
  const hugged = () => starts() && !next()!.sp && next()!.k !== "op";
  const peek = <T,>(read: () => T): T => {
    const was = at;
    const found = read();
    at = was;
    return found;
  };
  const orHole = (read: () => N) => (starts() ? read() : hole());
  const signed = (read: () => N): N => {
    if (take("-")) return { t: "neg", v: "-", a: read() };
    if (take("+-")) return { t: "neg", v: "+-", a: read() };
    take("+");
    return read();
  };

  const items = (): N[] => {
    const found = [given()];
    while (take(",")) found.push(done() || is(")") || is("]") || is(";") ? hole() : given());
    return found;
  };
  const given = (): N => {
    const a = rel();
    return take("given", "kw") ? { t: "given", a, b: rel() } : a;
  };
  const factorial = (from: number): N | null => {
    const sign = toks[at];
    if (!sign.bang || sign.sp || toks[at - 1].v === "!") return null;
    const was = { toks, at, holes, inBars, inInt, grouped };
    const split = [...toks.slice(0, at), { ...sign, v: "!", bang: false }, { ...sign, v: "=", bang: false }, ...toks.slice(at + 1)];
    toks = split;
    at = from;
    const left = attempt(add);
    let clear = false;
    if (left && takesFactorial(left)) {
      at = was.at + 2;
      const right = attempt(add);
      let digits = right?.t === "num" ? right.v : "";
      while (digits && hugs(",") && /^\d{3}$/.test(toks[at + 1]?.v) && !toks[at + 1].sp) {
        digits += toks[at + 1].v;
        at += 2;
      }
      const ofFactorials = left.t !== "add" && toks.slice(from, was.at).some((tok) => tok.v === "!");
      clear = right !== null && (ofFactorials || comesTo(left, right) || (digits !== "" && comesTo(left, { t: "num", v: digits })));
    }
    ({ toks, at, holes, inBars, inInt, grouped } = was);
    if (!clear) return null;
    toks = split;
    at += 1;
    return left;
  };
  const rel = (): N => {
    let from = at;
    const parts = [add()];
    const ops: string[] = [];
    while (next()?.k === "op" && RELS[next()!.v]) {
      const left = factorial(from);
      if (left) parts[parts.length - 1] = left;
      ops.push(toks[at++].v);
      from = at;
      parts.push(add());
    }
    return ops.length === 0 ? parts[0] : { t: "rel", ops, parts };
  };
  const add = (tight = false): N => {
    let a = signed(() => mul(tight));
    while (["+", "-", "+-", "∪", "∩"].some((v) => is(v)) && !(tight && next()!.sp)) a = { t: "add", v: toks[at++].v, a, b: mul(tight) };
    return a;
  };
  const mul = (tight = false): N => {
    const term = () => derivative() ?? (tight ? null : mixed()) ?? factor();
    let a = term();
    while (!done() && !(tight && next()!.sp)) {
      if (take("*")) a = { t: "mul", v: "*", a, b: signed(term) };
      else if (take("/")) a = { t: "frac", a, b: signed(factor) };
      else if (take("choose", "kw")) a = { t: "binom", a, b: factor() };
      else if (starts() && !(tight && next()!.k === "op")) a = { t: "mul", v: "", a, b: term() };
      else break;
    }
    return a;
  };
  const change = (): N => {
    let d = symbol();
    if (hugs("^") && take("^")) d = { t: "pow", a: d, b: atom() };
    const tok = next();
    return tok && !tok.sp && (tok.k === "sym" || tok.v === "(") ? { t: "mul", v: "", a: d, b: factor() } : d;
  };
  const derivative = (): N | null => {
    if (is("df", "sym") && toks[at + 1]?.v === "/" && dOf(at + 2)) {
      at += 2;
      const [d, f] = ["d", "f"].map((v): N => ({ t: "sym", v, kind: "letter" }));
      return { t: "frac", a: { t: "mul", v: "", a: d, b: f }, b: change() };
    }
    if (!isD(at)) return null;
    const was = at;
    const a = change();
    if (take("/") && dOf(at)) return { t: "frac", a, b: change() };
    at = was;
    return null;
  };
  const mixed = (): N | null => {
    const [whole, top, over, under, after] = toks.slice(at, at + 5);
    const counts = [whole, top, under].every((tok) => tok?.k === "num" && /^\d+$/.test(tok.v));
    if (!counts || Number(top.v) >= Number(under.v) || !top.sp || over.v !== "/" || over.sp || under.sp || (after?.v === "^" && !after.sp)) return null;
    at += 4;
    const part: N = { t: "frac", a: { t: "num", v: top.v }, b: { t: "num", v: under.v } };
    return { t: "group", a: { t: "add", v: "+", a: { t: "num", v: whole.v }, b: part }, open: "(", close: ")" };
  };
  const product = (): N => {
    let a = factor();
    while (hugged()) a = { t: "mul", v: "", a, b: factor() };
    return a;
  };
  const factor = (): N => {
    const a = postfix(atom());
    if (!take("^")) return a;
    const raised: N = { t: "pow", a, b: signed(exponent) };
    return is("_") ? postfix(raised) : raised;
  };
  const exponent = (): N => {
    const a = postfix(atom(true), false);
    return take("^") ? { t: "pow", a, b: signed(exponent) } : a;
  };
  const postfix = (start: N, subs = true): N => {
    let a = start;
    for (;;) {
      const tok = next();
      if (subs && take("_")) a = { t: "sub", a, b: subscript() };
      else if (tok?.k === "num" && !tok.sp && a.t === "sym" && a.kind !== "upright" && /^\d+$/.test(tok.v)) a = { t: "sub", a, b: atom() };
      else if (take("!") || take("%") || take("°") || (hugs("'") && take("'"))) a = { t: "post", v: tok!.v, a };
      else return a;
    }
  };
  const subscript = (): N => {
    if (is("(") || is("{") || next()?.k === "num") return atom(true);
    if (next()?.k !== "sym") return hole();
    let a = symbol();
    while (next()?.k === "sym" && !next()!.sp) a = { t: "mul", v: "", a, b: symbol() };
    return a;
  };
  const symbol = (): N => {
    const { v, kind, accent } = toks[at++];
    return { t: "sym", v, kind, accent };
  };
  const bracket = (groups = false): N => {
    const loose = is("{") && grouped === at;
    const open = toks[at++].v;
    const wasInBars = inBars;
    if (open !== "{") inBars = false;
    const cells = () => (done() || is(")") || is("]") || is("}") || is(";") ? [hole()] : items());
    const rows = [cells()];
    while (open !== "{" && take(";")) rows.push(cells());
    inBars = wasInBars;
    const shut = open === "{" ? ["}"] : open === "(" ? [")", "]"] : ["]", ")"];
    const close = shut.find((each) => take(each)) ?? (done() ? shut[0] : unread());
    if (rows.length > 1) return { t: "matrix", rows, open };
    const a = asOne(rows[0]);
    if (open !== "{" || !(groups || loose)) return { t: "group", a, open, close };
    grouped = at;
    return { t: "group", a, open: !groups && ["add", "neg", "rel", "list"].includes(a.t) ? "(" : "", close: ")" };
  };
  const bars = (): N => {
    at += 1;
    inBars = true;
    const a = done() || is("|") ? hole() : add();
    inBars = false;
    if (!take("|") && !done()) unread();
    return { t: "abs", a };
  };
  const atom = (groups = false): N => {
    const tok = next();
    if (!tok || !starts()) return hole();
    if (tok.k === "op") return tok.v === "|" ? bars() : bracket(groups);
    if (tok.k === "sym") return named();
    if (tok.k === "fn") return func();
    if (isBig(tok)) return tok.v === "lim" ? limit() : big();
    at += 1;
    return tok.k === "num" ? { t: "num", v: tok.v } : { t: "inf" };
  };
  const named = (): N => {
    const { v, accent } = next()!;
    const f = symbol();
    if ((v === "∂" || v === "∇") && hugged()) return { t: "mul", v: "", a: f, b: postfix(atom()) };
    const primed = hugs("'") && toks[at + 1]?.v === "(";
    if (primed) at += 1;
    if (!hugs("(") || !APPLIES.has(v) || accent) return f;
    return { t: "apply", f, primed, args: bracket() };
  };
  const func = (): N => {
    const { v } = toks[at++];
    const base = hugs("_") && take("_") ? subscript() : undefined;
    const power = hugs("^") && take("^") ? signed(() => postfix(atom(true))) : undefined;
    const called = is("(") || is("{");
    return { t: "fn", v, args: called ? itemsOf(bracket()) : [orHole(product)], called, base, power };
  };
  const reachesTo = (): boolean => {
    let depth = 0;
    for (const tok of toks.slice(at)) {
      depth += turns(tok);
      if (depth < 0 || (depth === 0 && isBig(tok))) return false;
      if (depth === 0 && tok.k === "kw" && tok.v === "to") return true;
    }
    return false;
  };
  const unit = () => (done() ? hole() : add(true));
  const bound = (read: () => N): N => {
    if (is("(") || is("{")) return asOne(itemsOf(bracket(true)));
    const a = read();
    return hugs("=") && take("=") ? { t: "rel", ops: ["="], parts: [a, read()] } : a;
  };
  const big = (): N => {
    const { v } = toks[at++];
    let lo: N | undefined;
    let hi: N | undefined;
    let over: N | undefined;
    if (hugs("_") && take("_")) {
      lo = bound(() => signed(() => postfix(atom())));
      if (take("^")) hi = bound(unit);
    } else {
      take("from", "kw");
      if (reachesTo()) {
        lo = is("to", "kw") ? hole() : rel();
        if (!take("to", "kw")) unread();
        hi = unit();
      }
    }
    if (lo?.t === "rel" && lo.ops.join() === "=" && lo.parts[0].t === "sym") [over, lo] = lo.parts;
    if (v !== "int") return { t: "big", v, over, lo, hi, body: orHole(mul) };
    const wasInInt = inInt;
    inInt = true;
    const body: N = starts() || is("-") ? add() : differential() ? { t: "num", v: "1" } : hole();
    over = differential() && (at += 1) ? symbol() : undefined;
    inInt = wasInInt;
    return { t: "big", v, over, lo, hi, body };
  };
  const limit = (): N => {
    at += 1;
    const wrapped = take("_") && (take("(") || take("{"));
    const over = next()?.k === "sym" ? symbol() : undefined;
    const lo = over && (take("->") || take("to", "kw") ? signed(unit) : hole());
    if (wrapped && !take(")") && !take("}") && !done()) unread();
    return { t: "big", v: "lim", over, lo, body: orHole(mul) };
  };

  const top = asOne(items());
  return done() ? { top, whole: holes === 0 } : unread();
}

const bare = (node: N): N => (node.t === "group" && node.open !== "[" && node.a.t !== "list" ? node.a : node);
const lastOf = (node: N): N => (node.t === "mul" ? lastOf(node.b) : node);
const endOf = (node: N): N => (node.t === "mul" || node.t === "add" || node.t === "frac" ? endOf(node.b) : node.t === "neg" ? endOf(node.a) : node);
const takesFactorial = (left: N): boolean => endOf(left).t === "post" && !Number.isNaN(value(left)) && !(left.t === "post" && value(left.a) === 0);
const zeroLed = (number: string): string => number.replace(/^\./, "0.");

const tex = (node: N): string => (TEX[node.t] as (node: N) => string)(node);
const inside = (node: N): string => tex(bare(node));
const braced = (before: string, node: N | undefined): string => (node ? `${before}{${inside(node)}}` : "");
const TEX_OPS = table({ "+-": "\\pm", "∪": "\\cup", "∩": "\\cap", "%": "\\%", "°": "^{\\circ}" });

const TEX: { [K in keyof Nodes]: (node: Nodes[K]) => string } = {
  num: ({ v }) => zeroLed(v).replace(/[eE](.+)$/, (_all, power) => ` \\times 10^{${Number(power)}}`),
  sym: ({ v, kind, accent }) => {
    const base = kind === "greek" ? `\\${v}` : kind === "upright" ? `\\mathrm{${v}}` : (SIGN_TEX[v] ?? v);
    return accent ? `\\${accent}{${base}}` : base;
  },
  inf: () => "\\infty",
  hole: () => "\\square",
  neg: ({ v, a }) => (v === "-" ? "-" : "\\pm ") + tex(a),
  post: ({ v, a }) => tex(a) + (TEX_OPS[v] ?? v),
  add: ({ v, a, b }) => `${tex(a)} ${TEX_OPS[v] ?? v} ${tex(b)}`,
  mul: ({ v, a, b }) => {
    const right = b.t === "neg" ? `\\left(${tex(b)}\\right)` : tex(b);
    const dotted = /^\{*\d/.test(right) || (v === "*" && lastOf(a).t === "num");
    return tex(a) + (dotted ? " \\cdot " : " ") + right;
  },
  frac: ({ a, b }) => `\\frac{${inside(a)}}{${inside(b)}}`,
  binom: ({ a, b }) => `\\binom{${inside(a)}}{${inside(b)}}`,
  pow: ({ a, b }) => {
    const wide = ["frac", "mul", "neg", "big"].includes(a.t) || (a.t === "fn" && !a.called);
    const base = wide ? `\\left(${tex(a)}\\right)` : a.t === "post" || a.t === "pow" ? `{${tex(a)}}` : tex(a);
    return braced(`${base}^`, b);
  },
  sub: ({ a, b }) => braced(a.t === "post" ? `{${tex(a)}}_` : `${tex(a)}_`, b),
  given: ({ a, b }) => `${tex(a)} \\mid ${tex(b)}`,
  group: ({ a, open, close }) => (open ? `\\left${open === "{" ? "\\{" : open} ${tex(a)} \\right${close === "}" ? "\\}" : close}` : tex(a)),
  list: ({ items }) => items.map(tex).join(", "),
  matrix: ({ rows, open }) => {
    const kind = open === "(" ? "pmatrix" : "bmatrix";
    return `\\begin{${kind}} ${rows.map((cells) => cells.map(tex).join(" & ")).join(" \\\\ ")} \\end{${kind}}`;
  },
  abs: ({ a }) => `\\left| ${tex(a)} \\right|`,
  fn: ({ v, args, called, base, power }) => {
    if (ROOTS.has(v)) return `\\sqrt${base ? `[${inside(base)}]` : ""}{${args.map(inside).join(", ")}}`;
    const head = `\\${v.replace(/^a(?=sin|cos|tan)/, "arc")}${braced("_", base)}${braced("^", power)}`;
    return called ? `${head}\\left( ${args.map(tex).join(", ")} \\right)` : `${head} ${tex(args[0])}`;
  },
  apply: ({ f, primed, args }) => tex(f) + (primed ? "'" : "") + tex(args),
  rel: ({ ops, parts }) => parts.map((part, n) => (n === 0 ? "" : ` ${RELS[ops[n - 1]]} `) + tex(part)).join(""),
  big: ({ v, over, lo, hi, body }) => {
    const named = over && v !== "int" ? `${tex(over)} ${v === "lim" ? "\\to" : "="} ` : "";
    return `\\${v}${lo ? `_{${named}${tex(lo)}}` : ""}${braced("^", hi)} ${tex(body)}${over && v === "int" ? ` \\, d${tex(over)}` : ""}`;
  },
};

const AS_TYPED = new RegExp(`\\\\(?:(?:Phi|phi|Gamma)'?(?=\\\\left)|left|right|mathrm|cdot|mid|square|[%{}]|arc|${[...FUNCS].filter((name) => !ROOTS.has(name)).join("|")})`, "g");
const drawn = (made: string): boolean => /[\\^_]/.test(made.replace(AS_TYPED, ""));

type MathsPart = { from: number; src: string; tex: string | null };

type MathsLine = { parts: MathsPart[]; any: boolean; whole: boolean };

const AFTER_A_VALUE = /^[)\]},;!%°]$/;

function trimmed(run: Placed[], first: boolean, goesOn: boolean): Placed[] {
  const closed = (to: number): number => {
    let end = to;
    while (end > 0 && run[end - 1].k === "op" && /[,;]/.test(run[end - 1].v) && run.slice(0, end).reduce((depth, tok) => depth + turns(tok), 0) <= 0) end -= 1;
    return end;
  };
  const [value, word] = run.slice(-2);
  const spoken = goesOn && word?.k === "sym" && word.sp && !word.accent && /^[aAI]$/.test(word.v) && (value.k === "num" || value.k === "sym" || AFTER_A_VALUE.test(value.v));
  const without = spoken ? closed(run.length - 1) : 0;
  const end = without > 0 && attempt(() => parse(run.slice(0, without)))?.whole ? without : closed(run.length);
  const [lead, after] = run;
  const article = !first && end > 1 && lead.k === "sym" && !lead.accent && /^[aAI]$/.test(lead.v) && after.sp && after.at !== lead.at;
  return run.slice(article ? 1 : 0, end);
}

const saysNoMaths = (run: Tok[], top: N): boolean =>
  (run[0].v === "I" && run.some((tok) => tok.k === "kw" && tok.v === "choose")) ||
  (top.t === "big" && top.v !== "int" && !top.lo && !top.hi && top.body.t === "sym" && !top.body.accent && /^[aAI]$/.test(top.body.v));

function readOne(src: string, open: boolean): { parts: MathsPart[]; whole: boolean } {
  const runs: Placed[][] = [[]];
  for (const tok of tokens(src)) {
    const run = runs[runs.length - 1];
    const apart = tok.k === "kw" && (tok.v === "to" || tok.v === "from") && !run.some(isBig);
    if (tok.k === "text" || apart) runs.push([]);
    else run.push(tok);
  }
  const parts: MathsPart[] = [];
  const end = src.trimEnd().length;
  const begins = src.length - src.trimStart().length;
  let at = 0;
  let whole = false;
  const text = (to: number) => {
    if (to > at) parts.push({ from: at, src: src.slice(at, to), tex: null });
    at = to;
  };
  for (const each of runs) {
    const run = trimmed(each, each[0]?.at === begins, each.length > 0 && each[each.length - 1].end < end);
    const read = run.length > 0 ? attempt(() => parse(run)) : null;
    if (!read || saysNoMaths(run, read.top)) continue;
    if (!read.whole && !(open && each[each.length - 1].end >= end)) continue;
    const from = run[0].at;
    const to = run[run.length - 1].end;
    whole ||= read.whole && from <= begins && to >= end;
    const made = tex(read.top);
    if (!drawn(made) && !run.some((tok) => tok.v === "==")) continue;
    text(from);
    parts.push({ from, src: src.slice(from, to), tex: made });
    at = to;
  }
  text(src.length);
  return { parts, whole };
}

export function readLine(src: string, open = false): MathsLine {
  if (src.trimStart().startsWith("/")) return { parts: [{ from: 0, src, tex: null }], any: false, whole: false };
  const parts: MathsPart[] = [];
  let whole = false;
  let at = 0;
  const lines = src.split("\n");
  lines.forEach((line, n) => {
    if (n > 0) parts.push({ from: at++, src: "\n", tex: null });
    const read = readOne(line, open && n === lines.length - 1);
    for (const part of read.parts) parts.push({ ...part, from: at + part.from });
    if (line.trim() !== "") whole = read.whole;
    at += line.length;
  });
  return { parts, any: parts.some((part) => part.tex !== null), whole };
}

type TexSpan = { from: number; to: number; tex: string };

const SPAN = /\\.|\$\$([^]*?)\$\$|\$(?!\s)((?:\\.|[^\\$\n])+)(?<!\s)\$(?!\d)/g;

export function texSpans(src: string): TexSpan[] {
  return Array.from(src.matchAll(SPAN), ({ 0: all, 1: display, 2: inline, index }) => ({ from: index, to: index + all.length, tex: (display ?? inline ?? "").trim() })).filter((span) => span.tex !== "");
}

export function sentMaths(src: string): string {
  const given = src.trimStart().startsWith("/") ? [] : texSpans(src);
  if (given.length === 0) return readLine(src).parts.map((part) => (part.tex === null ? part.src : `$${part.tex}$`)).join("");
  let at = 0;
  let text = "";
  for (const span of given) {
    text += sentMaths(src.slice(at, span.from)) + src.slice(span.from, span.to);
    at = span.to;
  }
  return text + sentMaths(src.slice(at));
}

export function largeTex(made: string): string {
  return `\\displaystyle ${made.replace(/\\frac(?![A-Za-z])/g, "\\dfrac")}`;
}

export const drawsMaths = (text: string): boolean => text.split("\n").some((line) => readLine(line, true).any);

const NAMED = [...Object.keys(GREEK), ...FUNCS, ...KEYWORDS, ...UPRIGHT, "Sxx", "Sxy", "Syy"];

function mayBecomeMaths(word: string): boolean {
  const stems = [word[0], ...Object.keys(GREEK).filter((name) => word.startsWith(name))];
  return NAMED.some((name) => name.startsWith(word)) || stems.some((stem) => word !== stem && ACCENTS.some((accent) => accent.startsWith(word.slice(stem.length))));
}

export function mathsAmongWords(text: string): boolean {
  if (!drawsMaths(text)) return false;
  const begun = /[A-Za-z]+$/.exec(text)?.[0];
  const typed = begun && mayBecomeMaths(begun) ? text.slice(0, -begun.length) : text;
  return typed.split("\n").some((line) => readLine(line, true).parts.some((part) => part.tex === null && /\p{L}/u.test(part.src)));
}

const TEX_ALIASES = table({
  dfrac: "frac", tfrac: "frac", overline: "bar", widehat: "hat", widetilde: "tilde", leq: "le", geq: "ge", neq: "ne", rightarrow: "to",
  lvert: "vert", rvert: "vert", mid: "vert", times: "cdot", emptyset: "varnothing", implies: "Rightarrow", iff: "Leftrightarrow",
});
const TEX_READS = table(
  Object.fromEntries(SIGNS.map(({ tex, put }) => [tex.slice(1), STANDS.includes(put) ? ` ${put}` : ` ${put} `])),
  Object.fromEntries([...Object.keys(GREEK), ...FUNCS].map((name) => [name, ` ${name} `])),
  {
    le: "<=", ge: ">=", ne: "≠", approx: "~~", sim: "~", to: "->", pm: "+-", cdot: "*", div: "/", infty: " inf ", lbrack: "[", rbrack: "]", lbrace: "{", rbrace: "}", vert: "|",
    lparen: "(", rparen: ")", differentialD: "d", exponentialE: "e", imaginaryI: "i", sum: " sum", prod: " prod", int: " int", lim: " lim",
    quad: " ", displaystyle: "", left: "", right: "", placeholder: "",
  },
);

const plainSubs = (given: string): string =>
  given.replace(/_\s*\{\s*\\(?:mathrm|text|operatorname|mathit)\s*\{\s*([A-Za-z]+)\s*\}\s*\}/g, "_{$1}").replace(/_\s*\{\s*\\(max|min)\s*\}/g, "_{$1}");

export function enclosed(text: string): boolean {
  let depth = 0;
  const shuts = Array.from(text).findIndex((char) => (depth += char === "(" ? 1 : char === ")" ? -1 : 0) === 0);
  return text.startsWith("(") && text.endsWith(")") && shuts === text.length - 1;
}

const wrapped = (given: string): string => (/^[A-Za-z0-9.]*$/.test(given.trim()) || enclosed(given.trim()) ? given.trim() : `(${given.trim()})`);

function fromTex(given: string): string {
  const src = plainSubs(given);
  let at = 0;
  const eat = (pattern: RegExp): string[] | null => {
    pattern.lastIndex = at;
    const found = pattern.exec(src);
    at += found?.[0].length ?? 0;
    return found;
  };
  const seq = (stop: RegExp): string => {
    let out = "";
    while (at < src.length && !stop.test(src.slice(at))) {
      const piece = one();
      out += /[A-Za-z]$/.test(out) && /^[A-Za-z]/.test(piece) ? ` ${piece}` : piece;
    }
    return out;
  };
  const group = (): string => {
    eat(/ */y);
    if (at === src.length) return unread();
    if (!eat(/\{/y)) return one();
    const body = seq(/^\}/);
    return eat(/\}/y) ? body : unread();
  };
  const word = (): string => (eat(/ *\{\s*([A-Za-z]+)\s*\}/y) ?? unread())[1];
  const matrix = (): string => {
    const kind = word();
    if (!["pmatrix", "bmatrix", "matrix"].includes(kind)) return unread();
    let out = "";
    for (;;) {
      out += seq(/^(?:&|\\\\|\\end)/);
      if (eat(/&/y)) out += ",";
      else if (eat(/\\\\/y)) out += ";";
      else if (eat(/\\end/y) && word()) return kind === "pmatrix" ? `(${out})` : `[${out}]`;
      else return unread();
    }
  };
  const command = (said: string): string => {
    const name = TEX_ALIASES[said] ?? said;
    if (name === "frac") return `(${wrapped(group())}/${wrapped(group())})`;
    if (name === "binom") return `((${group()}) choose (${group()}))`;
    if (name === "begin") return matrix();
    if (name === "sqrt") {
      const index = eat(/\[\s*(\d+)\s*\]/y);
      return src[at] === "[" ? unread() : ` sqrt${index ? `_${index[1]}` : ""}(${group()})`;
    }
    if (name === "mathbb") return `${TEX_READS[`mathbb{${word()}}`] ?? unread()} `;
    if (MARK_OF[name]) {
      const stem = group().trim();
      return /^[A-Za-z]$/.test(stem) || GREEK[stem] ? ` ${stem}${name} ` : unread();
    }
    if (["operatorname", "mathrm", "text", "mathit"].includes(name)) {
      const said = word();
      if (said === "d" || said === "e") return said;
      return UPRIGHT.has(said) || APPLIES.has(said) || FUNCS.has(said) ? ` ${said}` : unread();
    }
    if (name === "differentialD") eat(/ */y);
    if (name === "placeholder") eat(/(\[[^\]]*\])?\{[^}]*\}/y);
    return TEX_READS[name] ?? unread();
  };
  const one = (): string => {
    const [all, name, mark] = eat(/\\([A-Za-z]+)|\\([^])|[A-Za-z]+|[^]/y)!;
    if (name) return command(name);
    if (mark) return ",;!: ".includes(mark) ? " " : "%|{}".includes(mark) ? mark : unread();
    if (/[A-Za-z]/.test(all)) return (all.length <= 2 ? all : Array.from(all).join(" ")) + (/\d/.test(src[at] ?? "") ? "*" : "");
    if (all === "{") {
      at -= 1;
      const body = group();
      return body.trim() === "" ? "" : `(${body})`;
    }
    if (all === "^" || all === "_") {
      const label = all === "_" ? eat(/\{([A-Za-z]{3,})\}/y) : null;
      if (label && !GREEK[label[1]]) return `_(${label[1]})`;
      at -= label ? label[0].length : 0;
      const body = group().trim();
      return /^(?:\d+|[A-Za-z])$/.test(body) && !/[\w.({\\]/.test(src[at] ?? "") ? all + body : `${all}(${body})`;
    }
    return "\\}&$#~".includes(all) ? unread() : all;
  };
  const read = seq(/^$/);
  return read.replace(/\s+/g, " ").replace(/ (?=[\^_])/g, "").replace(/\bd ([A-Za-z])\b(?![\w(])/g, "d$1").trim();
}

export function fieldMaths(latex: string): string {
  return latex
    .replace(/\\placeholder(\[[^\]]*\])?\{[^}]*\}/g, "\\square ")
    .replace(/(\\[A-Za-z]+)(?=\\(?:differentialD|exponentialE|imaginaryI)(?![A-Za-z]))/g, "$1 ")
    .replace(/\\(?:differential(D)|exponential(E)|imaginary(I))(?![A-Za-z])/g, (_all, ...letter) => letter.slice(0, 3).join("").toLowerCase())
    .trim();
}

export function lineFromTex(latex: string): string {
  const kept = `$${fieldMaths(latex)}$`;
  const line = attempt(() => fromTex(latex));
  if (!line) return kept;
  const read = readLine(line, true);
  const allMaths = read.any && read.parts.every((part) => part.tex !== null || part.src.trim() === "");
  if (!read.whole && !allMaths) return kept;
  const tidy = line.replace(/([(/^_]) /g, "$1").replace(/ \)/g, ")");
  return enclosed(tidy) ? tidy.slice(1, -1) : tidy;
}

export function fieldFromLine(src: string): { before: string; tex: string } | null {
  const end = src.trimEnd().length;
  if (end === 0 || src.includes("\n")) return null;
  const part = readLine(src, true).parts.find((each) => each.from + each.src.length >= end);
  return part?.tex ? { before: src.slice(0, part.from), tex: part.tex.replace(/\\square/g, "\\placeholder{}") } : null;
}

const UP = swapped(RAISED);
const DOWN = swapped(LOWERED);

function builtWord(word: string): string | undefined {
  const mark = accented(word);
  return BUILT_WORDS[word] ?? (mark ? (GREEK[mark.stem] ?? mark.stem) + MARK_OF[mark.accent] : undefined);
}

const CLOSED = new RegExp(`\`[^\`\\n]*\`|${SPAN.source}`, "g");

export function inSpan(before: string): boolean {
  const open = before.replace(CLOSED, "");
  if (/^\s*\$\$|\$\$\s*$/m.test(open)) return true;
  const line = open.slice(open.lastIndexOf("\n") + 1).replace(/\$\$/g, "$");
  return ["$", "`"].some((mark) => line.split(mark).length % 2 === 0);
}

function endsInFactorial(line: string): boolean {
  if (/(?:^|[\s!])!$/.test(line)) return false;
  const toks = tokens(line);
  let from = toks.length;
  for (let depth = 0; from > 0; from--) {
    const tok = toks[from - 1];
    const parts = tok.k === "op" ? RELS[tok.v] !== undefined || /^[,;]$/.test(tok.v) : tok.k === "kw" && /^(?:to|from|given)$/.test(tok.v);
    if (tok.k === "text" || (depth -= turns(tok)) < 0 || (depth === 0 && parts)) break;
  }
  const left = attempt(() => parse(toks.slice(from)).top);
  return !!left && takesFactorial(left);
}

function buildStep(before: string): string | null {
  const held = before.slice(0, -1);
  const last = before[held.length];
  if (inSpan(before) || inSpan(held)) return null;
  const sign = TYPED[before.slice(-2)];
  if (sign) return before.endsWith("!=") && endsInFactorial(before.slice(before.lastIndexOf("\n") + 1, -1)) ? null : before.slice(0, -2) + sign;
  if (/[\d=_^(]/.test(last) && !/[$`\\]/.test(before) && /(?:^|\s)sum \S*$/.test(before)) return before.replace(/sum (?=\S*$)/, "∑");
  if (/[A-Za-z]/.test(last)) return null;
  const word = /(?<![A-Za-z\\$`])[A-Za-z]+$/.exec(held);
  const shown = word && builtWord(word[0]);
  if (shown) {
    const start = held.lastIndexOf("\n") + 1;
    const from = word.index - start;
    const maths = readLine(held.slice(start), true).parts.some((part) => part.tex !== null && part.from <= from && part.from + part.src.length === held.length - start);
    if (maths && !/[$`\\]/.test(held.slice(start, word.index))) return held.slice(0, word.index) + shown + (last === " " && /[√∏∫]/.test(shown) ? "" : last);
  }
  const script = /[\w(.]/.test(last) ? null : /(?:\^(-?\d+|n)|_(-?\d+|[a-z]))$/.exec(held);
  if (!script) return null;
  const chars = Array.from(script[1] ?? script[2], (char) => (script[1] ? UP : DOWN)[char]);
  return chars.every(Boolean) ? held.slice(0, script.index) + chars.join("") + last : null;
}

export function typeOnto(before: string, typed: string): string {
  let line = before;
  for (const char of typed) line = buildStep(line + char) ?? line + char;
  return line;
}

const FIRST_SHOWN = ["xbar", "mu", "sigma", "sqrt n", "a/b", "x^2", "x1", "sum i=1 to n", "<="];

export const putFor = (type: string, tex = ""): Row => FIND_ALL.find((each) => each.type === type) ?? row(tex, type, "");

export function findSymbols(query: string, taskTex: string[] = [], most = 8): MathsFound[] {
  const asked = query.trim().toLowerCase().split(/[\s-]+/).filter(Boolean);
  const joined = query.trim().replace(/[\s-]+/g, "");
  const mark = accented(joined);
  const said = (each: Row) => `${each.names} ${each.type ?? ""}`.toLowerCase().split(/\s+/).filter(Boolean);
  const exact = (each: Row) => [asked.join(" "), joined.toLowerCase()].includes((each.type ?? "").toLowerCase()) || each.put.trim() === query.trim();
  const rows =
    asked.length === 0
      ? [...wordsFor(taskTex).map((each) => putFor(each.type, each.tex)), ...FIRST_SHOWN.map((type) => putFor(type))]
      : [
          ...(mark ? [row(`\\${mark.accent}{${GREEK[mark.stem] ? "\\" : ""}${mark.stem}}`, joined, "")] : []),
          ...FIND_ALL.filter(exact),
          ...FIND_ALL.filter((each) => asked.every((word) => said(each).includes(word))),
          ...FIND_ALL.filter((each) => asked.every((word) => said(each).some((name) => name.startsWith(word)))),
        ];
  return rows.filter((each, n) => rows.findIndex((other) => other.put === each.put) === n).slice(0, most);
}

const TAUGHT = ["sqrt n", "sum i=1 to n", "int 0 to 1", "inf", "<=", ">=", "!=", "~~", "+-", "->", "~", "prod i=1 to n", "lim x->0", "n choose k", "[1,2;3,4]"];
const NOT_IN_FIELD = ["lim x->0", "n choose k", "[1,2;3,4]"];

export function wordsFor(taskTex: string[], field = false): { tex: string; type: string }[] {
  const all = plainSubs(taskTex.join(" "));
  const found: { tex: string; type: string }[] = [];
  for (const [, said, stem] of all.matchAll(/\\(bar|overline|hat|widehat|tilde|widetilde|dot|vec)\s*\{?\s*(\\[A-Za-z]+|[A-Za-z])\s*\}?/g)) {
    const accent = TEX_ALIASES[said] ?? said;
    const name = stem.replace("\\", "");
    if (name.length === 1 || GREEK[name]) found.push({ tex: `\\${accent}{${stem}}`, type: name + accent });
  }
  const said = Array.from(all.matchAll(/\\([A-Za-z]+)(\{[pb]?matrix\})?/g), ([, name, matrix]) => (matrix ? "matrix" : (TEX_ALIASES[name] ?? name.replace(/^var(?=epsilon$|phi$)/, ""))));
  for (const name of said) if (GREEK[name]) found.push({ tex: `\\${name}`, type: name });
  for (const type of TAUGHT) {
    const { tex: shown } = putFor(type);
    const name = /^\\begin/.test(shown) ? "matrix" : /^\\([a-z]+)/.exec(shown)![1];
    if (said.includes(name) && !(field && NOT_IN_FIELD.includes(type))) found.push({ tex: shown, type: field ? type.replace(/ .+ to .+/, "") : type });
  }
  for (const [, letter, long, short] of all.matchAll(/(?:^|[^\\A-Za-z])([A-Za-z])_(?:\{([A-Za-z0-9]+)\}|([A-Za-z0-9]))/g)) {
    const under = long ?? short;
    found.push({ tex: `${letter}_{${under.length > 2 ? `\\mathrm{${under}}` : under}}`, type: `${letter}_${under}` });
  }
  if (all.includes("\\frac")) found.push({ tex: "\\frac{a}{b}", type: "a/b" });
  return found.filter((each, n) => found.findIndex((other) => other.type === each.type) === n).slice(0, 6);
}

export function fieldShortcuts<T>(given: Readonly<Record<string, T>>): Record<string, T | string> {
  const mine: Record<string, T | string> = { ...given, inf: "\\infty" };
  delete mine.xx;
  for (const stem of [..."abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ", ...Object.keys(GREEK)])
    for (const accent of ACCENTS) if (accented(stem + accent)) mine[stem + accent] = `\\${accent}{${GREEK[stem] ? "\\" : ""}${stem}}`;
  return mine;
}
