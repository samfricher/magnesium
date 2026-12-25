(() => {
  const root = globalThis;
  const { postMessage: post, addEventListener: listen } = root;
  const LANGUAGE = "Object Function Array Number parseFloat parseInt Infinity NaN undefined Boolean String Symbol Date Promise RegExp Error AggregateError EvalError RangeError ReferenceError SyntaxError TypeError URIError SuppressedError globalThis self JSON Math Intl ArrayBuffer Int8Array Uint8Array Uint8ClampedArray Int16Array Uint16Array Int32Array Uint32Array Float16Array Float32Array Float64Array BigInt64Array BigUint64Array DataView Map BigInt Set Iterator WeakMap WeakSet WeakRef Proxy Reflect decodeURI decodeURIComponent encodeURI encodeURIComponent isFinite isNaN structuredClone";
  const language = new Set(LANGUAGE.split(" "));
  for (let at = root; at && at !== Object.prototype; at = Object.getPrototypeOf(at)) for (const name of Object.getOwnPropertyNames(at)) if (!language.has(name)) delete at[name];
  root.console = new Proxy({}, { get: () => () => {} });

  const { parse, stringify } = JSON;
  const { isArray } = Array;
  const finite = Number.isFinite;
  const clamp = (value, low, high) => Math.min(high, Math.max(low, value));

  const BYTES_AT_MOST = 2 ** 26;
  const held = (bytes) => {
    if (bytes > BYTES_AT_MOST) throw new RangeError("the picture asked for too much memory at once");
  };
  for (const name of [...language].filter((each) => /Array$|^ArrayBuffer$/.test(each) && each !== "Array" && root[each])) {
    const real = root[name];
    const construct = (target, given, as) => {
      const [first, more] = given;
      const asked = typeof first === "object" ? (first?.length ?? 0) : first;
      held(Math.max(Number(asked ?? 0) * (real.BYTES_PER_ELEMENT ?? 1), Number(more?.maxByteLength ?? 0)));
      return Reflect.construct(target, given, as);
    };
    root[name] = real.prototype.constructor = new Proxy(real, { construct });
  }
  for (const name of ["repeat", "padStart", "padEnd"]) {
    const real = String.prototype[name];
    String.prototype[name] = function (count, ...more) {
      held(Number(count) * (name === "repeat" ? String(this).length : 1));
      return real.call(this, count, ...more);
    };
  }

  let seed = 1;
  Math.random = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let mixed = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };

  const LANCZOS = [0.99999999999980993, 676.5203681218851, -1259.1392167224028, 771.32342877765313, -176.61502916214059, 12.507343278686905, -0.13857109526572012, 9.9843695780195716e-6, 1.5056327351493116e-7];
  const lnGamma = (x) => {
    if (x < 0.5) return Math.log(Math.PI / Math.abs(Math.sin(Math.PI * x))) - lnGamma(1 - x);
    const sum = LANCZOS.reduce((so, each, n) => so + each / (x - 1 + n));
    return 0.5 * Math.log(2 * Math.PI) + (x - 0.5) * Math.log(x + 6.5) - x - 6.5 + Math.log(sum);
  };
  const lnBeta = (a, b) => lnGamma(a) + lnGamma(b) - lnGamma(a + b);
  const times = (count, ln) => (count === 0 ? 0 : count * ln);
  const fraction = (over, under) => {
    const clear = (value) => (Math.abs(value) < 1e-300 ? 1e-300 : value);
    let ahead = Infinity;
    let back = 1 / clear(under(0));
    let whole = back;
    for (let n = 1; n < 1e5; n++) {
      back = 1 / clear(under(n) + over(n) * back);
      ahead = clear(under(n) + over(n) / ahead);
      whole *= ahead * back;
      if (ahead * back === 1) break;
    }
    return whole;
  };
  const lowerGamma = (a, x) => {
    if (x <= 0) return 0;
    if (x === Infinity) return 1;
    const front = Math.exp(a * Math.log(x) - x - lnGamma(a));
    if (x >= a + 1) return 1 - front * fraction((n) => n * (a - n), (n) => x + 1 - a + 2 * n);
    let term = 1 / a;
    let sum = term;
    for (let n = 1; n < 1e5 && term > sum * 1e-16; n++) sum += term *= x / (a + n);
    return sum * front;
  };
  const lowerBeta = (a, b, x) => {
    if (x <= 0) return 0;
    if (x >= 1) return 1;
    const flipped = x > (a + 1) / (a + b + 2);
    if (flipped) [a, b, x] = [b, a, 1 - x];
    const over = (n) => {
      const m = n >> 1;
      return (x * (n % 2 === 0 ? m * (b - m) : -(a + m) * (a + b + m))) / ((a + n - 1) * (a + n));
    };
    const part = (Math.exp(a * Math.log(x) + b * Math.log1p(-x) - lnBeta(a, b)) / a) * fraction(over, () => 1);
    return flipped ? 1 - part : part;
  };

  const inverse = (reached, low, high, start) => {
    let left = start;
    let right = start;
    for (let width = 1; left > low && reached(left); width *= 2) left = Math.max(low, start - width);
    for (let width = 1; right < high && !reached(right); width *= 2) right = Math.min(high, start + width);
    for (let n = 0; n < 200; n++) {
      const mid = (left + right) / 2;
      if (mid === left || mid === right) break;
      if (reached(mid)) right = mid;
      else left = mid;
    }
    return (left + right) / 2;
  };
  const law = ({ density, below, low = -Infinity, high = Infinity, mean, sd, whole = false }) => {
    const pdf = (x) => (x >= low && x <= high && finite(x) && (!whole || Number.isInteger(x)) ? density(x) : 0);
    const cdf = (x) => {
      const at = whole ? Math.floor(x + 1e-9) : x;
      return at < low ? 0 : at >= high ? 1 : clamp(below(at), 0, 1);
    };
    const inv = (p) => {
      if (!(p >= 0 && p <= 1)) return NaN;
      if (p === 0) return low;
      if (p === 1) return high;
      const start = finite(mean) ? mean : 0;
      return whole ? Math.round(inverse((x) => cdf(x) >= p - 1e-12, low, high, Math.max(low, start))) : inverse((x) => cdf(x) >= p, low, high, start);
    };
    return { pdf, cdf, inv, mean, sd, sample: () => inv(Math.random() + 2 ** -33), ...(whole ? { pmf: pdf } : {}) };
  };
  const needs = (name, fits, ...given) => {
    if (!given.every(finite) || !fits) throw new Error(`dist.${name} was given ${given.map(String).join(", ")}`);
  };
  const chance = (p) => (p > -1e-9 && p < 1 + 1e-9 ? clamp(p, 0, 1) : p);

  const gamma = (shape, scale) =>
    law({ low: 0, density: (x) => Math.exp(times(shape - 1, Math.log(x / scale)) - x / scale - lnGamma(shape)) / scale, below: (x) => lowerGamma(shape, x / scale), mean: shape * scale, sd: Math.sqrt(shape) * scale });
  const dist = {
    normal: (mean = 0, sd = 1) => {
      needs("normal", sd >= 0, mean, sd);
      if (sd === 0) return law({ density: (x) => (x === mean ? Infinity : 0), below: (x) => Number(x >= mean), mean, sd });
      const at = (x) => (x - mean) / sd;
      return law({ density: (x) => Math.exp(-0.5 * at(x) ** 2) / (sd * Math.sqrt(2 * Math.PI)), below: (x) => 0.5 + 0.5 * (Math.sign(at(x)) * lowerGamma(0.5, at(x) ** 2 / 2)), mean, sd });
    },
    t: (df) => {
      needs("t", df > 0, df);
      const below = (x) => {
        const square = x * x;
        const tail = square > df ? 0.5 * lowerBeta(df / 2, 0.5, df / (df + square)) : 0.5 - 0.5 * lowerBeta(0.5, df / 2, square / (df + square));
        return x >= 0 ? 1 - tail : tail;
      };
      const density = (x) => Math.exp(-((df + 1) / 2) * Math.log1p((x * x) / df) - lnBeta(df / 2, 0.5)) / Math.sqrt(df);
      return law({ density, below, mean: df > 1 ? 0 : NaN, sd: df > 2 ? Math.sqrt(df / (df - 2)) : df > 1 ? Infinity : NaN });
    },
    gamma: (shape, scale = 1) => {
      needs("gamma", shape > 0 && scale > 0, shape, scale);
      return gamma(shape, scale);
    },
    chi2: (df) => {
      needs("chi2", df > 0, df);
      return gamma(df / 2, 2);
    },
    exponential: (mean = 1) => {
      needs("exponential", mean > 0, mean);
      return gamma(1, mean);
    },
    beta: (a, b) => {
      needs("beta", a > 0 && b > 0, a, b);
      const density = (x) => Math.exp(times(a - 1, Math.log(x)) + times(b - 1, Math.log1p(-x)) - lnBeta(a, b));
      return law({ low: 0, high: 1, density, below: (x) => lowerBeta(a, b, x), mean: a / (a + b), sd: Math.sqrt((a * b) / (a + b + 1)) / (a + b) });
    },
    F: (d1, d2) => {
      needs("F", d1 > 0 && d2 > 0, d1, d2);
      const density = (x) => Math.exp((d1 / 2) * Math.log(d1 / d2) + times(d1 / 2 - 1, Math.log(x)) - ((d1 + d2) / 2) * Math.log1p((d1 * x) / d2) - lnBeta(d1 / 2, d2 / 2));
      const sd = d2 > 4 ? (d2 / (d2 - 2)) * Math.sqrt((2 * (d1 + d2 - 2)) / (d1 * (d2 - 4))) : Infinity;
      return law({ low: 0, density, below: (x) => lowerBeta(d1 / 2, d2 / 2, (d1 * x) / (d1 * x + d2)), mean: d2 > 2 ? d2 / (d2 - 2) : Infinity, sd });
    },
    uniform: (low = 0, high = 1) => {
      needs("uniform", high > low, low, high);
      return law({ low, high, density: () => 1 / (high - low), below: (x) => (x - low) / (high - low), mean: (low + high) / 2, sd: (high - low) / Math.sqrt(12) });
    },
    binomial: (n, given) => {
      const p = chance(given);
      needs("binomial", Number.isInteger(n) && n >= 0 && p >= 0 && p <= 1, n, p);
      const density = (k) => Math.exp(times(k, Math.log(p)) + times(n - k, Math.log1p(-p)) - Math.log(n + 1) - lnBeta(k + 1, n - k + 1));
      return law({ whole: true, low: 0, high: n, density, below: (k) => lowerBeta(n - k, k + 1, 1 - p), mean: n * p, sd: Math.sqrt(n * p * (1 - p)) });
    },
    poisson: (mean) => {
      needs("poisson", mean >= 0, mean);
      return law({ whole: true, low: 0, density: (k) => Math.exp(times(k, Math.log(mean)) - mean - lnGamma(k + 1)), below: (k) => 1 - lowerGamma(k + 1, mean), mean, sd: Math.sqrt(mean) });
    },
    geometric: (given) => {
      const p = chance(given);
      needs("geometric", p > 0 && p <= 1, p);
      return law({ whole: true, low: 1, density: (k) => p * (1 - p) ** (k - 1), below: (k) => -Math.expm1(k * Math.log1p(-p)), mean: 1 / p, sd: Math.sqrt(1 - p) / p });
    },
  };

  const minus = (words) => words.replace("-", "−");
  const raised = (_all, sign, power) => `×10${sign === "-" ? "⁻" : ""}${Array.from(power, (each) => "⁰¹²³⁴⁵⁶⁷⁸⁹"[each]).join("")}`;
  const fmt = (value, digits) => {
    if (typeof value !== "number") return String(value);
    if (Number.isNaN(value)) return "undefined";
    const size = Math.abs(value);
    if (size === Infinity) return value > 0 ? "∞" : "−∞";
    if (size === 0 || (Number.isInteger(value) && size < 1e7)) return minus(String(value));
    if (size >= 1e6 || size < 1e-4) return minus(value.toExponential((digits ?? 3) - 1).replace(/e([+-]?)(\d+)/, raised));
    if (digits === undefined && size >= 10 && size < 1000) return minus(String(Number(value.toFixed(2))));
    return minus(size >= 10 ** (digits ?? 3) ? value.toFixed(0) : String(Number(value.toPrecision(digits ?? 3))));
  };
  const range = (from, to, step = 1) => {
    if (to === undefined) [from, to] = [0, from - 1];
    const count = Math.floor((to - from) / step + 1e-9) + 1;
    return Array.from({ length: clamp(count || 0, 0, 10001) }, (_, n) => from + n * step);
  };

  const look = (given) => (typeof given === "string" ? { label: given } : (given ?? {}));
  const layer = (kind, ...names) => (...given) => ({ layer: kind, ...Object.fromEntries(names.map((name, n) => [name, given[n]])), ...look(given[names.length]) });
  const layers = {
    curve: layer("curve", "f"),
    area: layer("area", "f", "from", "to"),
    bars: layer("bars", "of"),
    path: layer("path", "points"),
    point: layer("point", "x", "y"),
    vline: layer("vline", "x"),
    hline: layer("hline", "y"),
    note: (x, y, text, more) => ({ layer: "note", x, y, label: String(text), ...look(more) }),
  };

  const call = (f, x) => {
    const y = typeof f === "function" ? f(x) : f;
    return finite(y) ? y : null;
  };
  const tallest = new Map();
  let plots = 0;

  const plot = (...given) => {
    const options = given[0] && !isArray(given[0]) && given[0].layer === undefined ? given.shift() : {};
    const shown = given.flat(Infinity).filter(Boolean);
    const [x0, x1] = (options.x ?? [0, 1]).map(Number);
    if (!(finite(x0) && finite(x1) && x0 < x1)) throw new Error("plot needs x: [from, to]");
    const curves = shown.filter((each) => each.layer === "curve");
    const pointsOf = ({ layer: kind, f, of, from, to, tone, points }) => {
      const low = clamp(finite(from) ? from : x0, x0, x1);
      const high = clamp(finite(to) ? to : x1, x0, x1);
      const along = (count) => Array.from({ length: count + 1 }, (_, n) => low + ((high - low) * n) / count);
      if (kind === "curve") return along(240).map((x) => [x, call(f, x)]);
      if (kind === "area") {
        const [under, over] = isArray(f) ? f : [0, f];
        return high > low ? along(160).map((x) => [x, call(over, x), call(under, x)]) : [];
      }
      if (kind === "bars") {
        const pairs = typeof of === "function" ? range(Math.ceil(x0), Math.floor(x1)).map((x) => [x, of(x)]) : of.map((one, at) => (isArray(one) ? one : [at, one]));
        return pairs.map(([x, y]) => [x, finite(y) ? y : 0, ...(typeof tone === "function" ? [tone(x, y)] : [])]);
      }
      return kind === "path" ? points.map(([x, y]) => [x, finite(y) ? y : null]) : undefined;
    };
    const drawn = shown.map((each) => {
      const points = pointsOf(each);
      const under = each.layer === "area" ? curves.findIndex((other) => points.length > 0 && points.every(([x, y]) => call(other.f, x) === y)) : -1;
      return { ...each, f: undefined, of: undefined, points, under };
    });
    const at = `${plots++} ${x0} ${x1}`;
    let { y } = options;
    if (!isArray(y) || !y.every(finite)) {
      const all = drawn.flatMap((each) => (each.points ? each.points.flatMap((p) => (each.layer === "area" ? [p[1], p[2]] : [p[1]])) : [each.y])).filter(finite);
      let low = all.reduce((a, b) => Math.min(a, b), all[0] ?? 0);
      let high = all.reduce((a, b) => Math.max(a, b), all[0] ?? 1);
      if (drawn.some((each) => ["bars", "area"].includes(each.layer)) || (low >= 0 && low < (high - low) * 0.5)) low = Math.min(0, low);
      const was = tallest.get(at) ?? [low, high];
      [low, high] = [Math.min(low, was[0]), Math.max(high, was[1])];
      tallest.set(at, [low, high]);
      const room = (high - low || 1) * 0.06;
      y = [low < 0 ? low - room : low, high + room];
    }
    return { kind: "plot", ...options, x: [x0, x1], y, layers: drawn };
  };

  const numbered = (text) => String(text).replace(/^([a-zA-Z])(\d+)$/, "$$$1_{$2}$$");
  const graph = (given = {}) => {
    const named = given.nodes ?? [];
    const list = isArray(named) ? named : Object.entries(named).map(([id, value]) => ({ ...(isArray(value) ? { at: value } : value), id }));
    const nodes = list.map((each) => {
      const node = typeof each === "object" && each !== null ? each : { id: each };
      const id = String(node.id ?? node.label ?? "");
      return { ...node, id, label: numbered(node.label ?? id) };
    });
    const edges = (given.edges ?? []).map((edge) => {
      const { from, to, label, ...more } = isArray(edge) ? { ...look(edge[2]), from: edge[0], to: edge[1] } : edge;
      return { ...more, from: String(from), to: String(to), label: label === undefined ? undefined : String(label) };
    });
    for (const end of edges.flatMap(({ from, to }) => [from, to])) if (!nodes.some(({ id }) => id === end)) throw new Error(`the graph has an edge to ${end}, which is not one of its nodes`);
    return { ...given, kind: "graph", nodes, edges };
  };
  const branch = (given) => {
    if (isArray(given)) return { ...branch(given[0]), children: given.slice(1).map(branch) };
    if (typeof given !== "object" || given === null) return { label: String(given ?? ""), children: [] };
    return { ...given, label: String(given.label ?? ""), children: (given.children ?? []).filter((each) => each !== null && each !== undefined).map(branch) };
  };
  const cellOf = (cell) => (typeof cell === "number" ? fmt(cell, 4) : typeof cell === "object" && cell !== null ? cell : String(cell ?? ""));
  const pieces = {
    plot,
    graph,
    tree: (given, more) => ({ ...look(more), kind: "tree", root: branch(given) }),
    tape: (cells, more) => {
      const { state, ...rest } = look(more);
      return { ...rest, state: state === undefined ? undefined : numbered(state), kind: "tape", cells: (isArray(cells) ? cells : Array.from(String(cells))).map(String) };
    },
    code: (text, more) => ({ ...(typeof more === "number" ? { line: more } : look(more)), kind: "code", text: isArray(text) ? text.join("\n") : String(text) }),
    table: (rows, more) => ({ ...look(more), kind: "table", rows: (isArray(rows) ? rows : Object.entries(rows ?? {})).map((each) => (isArray(each) ? each : [each]).map(cellOf)) }),
    stack: (items, more) => ({ ...look(more), kind: "stack", items: (items ?? []).map(String) }),
    box: (title, ...given) => ({ kind: "box", title: String(title ?? ""), pieces: piecesOf(given) }),
    row: (...given) => {
      const sides = (given.length === 1 && isArray(given[0]) ? given[0] : given).map(piecesOf).filter((each) => each.length > 0);
      return { kind: "row", pieces: sides.map((each) => (each.length === 1 ? each[0] : { kind: "column", pieces: each })) };
    },
    column: (...given) => ({ kind: "column", pieces: piecesOf(given) }),
  };
  const piecesOf = (given) =>
    [given]
      .flat(Infinity)
      .filter((each) => each !== null && each !== undefined && each !== false && each !== "")
      .map((each) => {
        if (typeof each !== "object") return { kind: /^\s*<[a-z]/i.test(String(each)) ? "markup" : "text", text: String(each) };
        if (each.layer) throw new Error(`${each.layer} belongs inside plot({ x: [from, to] }, …)`);
        if (each.kind in pieces || each.kind === "text" || each.kind === "markup") return each;
        throw new Error("draw gave back an object the window cannot draw");
      });

  const controlOf = (key, given) => {
    if (typeof given === "boolean") return { key, kind: "switch", value: given };
    if (typeof given === "string") return { key, kind: "button", label: given, value: 0 };
    if (given && !isArray(given)) given = given.options ? [given.label, given.options, given.value] : [given.label, given.min, given.max, given.value, given.step];
    const said = given ?? [];
    const words = said.filter((each) => typeof each === "string");
    const [min, max, start = min, step] = said.filter((each) => typeof each === "number");
    if (max !== undefined && words.length < 2) {
      if (!(max > min)) throw new Error(`the slider ${key} runs from ${min} to ${max}`);
      const whole = [min, max, start].every(Number.isInteger) && max - min >= 3;
      return { key, kind: "slider", label: words[0], min, max, step: step > 0 ? step : whole ? 1 : Number(((max - min) / 100).toPrecision(1)), value: clamp(start, min, max) };
    }
    if (typeof said[1] === "boolean") return { key, kind: "switch", label: said[0], value: said[1] };
    const [label, options, value] = isArray(said[1]) ? said : [undefined, said];
    if (options.length === 0 || !options.every((each) => ["string", "number"].includes(typeof each))) throw new Error(`the control ${key} is neither a slider, a choice nor a switch`);
    const names = [...new Set(options.map(String))];
    return { key, kind: "choice", label, options: names, value: names.includes(String(value)) ? String(value) : names[0], own: options };
  };

  let spec = null;
  let about = {};
  const visual = (given) => {
    if (typeof given?.draw !== "function") throw new Error("visual({ … }) needs a draw function");
    spec = given;
    about = { title: String(given.title ?? ""), predict: String(given.predict || ""), controls: Object.entries(given.controls ?? {}).map(([key, value]) => controlOf(key, value)) };
  };

  Object.assign(root, layers, pieces, { visual, dist, fmt, range });

  const drawAt = (asked) => {
    const { controls } = about;
    const values = Object.fromEntries(controls.map(({ key, value }) => [key, typeof asked.values?.[key] === typeof value ? asked.values[key] : value]));
    const state = { ...values };
    for (const { key, own } of controls) if (own) state[key] = own.find((each) => String(each) === values[key]) ?? values[key];
    seed = controls.filter((each) => each.kind === "button").reduce((sum, { key }) => sum * 31 + values[key], 7);
    plots = 0;
    const given = typeof spec.steps === "function" ? spec.steps(state) : spec.steps;
    const steps = clamp(Math.round(Number(isArray(given) ? given.length : (given ?? 0))) || 0, 0, 500);
    const step = clamp(Math.round(asked.step ?? 0), 0, Math.max(0, steps - 1));
    const drawn = piecesOf(spec.draw(spec.steps === undefined ? { step, steps, ...state } : { ...state, step, steps }));
    if (drawn.every(isBlank)) throw "it drew nothing";
    return { values, steps, step, pieces: drawn };
  };
  const isBlank = ({ text, layers, nodes, pieces: inside }) => (inside ? inside.every(isBlank) : (layers ?? nodes ?? text?.trim())?.length === 0);
  const WORDS_AT_MOST = 2 ** 22;
  listen("message", ({ data }) => {
    let said;
    try {
      if (!spec) throw new Error("the block never called visual({ … })");
      const words = stringify(drawAt(data));
      if (words.length > WORDS_AT_MOST) throw new Error("the drawing has too many marks to show");
      said = parse(words);
    } catch (problem) {
      said = { error: String(problem).slice(0, 300) };
    }
    post({ ...parse(stringify(about)), ...said, n: data.n });
  });
})();
