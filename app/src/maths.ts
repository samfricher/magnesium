export type Accent = "bar" | "hat" | "tilde" | "dot" | "vec";

type Tok = {
  k: "num" | "sym" | "fn" | "kw" | "op" | "text";
  v: string;
  sp: boolean;
  at: number;
  end: number;
  kind?: "letter" | "greek" | "upright" | "sign";
  accent?: Accent;
  loose?: boolean;
};

type N =
  | { t: "num"; v: string }
  | { t: "sym"; v: string; kind: "letter" | "greek" | "upright" | "sign"; accent?: Accent }
  | { t: "inf" }
  | { t: "hole" }
  | { t: "neg"; a: N; pm?: boolean }
  | { t: "add"; op: "+" | "-" | "pm" | "cup" | "cap"; a: N; b: N }
  | { t: "mul"; a: N; b: N; dot: boolean }
  | { t: "frac"; a: N; b: N }
  | { t: "pow"; a: N; b: N }
  | { t: "sub"; a: N; b: N }
  | { t: "group"; a: N; open: string; close: string }
  | { t: "list"; items: N[] }
  | { t: "matrix"; rows: N[][]; open: string }
  | { t: "abs"; a: N }
  | { t: "fn"; name: string; args: N[]; paren: boolean; power?: N; base?: N }
  | { t: "apply"; f: N; primes: number; args: N }
  | { t: "rel"; ops: string[]; parts: N[] }
  | { t: "big"; op: "sum" | "prod" | "int" | "lim"; v?: N; lo?: N; hi?: N; body: N }
  | { t: "post"; op: "!" | "%" | "'" | "°"; a: N }
  | { t: "given"; a: N; b: N }
  | { t: "binom"; a: N; b: N };

export const GREEK: Record<string, string> = {
  alpha: "α", beta: "β", gamma: "γ", delta: "δ", epsilon: "ε", zeta: "ζ", eta: "η", theta: "θ", iota: "ι", kappa: "κ",
  lambda: "λ", mu: "μ", nu: "ν", xi: "ξ", pi: "π", rho: "ρ", sigma: "σ", tau: "τ", upsilon: "υ", phi: "φ", chi: "χ",
  psi: "ψ", omega: "ω", Gamma: "Γ", Delta: "Δ", Theta: "Θ", Lambda: "Λ", Xi: "Ξ", Pi: "Π", Sigma: "Σ", Phi: "Φ", Psi: "Ψ", Omega: "Ω",
};
const GREEK_NAME: Record<string, string> = Object.fromEntries(Object.entries(GREEK).map(([name, letter]) => [letter, name]));
GREEK_NAME["ϵ"] = "epsilon";
GREEK_NAME["ϕ"] = "phi";

const FUNCS: Record<string, { tex: string; py: string }> = {
  sqrt: { tex: "\\sqrt", py: "sqrt" },
  root: { tex: "\\sqrt", py: "sqrt" },
  sin: { tex: "\\sin", py: "sin" },
  cos: { tex: "\\cos", py: "cos" },
  tan: { tex: "\\tan", py: "tan" },
  sec: { tex: "\\sec", py: "sec" },
  csc: { tex: "\\csc", py: "csc" },
  cot: { tex: "\\cot", py: "cot" },
  asin: { tex: "\\arcsin", py: "asin" },
  acos: { tex: "\\arccos", py: "acos" },
  atan: { tex: "\\arctan", py: "atan" },
  arcsin: { tex: "\\arcsin", py: "asin" },
  arccos: { tex: "\\arccos", py: "acos" },
  arctan: { tex: "\\arctan", py: "atan" },
  sinh: { tex: "\\sinh", py: "sinh" },
  cosh: { tex: "\\cosh", py: "cosh" },
  tanh: { tex: "\\tanh", py: "tanh" },
  ln: { tex: "\\ln", py: "log" },
  log: { tex: "\\log", py: "log" },
  exp: { tex: "\\exp", py: "exp" },
  max: { tex: "\\max", py: "Max" },
  min: { tex: "\\min", py: "Min" },
};

const KEYWORDS = new Set(["sum", "prod", "int", "lim", "to", "from", "inf", "infinity", "oo", "choose", "given"]);
const UPRIGHT = new Set(["SE", "SD", "MSE", "SSE", "SST", "SSR", "SS", "MS", "CI", "df", "Var", "Cov", "Corr", "Bias", "Pr", "Bin", "Exp", "Poisson", "Geom", "Unif", "Normal", "Bern"]);
const APPLIES = new Set(["f", "g", "h", "F", "G", "P", "E", "L", "M", "N", "Pr", "Var", "Cov", "Corr", "SD", "SE", "Bias", "Bin", "Exp", "Poisson", "Geom", "Unif", "Normal", "Bern", "Phi", "phi", "Gamma"]);
const NO_CLEAN_APPLY = new Set(["E", "N", "Gamma"]);
const SUBBED: Record<string, [string, string]> = { Sxx: ["S", "xx"], Sxy: ["S", "xy"], Syy: ["S", "yy"] };
const ACCENTS: Accent[] = ["bar", "hat", "tilde", "dot", "vec"];
const STOP = new Set([
  "am", "an", "as", "at", "be", "by", "do", "go", "he", "if", "in", "is", "it", "me", "my", "no", "of", "ok", "on", "or", "so", "up", "us", "we",
  "hi", "ha", "oh", "ah", "um", "eh", "yo", "ya", "id", "ie", "eg", "vs", "that", "what", "chat", "yes", "idk", "why", "how", "the", "and", "not",
  "cm", "mm", "km", "kg", "ml", "hr", "ft", "lb", "oz",
]);
const stopped = (word: string): boolean => STOP.has(word.toLowerCase());
const MARKS: Record<string, Accent> = { "̄": "bar", "̅": "bar", "̂": "hat", "̃": "tilde", "̇": "dot", "⃗": "vec" };
const SUPER: Record<string, string> = { "⁰": "0", "¹": "1", "²": "2", "³": "3", "⁴": "4", "⁵": "5", "⁶": "6", "⁷": "7", "⁸": "8", "⁹": "9", "⁺": "+", "⁻": "-", "ⁿ": "n", "ⁱ": "i" };
const SUBS: Record<string, string> = {
  "₀": "0", "₁": "1", "₂": "2", "₃": "3", "₄": "4", "₅": "5", "₆": "6", "₇": "7", "₈": "8", "₉": "9", "₊": "+", "₋": "-",
  "ₐ": "a", "ₑ": "e", "ₕ": "h", "ᵢ": "i", "ⱼ": "j", "ₖ": "k", "ₗ": "l", "ₘ": "m", "ₙ": "n", "ₒ": "o", "ₚ": "p", "ᵣ": "r", "ₛ": "s", "ₜ": "t", "ᵤ": "u", "ᵥ": "v", "ₓ": "x",
};
const UNI_OPS: Record<string, string> = { "−": "-", "–": "-", "×": "*", "·": "*", "⋅": "*", "÷": "/", "≤": "<=", "≥": ">=", "≠": "!=", "≈": "~~", "±": "+-", "→": "->", "∣": "|" };
const SIGN_SYMS: Record<string, string> = {
  "∅": "\\varnothing", "∂": "\\partial", "∇": "\\nabla", "∀": "\\forall", "∃": "\\exists", "∴": "\\therefore",
  "ℝ": "\\mathbb{R}", "ℕ": "\\mathbb{N}", "ℤ": "\\mathbb{Z}", "ℚ": "\\mathbb{Q}",
};
const SIGN_RELS: Record<string, string> = { "∈": "\\in", "∉": "\\notin", "⊂": "\\subset", "∝": "\\propto", "⊥": "\\perp", "⇒": "\\Rightarrow", "⇔": "\\Leftrightarrow" };
const SIGN_OPS = "∪∩°";
const BINDS = new Set(["+", "-", "*", "/", "^", "=", "==", "<", ">", "<=", ">=", "!=", "~~", "~", "->", "+-", "∪", "∩", ...Object.keys(SIGN_RELS)]);
const UNI_WORDS: Record<string, string> = { "√": "sqrt", "∑": "sum", "∏": "prod", "∫": "int", "∞": "inf" };
const TWO = ["<=", ">=", "!=", "+-", "->", "~~", "**", "=="];
const ONE = "+-*/^_=<>()[]{}|,;!~%'";
const RELS: Record<string, string> = { "=": "=", "==": "=", "<": "<", ">": ">", "<=": "\\le", ">=": "\\ge", "!=": "\\ne", "~~": "\\approx", "~": "\\sim", "->": "\\to", ...SIGN_RELS };
const TAIL = /[.?:]+$/;
const NEVER = new Set(["N/A", "n/a", "I/O", "24/7", "w/o", "and/or"]);
const DATE = /^\d{1,4}\/\d{1,2}\/\d{2,4}$/;
const COUNTED = new Set(["page", "pages", "pp", "p", "question", "q", "part", "step", "week", "chapter", "section", "slide", "problem", "exercise", "lecture", "version", "attempt", "try"]);
const INVERSE: Record<string, string> = { sin: "asin", cos: "acos", tan: "atan", sec: "asec", csc: "acsc", cot: "acot", sinh: "asinh", cosh: "acosh", tanh: "atanh" };

function plainUnicode(word: string): string {
  let out = "";
  for (let i = 0; i < word.length; i++) {
    const c = word[i];
    if (SUPER[c] !== undefined || SUBS[c] !== undefined) {
      const table = SUPER[c] !== undefined ? SUPER : SUBS;
      let run = "";
      while (i < word.length && table[word[i]] !== undefined) run += table[word[i++]];
      i -= 1;
      out += `${table === SUPER ? "^" : "_"}(${run})`;
    } else if (c > "\u007f" && /\p{L}/u.test(c) && GREEK_NAME[c] === undefined) out += c.normalize("NFD");
    else out += c;
  }
  return out;
}

function letters(run: string, at: number, sp: boolean, alone: boolean): Tok[] | null {
  const one = (v: string, offset: number, tight: boolean, more: Partial<Tok> = {}): Tok => ({ k: "sym", v, kind: "letter", sp: tight ? false : sp, at: at + offset, end: at + offset + v.length, ...more });
  const whole = (more: Partial<Tok>): Tok[] => [{ k: "sym", v: run, sp, at, end: at + run.length, ...more } as Tok];
  if (stopped(run)) return null;
  if (KEYWORDS.has(run)) return whole({ k: "kw" });
  if (GREEK[run]) return whole({ kind: "greek" });
  if (FUNCS[run]) return whole({ k: "fn" });
  if (UPRIGHT.has(run)) return whole({ kind: "upright" });
  if (SUBBED[run]) {
    const [head, sub] = SUBBED[run];
    const op = (v: string): Tok => ({ k: "op", v, sp: false, at, end: at + run.length });
    return [one(head, 0, false), op("_"), op("("), ...Array.from(sub, (c, n) => one(c, 1 + n, true)), op(")")].map((tok) => ({ ...tok, at, end: at + run.length }));
  }
  for (const accent of ACCENTS) {
    if (!run.endsWith(accent) || run.length === accent.length) continue;
    const stem = run.slice(0, -accent.length);
    if (stem.length === 1) return whole({ v: stem, kind: "letter", accent });
    if (GREEK[stem]) return whole({ v: stem, kind: "greek", accent });
  }
  if (run.length === 1) return [one(run, 0, false)];
  if (run.length === 2 || /^[A-Z]{3}$/.test(run)) return Array.from(run, (c, n) => one(c, n, n > 0, alone ? { loose: true } : {}));
  return null;
}

function wordTokens(word: string, at: number): Tok[] | null {
  const out: Tok[] = [];
  let sp = true;
  let i = 0;
  const push = (tok: Omit<Tok, "sp">) => {
    out.push({ ...tok, sp });
    sp = false;
  };
  while (i < word.length) {
    const c = word[i];
    const here = at + i;
    const number = /^(?:\d+(?:\.\d+)?|\.\d+)(?:[eE][+-]?\d+(?![\d.A-Za-z]))?/.exec(word.slice(i));
    if (number && !(c === "." && out.length > 0 && out[out.length - 1].k === "num")) {
      if (/^0\d/.test(number[0])) return null;
      push({ k: "num", v: number[0], at: here, end: here + number[0].length });
      i += number[0].length;
      continue;
    }
    const before = out[out.length - 1];
    const under = before?.k === "op" && (before.v === "_" || (before.v === "(" && out[out.length - 2]?.k === "op" && out[out.length - 2].v === "_"));
    const label = under ? /^[A-Za-z]{3,}/.exec(word.slice(i)) : null;
    if (label && !GREEK[label[0]]) {
      push({ k: "sym", v: label[0], kind: "upright", at: here, end: here + label[0].length });
      i += label[0].length;
      continue;
    }
    const run = /^[A-Za-z]+/.exec(word.slice(i));
    if (run) {
      const found = letters(run[0], here, sp, run[0].length === word.length);
      if (!found) return null;
      out.push(...found);
      sp = false;
      i += run[0].length;
      continue;
    }
    if (MARKS[c]) {
      const last = out[out.length - 1];
      if (!last || last.k !== "sym" || last.accent) return null;
      last.accent = MARKS[c];
      last.end = here + 1;
      i += 1;
      continue;
    }
    if (GREEK_NAME[c]) {
      push({ k: "sym", v: GREEK_NAME[c], kind: "greek", at: here, end: here + 1 });
      i += 1;
      continue;
    }
    if (SIGN_SYMS[c]) {
      push({ k: "sym", v: c, kind: "sign", at: here, end: here + 1 });
      i += 1;
      continue;
    }
    if (SIGN_RELS[c] || SIGN_OPS.includes(c)) {
      push({ k: "op", v: c, at: here, end: here + 1 });
      i += 1;
      continue;
    }
    if (UNI_WORDS[c]) {
      const v = UNI_WORDS[c];
      push({ k: FUNCS[v] ? "fn" : "kw", v, at: here, end: here + 1 });
      i += 1;
      continue;
    }
    const two = UNI_OPS[c] ?? TWO.find((op) => word.startsWith(op, i));
    if (two) {
      push({ k: "op", v: two === "**" ? "^" : two, at: here, end: here + (UNI_OPS[c] ? 1 : two.length) });
      i += UNI_OPS[c] ? 1 : two.length;
      continue;
    }
    if (ONE.includes(c)) {
      if (c === "'" && /[A-Za-z]/.test(word[i + 1] ?? "")) return null;
      push({ k: "op", v: c, at: here, end: here + 1 });
      i += 1;
      continue;
    }
    return null;
  }
  return out;
}

function tokens(src: string): Tok[] {
  const out: Tok[] = [];
  const text = (at: number, end: number) => {
    if (end > at) out.push({ k: "text", v: src.slice(at, end), sp: true, at, end });
  };
  const kept = /\$\$[\s\S]*?\$\$|\$[^$\n]*\$|`[^`\n]*`|\\[A-Za-z]+\S*|https?:\S+/g;
  let from = 0;
  const plain = (start: number, stop: number) => {
    const piece = src.slice(start, stop);
    let counted = false;
    for (const found of piece.matchAll(/\S+/g)) {
      const at = start + found.index;
      let word = found[0];
      const numbered = counted && /^\d+\/\d+[.,;:?!)]*$/.test(word);
      counted = COUNTED.has(word.toLowerCase().replace(/[.:]+$/, ""));
      if (numbered) {
        text(at, at + word.length);
        continue;
      }
      const tail = NEVER.has(word.replace(TAIL, "")) ? null : TAIL.exec(word);
      if (tail && tail.index > 0) word = word.slice(0, tail.index);
      const flat = plainUnicode(word);
      const made = NEVER.has(word) || DATE.test(word) ? null : wordTokens(flat, 0);
      if (!made) {
        text(at, at + found[0].length);
        continue;
      }
      for (const tok of made) out.push({ ...tok, at, end: at + word.length });
      if (tail && tail.index > 0) text(at + word.length, at + found[0].length);
    }
  };
  for (const found of src.matchAll(kept)) {
    plain(from, found.index);
    text(found.index, found.index + found[0].length);
    from = found.index + found[0].length;
  }
  plain(from, src.length);
  return settled(out, src);
}

function settled(toks: Tok[], src: string): Tok[] {
  const out: Tok[] = [];
  const ranged = (tok: Tok) => tok.k === "kw" && BIG.includes(tok.v);
  const binds = (tok: Tok | undefined) => tok !== undefined && tok.k === "op" && BINDS.has(tok.v);
  for (let i = 0; i < toks.length; i++) {
    const tok = toks[i];
    if (!tok.loose) {
      out.push(tok);
      continue;
    }
    let end = i;
    while (toks[end + 1]?.loose && toks[end + 1].at === tok.at) end += 1;
    const differential = tok.v === "d" && end === i + 1 && out.some((each) => each.k === "kw" && each.v === "int");
    const before = out[out.length - 1];
    const pair = end === i + 1;
    const led = pair && before !== undefined && (before.k === "fn" || ranged(before));
    const within = pair && before !== undefined && before.k !== "text" && out.some((each, n) => ranged(each) && out[n + 1] !== undefined && out[n + 1].k !== "text");
    if (differential || led || within || binds(toks[i - 1]) || binds(toks[end + 1])) out.push(...toks.slice(i, end + 1));
    else out.push({ k: "text", v: src.slice(tok.at, tok.end), sp: true, at: tok.at, end: tok.end });
    i = end;
  }
  return out;
}

class Stop extends Error {}

class Parser {
  at = 0;
  holes = 0;
  abs = 0;
  applied = 0;
  diff = 0;
  toks: Tok[];
  constructor(toks: Tok[]) {
    this.toks = toks;
  }

  get tok(): Tok | undefined {
    return this.toks[this.at];
  }
  get done(): boolean {
    return this.at >= this.toks.length;
  }
  is(v: string, k: Tok["k"] = "op"): boolean {
    const tok = this.tok;
    return tok !== undefined && tok.k === k && tok.v === v;
  }
  take(v: string, k: Tok["k"] = "op"): boolean {
    if (!this.is(v, k)) return false;
    this.at += 1;
    return true;
  }
  hole(): N {
    this.holes += 1;
    return { t: "hole" };
  }
  differential(at = this.at): boolean {
    const d = this.toks[at];
    const v = this.toks[at + 1];
    return this.diff > 0 && d?.k === "sym" && d.v === "d" && !d.accent && v?.k === "sym" && !v.sp && v.kind !== "upright";
  }
  operand(tok: Tok | undefined = this.tok): boolean {
    if (!tok) return false;
    if (tok.k === "num" || tok.k === "sym" || tok.k === "fn") return !this.differential();
    if (tok.k === "kw") return ["sum", "prod", "int", "lim", "inf", "infinity", "oo"].includes(tok.v);
    if (tok.k === "op") return tok.v === "(" || tok.v === "[" || tok.v === "{" || (tok.v === "|" && this.abs === 0 && this.applied === 0);
    return false;
  }

  list(): N {
    const items = [this.given()];
    while (this.take(",")) items.push(this.done || this.is(")") || this.is("]") || this.is(";") ? this.hole() : this.given());
    return items.length === 1 ? items[0] : { t: "list", items };
  }
  given(): N {
    const a = this.rel();
    if ((this.is("|") && this.abs === 0 && this.applied > 0) || this.is("given", "kw")) {
      this.at += 1;
      return { t: "given", a, b: this.rel() };
    }
    return a;
  }
  rel(): N {
    const parts = [this.add()];
    const ops: string[] = [];
    while (this.tok?.k === "op" && RELS[this.tok.v] !== undefined) {
      ops.push(this.tok.v);
      this.at += 1;
      parts.push(this.add());
    }
    return ops.length === 0 ? parts[0] : { t: "rel", ops, parts };
  }
  signed(next: () => N): N {
    if (this.take("-")) return { t: "neg", a: next() };
    if (this.take("+-")) return { t: "neg", a: next(), pm: true };
    this.take("+");
    return next();
  }
  add(tight = false): N {
    let a = this.signed(() => this.mul(tight));
    while (this.tok?.k === "op") {
      const tok = this.tok!;
      if (tight && tok.sp) break;
      const op = tok.v === "+" ? "+" : tok.v === "-" ? "-" : tok.v === "+-" ? "pm" : tok.v === "∪" ? "cup" : tok.v === "∩" ? "cap" : null;
      if (!op) break;
      this.at += 1;
      a = { t: "add", op, a, b: this.mul(tight) };
    }
    return a;
  }
  mul(tight = false): N {
    let a = this.factor();
    for (;;) {
      const tok = this.tok;
      if (!tok || (tight && tok.sp)) break;
      if (tok.k === "op" && tok.v === "*") {
        this.at += 1;
        a = { t: "mul", a, b: this.signed(() => this.factor()), dot: true };
      } else if (tok.k === "op" && tok.v === "/") {
        this.at += 1;
        a = { t: "frac", a, b: this.signed(() => this.factor()) };
      } else if (tok.k === "kw" && tok.v === "choose") {
        this.at += 1;
        a = { t: "binom", a, b: this.factor() };
      } else if (this.operand(tok) && !(tight && tok.k === "op")) a = { t: "mul", a, b: this.factor(), dot: false };
      else break;
    }
    return a;
  }
  tightProduct(): N {
    let a = this.factor();
    while (this.tok && !this.tok.sp && this.operand() && this.tok.k !== "op") a = { t: "mul", a, b: this.factor(), dot: false };
    return a;
  }
  unit(): N {
    if (this.done) return this.hole();
    return this.add(true);
  }
  factor(): N {
    let a = this.postfix(this.atom());
    if (this.take("^")) {
      a = { t: "pow", a, b: this.signed(() => this.exponent()) };
      if (this.is("_")) a = this.postfix(a);
    }
    return a;
  }
  exponent(): N {
    const a = this.postfix(this.atom(), false);
    return this.take("^") ? { t: "pow", a, b: this.signed(() => this.exponent()) } : a;
  }
  postfix(start: N, subs = true): N {
    let a = start;
    for (;;) {
      const tok = this.tok;
      if (!tok) break;
      if (tok.k === "op" && tok.v === "_") {
        if (!subs) break;
        this.at += 1;
        a = { t: "sub", a, b: this.subscript() };
      } else if (tok.k === "num" && !tok.sp && a.t === "sym" && a.kind !== "upright" && /^\d+$/.test(tok.v)) {
        this.at += 1;
        a = { t: "sub", a, b: { t: "num", v: tok.v } };
      } else if (tok.k === "op" && (tok.v === "!" || tok.v === "%" || tok.v === "°" || (tok.v === "'" && !tok.sp))) {
        this.at += 1;
        a = { t: "post", op: tok.v as "!" | "%" | "'" | "°", a };
      } else break;
    }
    return a;
  }
  subscript(): N {
    const tok = this.tok;
    if (!tok) return this.hole();
    if (tok.k === "op" && (tok.v === "(" || tok.v === "{")) return this.atom();
    if (tok.k === "num") {
      this.at += 1;
      return { t: "num", v: tok.v };
    }
    if (tok.k !== "sym") return this.hole();
    let a = this.symbol();
    while (this.tok?.k === "sym" && !this.tok.sp && this.tok.at === tok.at) a = { t: "mul", a, b: this.symbol(), dot: false };
    return a;
  }
  symbol(): N {
    const tok = this.tok!;
    this.at += 1;
    return { t: "sym", v: tok.v, kind: tok.kind ?? "letter", ...(tok.accent ? { accent: tok.accent } : {}) };
  }
  bracket(): N {
    const open = this.tok!.v;
    this.at += 1;
    if (open === "{") {
      const inner = this.done || this.is("}") ? this.hole() : this.list();
      if (!this.take("}") && !this.done) throw new Stop();
      return { t: "group", a: inner, open: "", close: "" };
    }
    const absWas = this.abs;
    const appliedWas = this.applied;
    this.abs = 0;
    this.applied = 0;
    const rows: N[][] = [];
    const row = (): N[] => {
      if (this.done || this.is(")") || this.is("]") || this.is(";")) return [this.hole()];
      const found = this.list();
      return found.t === "list" ? found.items : [found];
    };
    rows.push(row());
    while (this.take(";")) rows.push(row());
    this.abs = absWas;
    this.applied = appliedWas;
    let close = open === "(" ? ")" : "]";
    if (this.is(")") || this.is("]")) {
      close = this.tok!.v;
      this.at += 1;
    } else if (!this.done) throw new Stop();
    if (rows.length > 1) return { t: "matrix", rows, open };
    const inner: N = rows[0].length === 1 ? rows[0][0] : { t: "list", items: rows[0] };
    return { t: "group", a: inner, open, close };
  }
  atom(): N {
    const tok = this.tok;
    if (!tok) return this.hole();
    if (tok.k === "num") {
      this.at += 1;
      return { t: "num", v: tok.v };
    }
    if (tok.k === "op") {
      if (tok.v === "(" || tok.v === "[" || tok.v === "{") return this.bracket();
      if (tok.v === "|" && this.abs === 0) {
        this.at += 1;
        this.abs += 1;
        const appliedWas = this.applied;
        this.applied = 0;
        const inner = this.done || this.is("|") ? this.hole() : this.add();
        this.applied = appliedWas;
        this.abs -= 1;
        if (!this.take("|") && !this.done) throw new Stop();
        return { t: "abs", a: inner };
      }
      return this.hole();
    }
    if (tok.k === "sym") {
      if (this.differential()) return this.hole();
      const sym = this.symbol();
      if (tok.kind === "sign" && (tok.v === "∂" || tok.v === "∇") && this.tok && !this.tok.sp && this.operand() && this.tok.k !== "op") {
        return { t: "mul", a: sym, b: this.postfix(this.atom()), dot: false };
      }
      let primes = 0;
      while (this.is("'") && !this.tok!.sp && this.toks[this.at + 1]?.v === "(") {
        primes += 1;
        this.at += 1;
      }
      const name = sym.t === "sym" ? sym.v : "";
      if (this.is("(") && !this.tok!.sp && APPLIES.has(name) && sym.t === "sym" && !sym.accent) {
        this.applied += 1;
        const args = this.bracket();
        this.applied -= 1;
        return { t: "apply", f: sym, primes, args };
      }
      return sym;
    }
    if (tok.k === "fn") {
      this.at += 1;
      let base: N | undefined;
      let power: N | undefined;
      if (this.is("_") && !this.tok!.sp) {
        this.at += 1;
        base = this.subscript();
      }
      if (this.is("^") && !this.tok!.sp) {
        this.at += 1;
        power = this.signed(() => this.postfix(this.atom()));
      }
      if (this.is("(")) {
        const inner = this.bracket();
        const args = inner.t === "group" && inner.a.t === "list" ? inner.a.items : inner.t === "group" ? [inner.a] : [inner];
        return { t: "fn", name: tok.v, args, paren: true, ...(base ? { base } : {}), ...(power ? { power } : {}) };
      }
      const arg = this.done || !this.operand() ? this.hole() : this.tightProduct();
      return { t: "fn", name: tok.v, args: [arg], paren: false, ...(base ? { base } : {}), ...(power ? { power } : {}) };
    }
    if (tok.k === "kw") {
      if (tok.v === "inf" || tok.v === "infinity" || tok.v === "oo") {
        this.at += 1;
        return { t: "inf" };
      }
      if (tok.v === "sum" || tok.v === "prod" || tok.v === "int") return this.big(tok.v);
      if (tok.v === "lim") return this.limit();
    }
    return this.hole();
  }
  ahead(word: string): boolean {
    let depth = 0;
    for (let i = this.at; i < this.toks.length; i++) {
      const tok = this.toks[i];
      if (tok.k === "op" && (tok.v === "(" || tok.v === "[" || tok.v === "{")) depth += 1;
      else if (tok.k === "op" && (tok.v === ")" || tok.v === "]" || tok.v === "}")) depth -= 1;
      else if (depth === 0 && tok.k === "kw" && tok.v === word) return true;
      else if (depth === 0 && tok.k === "kw" && ["sum", "prod", "int", "lim"].includes(tok.v)) return false;
      if (depth < 0) return false;
    }
    return false;
  }
  bound(under = false): N {
    if (this.is("(") || this.is("{")) {
      const inner = this.bracket();
      return inner.t === "group" ? inner.a : inner;
    }
    const one = () => (under ? this.signed(() => this.postfix(this.atom())) : this.unit());
    const a = one();
    if (this.is("=") && !this.tok!.sp) {
      this.at += 1;
      return { t: "rel", ops: ["="], parts: [a, one()] };
    }
    return a;
  }
  big(op: "sum" | "prod" | "int"): N {
    this.at += 1;
    let lower: N | undefined;
    let hi: N | undefined;
    if (this.is("_") && !this.tok!.sp) {
      this.at += 1;
      lower = this.bound(true);
      if (this.is("^")) {
        this.at += 1;
        hi = this.bound();
      }
    } else {
      this.take("from", "kw");
      if (this.ahead("to")) {
        lower = this.is("to", "kw") ? this.hole() : this.rel();
        if (!this.take("to", "kw")) throw new Stop();
        hi = this.unit();
      }
    }
    let v: N | undefined;
    let lo = lower;
    if (lower?.t === "rel" && lower.ops.length === 1 && lower.ops[0] === "=" && lower.parts[0].t === "sym") {
      v = lower.parts[0];
      lo = lower.parts[1];
    }
    if (op !== "int") {
      const body = this.done || !this.operand() ? this.hole() : this.mul();
      return { t: "big", op, body, ...(v ? { v } : {}), ...(lo ? { lo } : {}), ...(hi ? { hi } : {}) };
    }
    this.diff += 1;
    const body = this.done || (!this.operand() && !this.is("-")) ? (this.differential() ? { t: "num" as const, v: "1" } : this.hole()) : this.add();
    let d: N | undefined;
    if (this.differential()) {
      this.at += 1;
      d = this.symbol();
    }
    this.diff -= 1;
    return { t: "big", op, body, ...(d ? { v: d } : {}), ...(lo ? { lo } : {}), ...(hi ? { hi } : {}) };
  }
  limit(): N {
    this.at += 1;
    let v: N | undefined;
    let lo: N | undefined;
    const under = this.take("_");
    const wrapped = under && (this.is("(") || this.is("{"));
    if (wrapped) this.at += 1;
    if (this.tok?.k === "sym") {
      v = this.symbol();
      if (this.take("->") || this.take("to", "kw")) lo = this.signed(() => this.unit());
      else lo = this.hole();
    }
    if (wrapped && !this.take(")") && !this.take("}") && !this.done) throw new Stop();
    const body = this.done || !this.operand() ? this.hole() : this.mul();
    return { t: "big", op: "lim", body, ...(v ? { v } : {}), ...(lo ? { lo } : {}) };
  }
}

const inner = (node: N): N => (node.t === "group" && (node.open === "(" || node.open === "") && node.a.t !== "list" ? node.a : node);

function texNum(v: string): string {
  const sci = /^(.*?)[eE]([+-]?\d+)$/.exec(v);
  const plain = (text: string) => (text.startsWith(".") ? `0${text}` : text);
  return sci ? `${plain(sci[1])} \\times 10^{${Number(sci[2])}}` : plain(v);
}

function tex(node: N): string {
  switch (node.t) {
    case "num":
      return texNum(node.v);
    case "sym": {
      const base = node.kind === "greek" ? `\\${node.v}` : node.kind === "upright" ? `\\mathrm{${node.v}}` : node.kind === "sign" ? SIGN_SYMS[node.v] : node.v;
      return node.accent ? `\\${node.accent}{${base}}` : base;
    }
    case "inf":
      return "\\infty";
    case "hole":
      return "\\square";
    case "neg":
      return `${node.pm ? "\\pm " : "-"}${tex(node.a)}`;
    case "add":
      return `${tex(node.a)} ${node.op === "pm" ? "\\pm" : node.op === "cup" ? "\\cup" : node.op === "cap" ? "\\cap" : node.op} ${tex(node.b)}`;
    case "mul": {
      const right = node.b.t === "neg" ? `\\left(${tex(node.b)}\\right)` : tex(node.b);
      const first = leading(node.b);
      const dot = node.dot ? first === "num" || leading(node.a, true) === "num" : first === "num";
      return `${tex(node.a)}${dot ? " \\cdot " : " "}${right}`;
    }
    case "frac":
      return `\\frac{${tex(inner(node.a))}}{${tex(inner(node.b))}}`;
    case "pow": {
      const wrap = node.a.t === "frac" || node.a.t === "mul" || node.a.t === "neg" || node.a.t === "big" || (node.a.t === "fn" && !node.a.paren);
      const base = wrap ? `\\left(${tex(node.a)}\\right)` : node.a.t === "post" || node.a.t === "pow" ? `{${tex(node.a)}}` : tex(node.a);
      return `${base}^{${tex(inner(node.b))}}`;
    }
    case "sub":
      return `${node.a.t === "post" ? `{${tex(node.a)}}` : tex(node.a)}_{${tex(inner(node.b))}}`;
    case "group": {
      if (node.open === "") return tex(node.a);
      return `\\left${node.open} ${tex(node.a)} \\right${node.close}`;
    }
    case "list":
      return node.items.map(tex).join(", ");
    case "matrix": {
      const kind = node.open === "(" ? "pmatrix" : "bmatrix";
      return `\\begin{${kind}} ${node.rows.map((row) => row.map(tex).join(" & ")).join(" \\\\ ")} \\end{${kind}}`;
    }
    case "abs":
      return `\\left| ${tex(node.a)} \\right|`;
    case "fn": {
      const fn = FUNCS[node.name];
      if (fn.py === "sqrt") return `\\sqrt${node.base ? `[${tex(inner(node.base))}]` : ""}{${node.args.map((arg) => tex(inner(arg))).join(", ")}}`;
      const head = `${fn.tex}${node.base ? `_{${tex(inner(node.base))}}` : ""}${node.power ? `^{${tex(inner(node.power))}}` : ""}`;
      return node.paren ? `${head}\\left( ${node.args.map(tex).join(", ")} \\right)` : `${head} ${tex(node.args[0])}`;
    }
    case "apply":
      return `${tex(node.f)}${"'".repeat(node.primes)}${tex(node.args)}`;
    case "rel":
      return node.parts.map((part, n) => (n === 0 ? tex(part) : `${RELS[node.ops[n - 1]]} ${tex(part)}`)).join(" ");
    case "big": {
      if (node.op === "lim") return `\\lim${node.v ? `_{${tex(node.v)} \\to ${node.lo ? tex(node.lo) : "\\square"}}` : ""} ${tex(node.body)}`;
      const head = node.op === "sum" ? "\\sum" : node.op === "prod" ? "\\prod" : "\\int";
      const under = node.op !== "int" && node.v && node.lo ? `${tex(node.v)} = ${tex(node.lo)}` : node.lo ? tex(node.lo) : "";
      const limits = `${under ? `_{${under}}` : ""}${node.hi ? `^{${tex(inner(node.hi))}}` : ""}`;
      if (node.op !== "int") return `${head}${limits} ${tex(node.body)}`;
      return `${head}${limits} ${tex(node.body)}${node.v ? ` \\, d${tex(node.v)}` : ""}`;
    }
    case "post":
      return `${tex(node.a)}${node.op === "%" ? "\\%" : node.op === "°" ? "^{\\circ}" : node.op}`;
    case "given":
      return `${tex(node.a)} \\mid ${tex(node.b)}`;
    case "binom":
      return `\\binom{${tex(inner(node.a))}}{${tex(inner(node.b))}}`;
  }
}

function leading(node: N, last = false): string {
  switch (node.t) {
    case "mul":
    case "frac":
      return last && node.t === "mul" ? leading(node.b, true) : node.t === "frac" ? "frac" : leading(node.a);
    case "pow":
    case "sub":
    case "post":
      return last ? node.t : leading(node.a);
    default:
      return node.t;
  }
}

class NoClean extends Error {}

function pyName(node: N): string {
  if (node.t === "sym") {
    const base = node.v === "lambda" ? "lamda" : node.v;
    return `${base}${node.accent ?? ""}`;
  }
  if (node.t === "num" && /^\d+$/.test(node.v)) return node.v;
  if (node.t === "mul" && !node.dot) return `${pyName(node.a)}${pyName(node.b)}`;
  if (node.t === "group" && node.a.t !== "list") return pyName(node.a);
  throw new NoClean();
}

function py(node: N, need: number): string {
  const at = (level: number, text: string) => (level < need ? `(${text})` : text);
  switch (node.t) {
    case "num":
      return node.v.startsWith(".") ? `0${node.v}` : node.v;
    case "sym":
      if (node.kind === "sign") throw new NoClean();
      if (node.kind === "letter" && node.v === "e" && !node.accent) return "E";
      return pyName(node);
    case "inf":
      return "oo";
    case "hole":
      throw new NoClean();
    case "neg":
      if (node.pm) throw new NoClean();
      return at(1, `-${py(node.a, 2)}`);
    case "add":
      if (node.op !== "+" && node.op !== "-") throw new NoClean();
      return at(1, `${py(node.a, 1)} ${node.op} ${py(node.b, 2)}`);
    case "mul":
      if (!node.dot && node.a.t === "post" && node.a.op === "%") throw new NoClean();
      return at(2, `${py(node.a, 2)}*${py(node.b, 3)}`);
    case "frac":
      return at(2, `${py(node.a, 2)}/${py(node.b, 3)}`);
    case "pow":
      return at(4, `${py(node.a, 5)}**${py(node.b, 4)}`);
    case "sub":
      if (node.a.t !== "sym" || node.a.kind === "upright") throw new NoClean();
      return `${pyName(node.a)}_${pyName(node.b)}`;
    case "group": {
      if (node.a.t !== "list") return py(node.a, need);
      const items = node.a.items.map((item) => py(item, 0)).join(", ");
      if (node.open === "(" && node.close === "]" && node.a.items.length === 2) return `Interval.Lopen(${items})`;
      if (node.open === "[" && node.close === ")" && node.a.items.length === 2) return `Interval.Ropen(${items})`;
      return `(${items})`;
    }
    case "list":
      return `(${node.items.map((item) => py(item, 0)).join(", ")})`;
    case "matrix":
      return `Matrix([${node.rows.map((row) => `[${row.map((cell) => py(cell, 0)).join(", ")}]`).join(", ")}])`;
    case "abs":
      return `Abs(${py(node.a, 0)})`;
    case "fn": {
      const args = node.args.map((arg) => py(arg, 0));
      let name = FUNCS[node.name].py;
      if (node.base) {
        if (name === "sqrt" && args.length === 1) name = "root";
        else if (node.name !== "log" || args.length !== 1) throw new NoClean();
        args.push(py(node.base, 0));
      }
      const power = node.power ? inner(node.power) : undefined;
      if (power && power.t === "neg" && !power.pm && power.a.t === "num" && power.a.v === "1" && INVERSE[name]) return `${INVERSE[name]}(${args.join(", ")})`;
      const called = `${name}(${args.join(", ")})`;
      return power ? at(4, `${called}**${py(power, 4)}`) : called;
    }
    case "apply": {
      const name = pyName(node.f);
      if (node.primes > 0 || NO_CLEAN_APPLY.has(name)) throw new NoClean();
      const args = node.args.t === "group" && node.args.a.t === "list" ? node.args.a.items : node.args.t === "group" ? [node.args.a] : [node.args];
      return `${name}(${args.map((arg) => py(arg, 0)).join(", ")})`;
    }
    case "rel": {
      const pair = (op: string, a: string, b: string) => {
        if (op === "=" || op === "==") return `Eq(${a}, ${b})`;
        if (op === "!=") return `Ne(${a}, ${b})`;
        if (op === "<" || op === ">" || op === "<=" || op === ">=") return `${a} ${op} ${b}`;
        throw new NoClean();
      };
      const sides = node.parts.map((part) => py(part, 1));
      const pairs = node.ops.map((op, n) => pair(op, sides[n], sides[n + 1]));
      if (pairs.length === 1) return at(0.5, pairs[0]);
      if (node.ops.every((op) => op === "=" || op === "==")) throw new NoClean();
      return at(0.5, pairs.map((each) => (each.startsWith("Eq(") || each.startsWith("Ne(") ? each : `(${each})`)).join(" & "));
    }
    case "big": {
      if (!node.v) throw new NoClean();
      const v = pyName(node.v);
      const body = py(node.body, 0);
      if (node.op === "lim") {
        if (!node.lo) throw new NoClean();
        return `Limit(${body}, ${v}, ${py(node.lo, 0)})`;
      }
      const name = node.op === "sum" ? "Sum" : node.op === "prod" ? "Product" : "Integral";
      if (node.lo && node.hi) return `${name}(${body}, (${v}, ${py(node.lo, 0)}, ${py(node.hi, 0)}))`;
      if (node.op === "int" && !node.lo && !node.hi) return `Integral(${body}, ${v})`;
      throw new NoClean();
    }
    case "post":
      if (node.op === "!") return `factorial(${py(node.a, 0)})`;
      if (node.op === "%") return `(${py(node.a, 2)}/100)`;
      throw new NoClean();
    case "given":
      throw new NoClean();
    case "binom":
      return `binomial(${py(node.a, 0)}, ${py(node.b, 0)})`;
  }
}

function drawn(node: N): boolean {
  switch (node.t) {
    case "num":
      return /[eE]/.test(node.v);
    case "hole":
      return false;
    case "sym":
      return node.kind === "greek" || node.kind === "sign" || node.accent !== undefined;
    case "inf":
    case "frac":
    case "pow":
    case "sub":
    case "matrix":
    case "big":
    case "binom":
      return true;
    case "neg":
      return node.pm === true || drawn(node.a);
    case "add":
      return (node.op !== "+" && node.op !== "-") || drawn(node.a) || drawn(node.b);
    case "mul":
      return drawn(node.a) || drawn(node.b);
    case "group":
    case "abs":
      return drawn(node.a);
    case "list":
      return node.items.some(drawn);
    case "fn":
      return FUNCS[node.name].py === "sqrt" || node.power !== undefined || node.base !== undefined || node.args.some(drawn);
    case "apply":
      return drawn(node.args);
    case "rel":
      return node.ops.some((op) => op !== "=" && op !== "<" && op !== ">") || node.parts.some(drawn);
    case "post":
      return node.op === "°" || drawn(node.a);
    case "given":
      return drawn(node.a) || drawn(node.b);
  }
}

export type MathsPart = { kind: "text"; text: string } | { kind: "maths"; src: string; tex: string; expr: string | null; whole: boolean };

export type MathsLine = { parts: MathsPart[]; any: boolean; expr: string | null };

type Run = { toks: Tok[]; from: number; to: number };

function parseRun(toks: Tok[]): { node: N; holes: number } | null {
  const parser = new Parser(toks);
  try {
    const node = parser.list();
    if (!parser.done) return null;
    return { node, holes: parser.holes };
  } catch (error) {
    if (error instanceof Stop) return null;
    throw error;
  }
}

function trimmed(run: Run, first: boolean): Run {
  let toks = run.toks;
  while (toks.length > 0 && toks[toks.length - 1].k === "op" && (toks[toks.length - 1].v === "," || toks[toks.length - 1].v === ";")) {
    let depth = 0;
    for (const tok of toks) if (tok.k === "op") depth += "([{".includes(tok.v) ? 1 : ")]}".includes(tok.v) ? -1 : 0;
    if (depth > 0) break;
    toks = toks.slice(0, -1);
  }
  const lead = toks[0];
  if (!first && toks.length > 1 && lead.k === "sym" && !lead.accent && (lead.v === "a" || lead.v === "A" || lead.v === "I") && toks[1].sp && toks[1].at !== lead.at) toks = toks.slice(1);
  if (toks.length === 0) return { toks, from: run.from, to: run.from };
  return { toks, from: toks[0].at, to: toks[toks.length - 1].end };
}

export function readLine(src: string, open = false): MathsLine {
  if (src.trimStart().startsWith("/")) return { parts: src === "" ? [] : [{ kind: "text", text: src }], any: false, expr: null };
  if (!src.includes("\n")) return readOne(src, open);
  const lines = src.split("\n");
  const parts: MathsPart[] = [];
  let any = false;
  let expr: string | null = null;
  lines.forEach((each, n) => {
    const read = readOne(each, open && n === lines.length - 1);
    if (n > 0) parts.push({ kind: "text", text: "\n" });
    parts.push(...read.parts);
    any = any || read.any;
    if (each.trim() !== "") expr = read.expr;
  });
  return { parts, any, expr };
}

const BIG = ["sum", "prod", "int", "lim"];

function readOne(src: string, open: boolean): MathsLine {
  const toks = tokens(src);
  const runs: Run[] = [];
  let current: Tok[] = [];
  const close = () => {
    if (current.length > 0) runs.push({ toks: current, from: current[0].at, to: current[current.length - 1].end });
    current = [];
  };
  for (const tok of toks) {
    const loose = tok.k === "kw" && (tok.v === "to" || tok.v === "from") && !current.some((each) => each.k === "kw" && BIG.includes(each.v));
    if (tok.k === "text" || loose) close();
    else current.push(tok);
  }
  close();
  const parts: MathsPart[] = [];
  let at = 0;
  const text = (to: number) => {
    if (to > at) parts.push({ kind: "text", text: src.slice(at, to) });
    at = Math.max(at, to);
  };
  let any = false;
  let sole: string | null = null;
  runs.forEach((raw, n) => {
    const last = n === runs.length - 1 && raw.to >= src.trimEnd().length;
    const run = trimmed(raw, raw.from === 0 || src.slice(0, raw.from).trim() === "");
    if (run.toks.length === 0) return;
    const lead = run.toks[0];
    if (run.toks.some((tok) => tok.k === "kw" && tok.v === "choose") && lead.k === "sym" && lead.v === "I") return;
    const read = parseRun(run.toks);
    if (!read) return;
    const top = read.node;
    if (top.t === "big" && top.op !== "int" && !top.lo && !top.hi && top.body.t === "sym" && !top.body.accent && ["I", "a", "A"].includes(top.body.v)) return;
    const whole = read.holes === 0;
    if (!whole && !(open && last)) return;
    const alone = src.slice(0, run.from).trim() === "" && src.slice(run.to).trim() === "";
    let expr: string | null = null;
    if (whole) {
      try {
        const chain = top.t === "rel" && top.ops.length > 1 && top.ops.every((op) => op === "=" || op === "==");
        expr = py(chain ? top.parts[top.parts.length - 1] : top, 0);
      } catch (error) {
        if (!(error instanceof NoClean)) throw error;
      }
    }
    if (alone && whole) sole = expr;
    if (!drawn(read.node)) return;
    text(run.from);
    parts.push({ kind: "maths", src: src.slice(run.from, run.to), tex: tex(read.node), expr, whole });
    at = run.to;
    any = true;
  });
  text(src.length);
  return { parts, any, expr: sole };
}

export type TexSpan = { from: number; to: number; tex: string; display: boolean };

export function texSpans(src: string): TexSpan[] {
  const found: TexSpan[] = [];
  let at = 0;
  while (at < src.length) {
    if (src[at] === "\\") {
      at += 2;
      continue;
    }
    if (src[at] !== "$") {
      at += 1;
      continue;
    }
    const display = src[at + 1] === "$";
    const start = at + (display ? 2 : 1);
    let to = -1;
    if (display) to = src.indexOf("$$", start);
    else if (src[start] !== undefined && !/\s/.test(src[start])) {
      for (let j = start; j < src.length && src[j] !== "\n"; j++) {
        if (src[j] === "\\") j += 1;
        else if (src[j] === "$") {
          if (!/\s/.test(src[j - 1]) && !/\d/.test(src[j + 1] ?? "")) to = j;
          break;
        }
      }
    }
    const tex = to === -1 ? "" : src.slice(start, to).trim();
    if (tex === "") {
      at = start;
      continue;
    }
    const end = to + (display ? 2 : 1);
    found.push({ from: at, to: end, tex, display });
    at = end;
  }
  return found;
}

export function sentMaths(src: string): { text: string; expr: string | null } {
  const given = src.trimStart().startsWith("/") ? [] : texSpans(src);
  if (given.length > 0) {
    let at = 0;
    let text = "";
    for (const span of given) {
      text += sentMaths(src.slice(at, span.from)).text + src.slice(span.from, span.to);
      at = span.to;
    }
    text += sentMaths(src.slice(at)).text;
    const sole = given.length === 1 && src.slice(0, given[0].from).trim() === "" && src.slice(given[0].to).trim() === "";
    return { text, expr: sole ? fieldMaths(given[0].tex).expr : null };
  }
  const line = readLine(src);
  if (!line.any) return { text: src, expr: line.expr };
  return { text: line.parts.map((part) => (part.kind === "text" ? part.text : `$${part.tex}$`)).join(""), expr: line.expr };
}

export function largeTex(tex: string): string {
  return `\\displaystyle ${tex.replace(/\\frac(?![A-Za-z])/g, "\\dfrac")}`;
}

const NAMED = [...Object.keys(GREEK), ...Object.keys(FUNCS), ...KEYWORDS, ...UPRIGHT, ...Object.keys(SUBBED)];

function mayBecomeMaths(word: string): boolean {
  if (NAMED.some((name) => name.startsWith(word))) return true;
  const stems = [word.slice(0, 1), ...Object.keys(GREEK).filter((name) => word.startsWith(name))];
  return stems.some((stem) => word.length > stem.length && ACCENTS.some((accent) => accent.startsWith(word.slice(stem.length))));
}

export function mathsAmongWords(text: string): boolean {
  const lines = text.split("\n");
  if (!lines.some((each) => previewOf(each, true) !== null)) return false;
  const begun = /[A-Za-z]+$/.exec(text);
  const settled = begun && mayBecomeMaths(begun[0]) ? [...lines.slice(0, -1), lines[lines.length - 1].slice(0, -begun[0].length)] : lines;
  return settled.some((each) => readLine(each, true).parts.some((part) => part.kind === "text" && /\p{L}/u.test(part.text)));
}

export function previewOf(src: string, large = false): string | null {
  const line = readLine(src, true);
  if (!line.any) return null;
  const shown = (tex: string) => (large ? largeTex(tex) : tex);
  return line.parts.map((part) => (part.kind === "text" ? part.text : `$${shown(part.tex)}$`)).join("");
}

const TEX_OPS: Record<string, string> = {
  le: "<=", leq: "<=", ge: ">=", geq: ">=", ne: "!=", neq: "!=", approx: "~~", sim: "~", to: "->", rightarrow: "->", pm: "+-",
  cdot: "*", times: "*", div: "/", infty: " inf ", lbrack: "[", rbrack: "]", vert: "|", lvert: "|", rvert: "|", mid: "|",
  differentialD: "d", exponentialE: "e", imaginaryI: "i", sum: " sum", prod: " prod", int: " int", lim: " lim", displaystyle: "",
  quad: " ", left: "", right: "", lparen: "(", rparen: ")",
  in: " ∈ ", notin: " ∉ ", cup: " ∪ ", cap: " ∩ ", subset: " ⊂ ", varnothing: " ∅ ", emptyset: " ∅ ", partial: " ∂", nabla: " ∇",
  forall: " ∀", exists: " ∃", propto: " ∝ ", perp: " ⊥ ", therefore: " ∴ ", Rightarrow: " ⇒ ", implies: " ⇒ ", Leftrightarrow: " ⇔ ", iff: " ⇔ ",
};
const TEX_SETS: Record<string, string> = { R: "ℝ", N: "ℕ", Z: "ℤ", Q: "ℚ" };
const TEX_ACCENTS: Record<string, Accent> = { bar: "bar", overline: "bar", hat: "hat", widehat: "hat", tilde: "tilde", widetilde: "tilde", dot: "dot", vec: "vec" };

class NoRead extends Error {}

const plainSubs = (tex: string): string =>
  tex.replace(/_\s*\{\s*\\(?:mathrm|text|operatorname|mathit)\s*\{\s*([A-Za-z]+)\s*\}\s*\}/g, "_{$1}").replace(/_\s*\{\s*\\(max|min)\s*\}/g, "_{$1}");

export function enclosed(text: string): boolean {
  if (!text.startsWith("(") || !text.endsWith(")")) return false;
  let depth = 0;
  for (let i = 0; i < text.length; i++) {
    if (text[i] === "(") depth += 1;
    else if (text[i] === ")") depth -= 1;
    if (depth === 0 && i < text.length - 1) return false;
  }
  return depth === 0;
}

function wrapped(given: string): string {
  const text = given.trim();
  return text === "" || /^[A-Za-z0-9.]+$/.test(text) || enclosed(text) ? text : `(${text})`;
}

export function fromTex(given: string): string | null {
  const src = plainSubs(given);
  let at = 0;
  const peek = () => src[at];
  const command = (): string | null => {
    const found = /^\\([A-Za-z]+)/.exec(src.slice(at));
    return found ? found[1] : null;
  };
  const group = (): string => {
    while (peek() === " ") at += 1;
    if (peek() === "{") {
      at += 1;
      const body = seq((rest) => rest.startsWith("}"));
      if (peek() !== "}") throw new NoRead();
      at += 1;
      return body;
    }
    if (peek() === undefined) throw new NoRead();
    return one();
  };
  const word = (): string => {
    while (peek() === " ") at += 1;
    const found = /^\{\s*([A-Za-z]+)\s*\}/.exec(src.slice(at));
    if (!found) throw new NoRead();
    at += found[0].length;
    return found[1];
  };
  const one = (): string => {
    const c = peek();
    const name = command();
    if (name !== null) {
      at += name.length + 1;
      if (name === "frac" || name === "dfrac" || name === "tfrac") return `(${wrapped(group())}/${wrapped(group())})`;
      if (name === "binom") return `((${group()}) choose (${group()}))`;
      if (name === "placeholder") {
        const skipped = /^(\[[^\]]*\])?\{[^}]*\}/.exec(src.slice(at));
        if (skipped) at += skipped[0].length;
        return "";
      }
      if (name === "sqrt") {
        const index = /^\[\s*(\d+)\s*\]/.exec(src.slice(at));
        if (peek() === "[" && !index) throw new NoRead();
        if (index) at += index[0].length;
        return ` sqrt${index ? `_${index[1]}` : ""}(${group()})`;
      }
      if (name === "mathbb") {
        const set = TEX_SETS[word()];
        if (!set) throw new NoRead();
        return ` ${set} `;
      }
      if (TEX_ACCENTS[name]) {
        const stem = group().trim();
        if (!/^[A-Za-z]$/.test(stem) && !GREEK[stem]) throw new NoRead();
        return ` ${stem}${TEX_ACCENTS[name]} `;
      }
      if (name === "operatorname" || name === "mathrm" || name === "text" || name === "mathit") {
        const text = word();
        if (text === "d" || text === "e") return text;
        if (!UPRIGHT.has(text) && !APPLIES.has(text) && !FUNCS[text]) throw new NoRead();
        return ` ${text}`;
      }
      if (name === "begin") {
        const kind = word();
        if (!["pmatrix", "bmatrix", "matrix"].includes(kind)) throw new NoRead();
        const rows: string[][] = [[]];
        for (;;) {
          rows[rows.length - 1].push(seq((rest) => rest.startsWith("&") || rest.startsWith("\\\\") || rest.startsWith("\\end")));
          if (peek() === "&") at += 1;
          else if (src.startsWith("\\\\", at)) {
            at += 2;
            rows.push([]);
          } else if (src.startsWith("\\end", at)) {
            at += 4;
            word();
            break;
          } else throw new NoRead();
        }
        const [open, close] = kind === "pmatrix" ? ["(", ")"] : ["[", "]"];
        return `${open}${rows.map((row) => row.join(",")).join(";")}${close}`;
      }
      if (TEX_OPS[name] !== undefined) {
        if (name === "differentialD") while (peek() === " ") at += 1;
        return TEX_OPS[name];
      }
      if (GREEK[name]) return ` ${name} `;
      if (FUNCS[name]) return ` ${name} `;
      throw new NoRead();
    }
    at += 1;
    if (c === "\\") {
      const next = peek();
      at += 1;
      if (next === "," || next === ";" || next === "!" || next === ":" || next === " ") return " ";
      if (next === "%") return "%";
      if (next === "{" || next === "}") throw new NoRead();
      if (next === "|") return "|";
      throw new NoRead();
    }
    if (c === "{") {
      at -= 1;
      const body = group();
      return body.trim() === "" ? "" : `(${body})`;
    }
    if (c === "_") {
      const label = /^\{([A-Za-z]{3,})\}/.exec(src.slice(at));
      if (label && !GREEK[label[1]]) {
        at += label[0].length;
        return `_(${label[1]})`;
      }
    }
    if (c === "^" || c === "_") {
      const body = group().trim();
      const bare = /^(?:\d+|[A-Za-z])$/.test(body) && !/^[\w.({\\]/.test(src.slice(at));
      return bare ? `${c}${body}` : `${c}(${body})`;
    }
    if (c === "}" || c === "&" || c === "$" || c === "#" || c === "~") throw new NoRead();
    if (/[A-Za-z]/.test(c)) {
      const run = /^[A-Za-z]*/.exec(src.slice(at))![0];
      at += run.length;
      const all = c + run;
      const after = /^\d/.test(src.slice(at)) ? "*" : "";
      return (all.length <= 2 ? all : Array.from(all).join(" ")) + after + (after ? "" : " ").trimEnd();
    }
    return c;
  };
  const seq = (stop: (rest: string) => boolean): string => {
    let out = "";
    while (at < src.length && !stop(src.slice(at))) {
      const piece = one();
      const glue = /[A-Za-z]$/.test(out) && /^[A-Za-z]/.test(piece) ? " " : "";
      out += glue + piece;
    }
    return out;
  };
  try {
    const out = seq(() => false);
    return out.replace(/\s+/g, " ").replace(/ (?=[\^_])/g, "").replace(/\bd ([A-Za-z])\b(?![\w(])/g, "d$1").trim();
  } catch (error) {
    if (error instanceof NoRead) return null;
    throw error;
  }
}

export function fieldMaths(latex: string): { tex: string; expr: string | null } {
  const tex = latex
    .replace(/\\placeholder(\[[^\]]*\])?\{[^}]*\}/g, "\\square ")
    .replace(/\\differentialD(?![A-Za-z])/g, "d")
    .replace(/\\exponentialE(?![A-Za-z])/g, "e")
    .replace(/\\imaginaryI(?![A-Za-z])/g, "i")
    .trim();
  const short = fromTex(latex);
  if (short === null) return { tex, expr: null };
  const line = readLine(short);
  return { tex, expr: line.expr };
}

const BUILT_WORDS: Record<string, string> = { sqrt: "√", prod: "∏", int: "∫", inf: "∞", infinity: "∞", oo: "∞" };
const BUILT_OPS: [string, string][] = [["<=", "≤"], [">=", "≥"], ["!=", "≠"], ["+-", "±"], ["->", "→"], ["~~", "≈"]];
const MARK_OF: Record<Accent, string> = { bar: "̄", hat: "̂", tilde: "̃", dot: "̇", vec: "⃗" };
const UP: Record<string, string> = Object.fromEntries(Object.entries(SUPER).map(([raised, flat]) => [flat, raised]));
const DOWN: Record<string, string> = Object.fromEntries(Object.entries(SUBS).map(([lowered, flat]) => [flat, lowered]));

function builtWord(word: string): string | null {
  if (GREEK[word]) return GREEK[word];
  if (BUILT_WORDS[word]) return BUILT_WORDS[word];
  for (const accent of ACCENTS) {
    if (!word.endsWith(accent) || word.length === accent.length) continue;
    const stem = word.slice(0, -accent.length);
    if (stem.length === 1 && !stopped(word)) return `${stem}${MARK_OF[accent]}`;
    if (GREEK[stem]) return `${GREEK[stem]}${MARK_OF[accent]}`;
  }
  return null;
}

function readAsMaths(line: string, from: number, to: number): boolean {
  let at = 0;
  for (const part of readLine(line, true).parts) {
    const length = part.kind === "text" ? part.text.length : part.src.length;
    if (part.kind === "maths" && at <= from && to <= at + length) return true;
    at += length;
  }
  return false;
}

function keptSpan(before: string): boolean {
  const line = before.slice(before.lastIndexOf("\n") + 1).replace(/\\./g, "").replace(/\$\$/g, "$");
  const odd = (mark: string) => (line.split(mark).length - 1) % 2 === 1;
  return odd("$") || odd("`");
}

function buildStep(before: string): string | null {
  if (keptSpan(before) || keptSpan(before.slice(0, -1))) return null;
  for (const [typed, shown] of BUILT_OPS) if (before.endsWith(typed)) return `${before.slice(0, -typed.length)}${shown}`;
  const last = before[before.length - 1];
  if (last === undefined) return null;
  const summed = /(^|\s)sum (\S*)$/.exec(before);
  if (summed && /[\d=_^(]/.test(last) && !/[$`\\]/.test(before)) {
    const at = summed.index + summed[1].length;
    return `${before.slice(0, at)}∑${before.slice(at + 4)}`;
  }
  if (/[A-Za-z]/.test(last)) return null;
  const word = /(^|[^A-Za-z\\$`])([A-Za-z]+)$/.exec(before.slice(0, -1));
  if (word) {
    const shown = builtWord(word[2]);
    const head = before.slice(0, before.length - 1 - word[2].length);
    const line = before.slice(0, -1);
    const start = line.lastIndexOf("\n") + 1;
    const maths = shown !== null && readAsMaths(line.slice(start), head.length - start, line.length - start);
    if (shown && maths && !/[$`\\]/.test(head.slice(start))) return `${head}${shown}${last === " " && /[√∏∫]$/.test(shown) ? "" : last}`;
  }
  if (/[\w(.]/.test(last)) return null;
  const script = /([\^_])(-?\d+|[a-z])$/.exec(before.slice(0, -1));
  if (!script) return null;
  const table = script[1] === "^" ? UP : DOWN;
  if (script[1] === "^" && /^[a-z]$/.test(script[2]) && script[2] !== "n") return null;
  const shown = Array.from(script[2], (c) => table[c]);
  if (shown.some((c) => c === undefined)) return null;
  return `${before.slice(0, before.length - 1 - script[0].length)}${shown.join("")}${last}`;
}

export function buildUp(before: string, typed: string): string | null {
  let text = before.slice(0, before.length - typed.length);
  let changed = false;
  for (const c of typed) {
    text += c;
    const built = buildStep(text);
    if (built !== null) {
      text = built;
      changed = true;
    }
  }
  return changed ? text : null;
}

export type MathsWord = { tex: string; type: string };

export type MathsFound = { tex: string; type: string | null; put: string; tight: boolean };

type FindRow = { tex: string; type?: string; put: string; names: string; tight?: boolean };

const FIND: FindRow[] = [
  { tex: "\\bar{x}", type: "xbar", put: "xbar ", names: "bar mean average sample overline" },
  { tex: "\\hat{p}", type: "phat", put: "phat ", names: "hat estimate estimator proportion" },
  { tex: "\\sqrt{n}", type: "sqrt n", put: "sqrt ", names: "square root radical" },
  { tex: "\\frac{a}{b}", type: "a/b", put: "/", names: "fraction over divide divided ratio", tight: true },
  { tex: "x^{2}", type: "x^2", put: "^", names: "power squared exponent superscript raised", tight: true },
  { tex: "x_{1}", type: "x1", put: "_", names: "subscript index below", tight: true },
  { tex: "\\sum_{i=1}^{n}", type: "sum i=1 to n", put: "sum i=1 to n ", names: "sum summation total add capital sigma" },
  { tex: "\\int_{0}^{1}", type: "int 0 to 1", put: "int 0 to 1 ", names: "integral area antiderivative" },
  { tex: "\\infty", type: "inf", put: "inf ", names: "infinity infinite" },
  { tex: "\\le", type: "<=", put: "<= ", names: "less than or equal at most" },
  { tex: "\\ge", type: ">=", put: ">= ", names: "greater than or equal at least" },
  { tex: "\\ne", type: "!=", put: "!= ", names: "not equal unequal different" },
  { tex: "\\approx", type: "~~", put: "~~ ", names: "approximately about roughly almost equal" },
  { tex: "\\pm", type: "+-", put: "+- ", names: "plus or minus" },
  { tex: "\\to", type: "->", put: "-> ", names: "arrow to tends approaches goes" },
  { tex: "\\sim", type: "~", put: "~ ", names: "distributed as similar tilde follows" },
  { tex: "\\binom{n}{k}", type: "n choose k", put: " choose ", names: "choose combinations binomial coefficient" },
  { tex: "\\prod_{i=1}^{n}", type: "prod i=1 to n", put: "prod i=1 to n ", names: "product multiply capital pi" },
  { tex: "\\lim_{x \\to 0}", type: "lim x->0", put: "lim x->0 ", names: "limit approaches" },
  { tex: "|x|", type: "|x|", put: "|", names: "absolute value modulus magnitude bars", tight: true },
  { tex: "\\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}", type: "[1,2;3,4]", put: "[1,2;3,4]", names: "matrix array", tight: true },
  { tex: "\\tilde{x}", type: "xtilde", put: "xtilde ", names: "tilde median" },
  { tex: "\\dot{x}", type: "xdot", put: "xdot ", names: "dot time derivative" },
  { tex: "\\vec{x}", type: "xvec", put: "xvec ", names: "vector arrow" },
  { tex: "\\chi^{2}", type: "chi^2", put: "chi^2 ", names: "chi squared square chisq chi2 chisquare" },
];

const SIGNS: FindRow[] = [
  { tex: "\\times", put: "×", names: "times multiply cross product", tight: true },
  { tex: "\\cdot", put: "·", names: "dot product multiply centre", tight: true },
  { tex: "\\div", put: "÷", names: "divide division", tight: true },
  { tex: "\\in", put: "∈", names: "in element of belongs member", tight: true },
  { tex: "\\notin", put: "∉", names: "not in not element", tight: true },
  { tex: "\\cup", put: "∪", names: "union or", tight: true },
  { tex: "\\cap", put: "∩", names: "intersection and both", tight: true },
  { tex: "\\subset", put: "⊂", names: "subset contained", tight: true },
  { tex: "\\varnothing", put: "∅", names: "empty set nothing null emptyset", tight: true },
  { tex: "\\partial", put: "∂", names: "partial derivative", tight: true },
  { tex: "\\nabla", put: "∇", names: "nabla gradient del", tight: true },
  { tex: "{}^{\\circ}", put: "°", names: "degree degrees deg angle", tight: true },
  { tex: "\\Rightarrow", put: "⇒", names: "implies so then", tight: true },
  { tex: "\\Leftrightarrow", put: "⇔", names: "if and only if equivalent iff", tight: true },
  { tex: "\\forall", put: "∀", names: "for all every", tight: true },
  { tex: "\\exists", put: "∃", names: "exists there is some", tight: true },
  { tex: "\\propto", put: "∝", names: "proportional to", tight: true },
  { tex: "\\perp", put: "⊥", names: "perpendicular independent orthogonal", tight: true },
  { tex: "\\therefore", put: "∴", names: "therefore hence", tight: true },
  { tex: "\\mathbb{R}", put: "ℝ", names: "real numbers reals", tight: true },
  { tex: "\\mathbb{N}", put: "ℕ", names: "natural numbers naturals counting", tight: true },
  { tex: "\\mathbb{Z}", put: "ℤ", names: "integers whole numbers", tight: true },
  { tex: "\\mathbb{Q}", put: "ℚ", names: "rational numbers rationals", tight: true },
];

const GREEK_USES: Record<string, string> = {
  mu: "mean population", sigma: "standard deviation spread std stddev sd", pi: "circle", alpha: "significance level", beta: "slope coefficient",
  lambda: "rate", theta: "angle parameter", rho: "correlation", chi: "chi squared", epsilon: "error small", delta: "change small", Delta: "change difference",
  Sigma: "covariance", nu: "degrees of freedom", tau: "time", omega: "frequency", phi: "angle", gamma: "gamma",
};

const FIND_ALL: FindRow[] = [
  ...FIND,
  ...Object.keys(GREEK).map((name) => ({
    tex: `\\${name}`,
    type: name,
    put: `${name} `,
    names: `${name} greek ${/^[A-Z]/.test(name) ? "capital upper" : ""} ${GREEK_USES[name] ?? ""}`,
  })),
  ...SIGNS,
];

const FIRST_SHOWN = ["xbar", "mu", "sigma", "sqrt n", "a/b", "x^2", "x1", "sum i=1 to n", "<="];

export function findSymbols(query: string, taskTex: string[] = [], most = 8): MathsFound[] {
  const found: MathsFound[] = [];
  const add = (row: FindRow) => {
    if (found.length < most && !found.some((each) => each.put === row.put)) found.push({ tex: row.tex, type: row.type ?? null, put: row.put, tight: row.tight === true });
  };
  const asked = query.trim().toLowerCase().split(/[\s-]+/).filter((each) => each !== "");
  if (asked.length === 0) {
    for (const word of wordsFor(taskTex)) add(FIND_ALL.find((row) => row.type === word.type) ?? { tex: word.tex, type: word.type, put: `${word.type} `, names: "" });
    for (const type of FIRST_SHOWN) add(FIND_ALL.find((row) => row.type === type)!);
    return found;
  }
  const said = (row: FindRow) => `${row.names} ${row.type ?? ""}`.toLowerCase().split(/\s+/).filter((each) => each !== "");
  const joined = query.trim().replace(/[\s-]+/g, "");
  const exact = (row: FindRow) => [asked.join(" "), joined.toLowerCase()].includes((row.type ?? "").toLowerCase()) || row.put.trim() === query.trim();
  const marked = new RegExp(`^(.+?)(${ACCENTS.join("|")})$`).exec(joined);
  if (marked && !stopped(joined) && (/^[A-Za-z]$/.test(marked[1]) || GREEK[marked[1]])) {
    const stem = GREEK[marked[1]] ? `\\${marked[1]}` : marked[1];
    add({ tex: `\\${marked[2]}{${stem}}`, type: joined, put: `${joined} `, names: "" });
  }
  for (const row of FIND_ALL) if (exact(row)) add(row);
  for (const row of FIND_ALL) if (asked.every((each) => said(row).includes(each))) add(row);
  for (const row of FIND_ALL) if (asked.every((each) => said(row).some((word) => word.startsWith(each)))) add(row);
  return found;
}

export function symbolRows(): MathsFound[] {
  return FIND_ALL.map((row) => ({ tex: row.tex, type: row.type ?? null, put: row.put, tight: row.tight === true }));
}

export function putFor(type: string): { put: string; tight: boolean } {
  const row = FIND_ALL.find((each) => each.type === type);
  return row ? { put: row.put, tight: row.tight === true } : { put: `${type} `, tight: false };
}

export function lineFromTex(latex: string): string {
  const kept = `$${fieldMaths(latex).tex}$`;
  const short = fromTex(latex);
  if (short === null || short.trim() === "") return kept;
  const read = readLine(short, true);
  if (read.expr === null && !(read.any && read.parts.every((part) => part.kind === "maths" || part.text.trim() === ""))) return kept;
  const tidy = short.replace(/([(/^_]) /g, "$1").replace(/ \)/g, ")");
  return enclosed(tidy) ? tidy.slice(1, -1) : tidy;
}

export function fieldFromLine(src: string): { before: string; tex: string } | null {
  const end = src.trimEnd().length;
  if (end === 0 || src.includes("\n")) return null;
  let at = 0;
  for (const part of readLine(src, true).parts) {
    const length = part.kind === "text" ? part.text.length : part.src.length;
    if (part.kind === "maths" && at + length >= end) return { before: src.slice(0, at), tex: part.tex.replace(/\\square/g, "\\placeholder{}") };
    at += length;
  }
  return null;
}

export function typeOnto(before: string, word: string): string {
  let line = before;
  for (const c of word) {
    line += c;
    line = buildUp(line, c) ?? line;
  }
  return line;
}

export function wordsFor(taskTex: string[], field = false): MathsWord[] {
  const found: MathsWord[] = [];
  const add = (tex: string, type: string) => {
    if (found.length < 6 && !found.some((each) => each.type === type)) found.push({ tex, type });
  };
  const all = plainSubs(taskTex.join(" "));
  for (const hit of all.matchAll(/\\(bar|overline|hat|widehat|tilde|widetilde|dot|vec)\s*\{?\s*(\\[A-Za-z]+|[A-Za-z])\s*\}?/g)) {
    const accent = TEX_ACCENTS[hit[1]];
    const stem = hit[2].replace("\\", "");
    if (stem.length === 1 || GREEK[stem]) add(`\\${accent}{${hit[2]}}`, `${stem}${accent}`);
  }
  for (const hit of all.matchAll(/\\([A-Za-z]+)/g)) {
    const name = hit[1] === "varepsilon" ? "epsilon" : hit[1] === "varphi" ? "phi" : hit[1];
    if (GREEK[name]) add(`\\${name}`, name);
  }
  if (/\\sqrt/.test(all)) add("\\sqrt{n}", "sqrt n");
  if (/\\sum/.test(all)) add("\\sum_{i=1}^{n}", field ? "sum" : "sum i=1 to n");
  if (/\\int/.test(all)) add("\\int_{0}^{1}", field ? "int" : "int 0 to 1");
  if (/\\infty/.test(all)) add("\\infty", "inf");
  if (/\\(le|leq)(?![A-Za-z])/.test(all)) add("\\le", "<=");
  if (/\\(ge|geq)(?![A-Za-z])/.test(all)) add("\\ge", ">=");
  if (/\\(ne|neq)(?![A-Za-z])/.test(all)) add("\\ne", "!=");
  if (/\\approx/.test(all)) add("\\approx", "~~");
  if (/\\pm/.test(all)) add("\\pm", "+-");
  if (/\\(to|rightarrow)(?![A-Za-z])/.test(all)) add("\\to", "->");
  if (/\\sim(?![A-Za-z])/.test(all)) add("\\sim", "~");
  if (/\\prod/.test(all)) add("\\prod_{i=1}^{n}", field ? "prod" : "prod i=1 to n");
  if (/\\lim(?![A-Za-z])/.test(all) && !field) add("\\lim_{x \\to 0}", "lim x->0");
  if (/\\binom/.test(all) && !field) add("\\binom{n}{k}", "n choose k");
  if (/\\begin\{[pb]?matrix\}/.test(all) && !field) add("\\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}", "[1,2;3,4]");
  for (const sub of all.matchAll(/(^|[^\\A-Za-z])([A-Za-z])_(?:\{([A-Za-z0-9]+)\}|([A-Za-z0-9]))/g)) {
    const under = sub[3] ?? sub[4];
    add(`${sub[2]}_{${under.length > 2 ? `\\mathrm{${under}}` : under}}`, `${sub[2]}_${under}`);
  }
  if (/\\frac/.test(all)) add("\\frac{a}{b}", "a/b");
  return found;
}

const FIELD_MARKS = ["bar", "hat", "tilde", "dot", "vec"];

export function fieldShortcuts(given: Record<string, unknown>): Record<string, unknown> {
  const mine = { ...given };
  delete mine.xx;
  for (const letter of "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ") {
    for (const mark of FIELD_MARKS) if (!stopped(`${letter}${mark}`)) mine[`${letter}${mark}`] = `\\${mark}{${letter}}`;
  }
  for (const name of Object.keys(GREEK)) for (const mark of FIELD_MARKS) mine[`${name}${mark}`] = `\\${mark}{\\${name}}`;
  mine.inf = "\\infty";
  return mine;
}
