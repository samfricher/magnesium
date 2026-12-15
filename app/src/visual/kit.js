(() => {
  const root = globalThis;
  const post = typeof root.postMessage === "function" ? root.postMessage.bind(root) : null;
  const listen = typeof root.addEventListener === "function" ? root.addEventListener.bind(root) : null;
  const LANGUAGE = "Object Function Array Number parseFloat parseInt Infinity NaN undefined Boolean String Symbol Date Promise RegExp Error AggregateError EvalError RangeError ReferenceError SyntaxError TypeError URIError SuppressedError globalThis self JSON Math Intl ArrayBuffer Int8Array Uint8Array Uint8ClampedArray Int16Array Uint16Array Int32Array Uint32Array Float16Array Float32Array Float64Array BigInt64Array BigUint64Array DataView Map BigInt Set Iterator WeakMap WeakSet WeakRef Proxy Reflect decodeURI decodeURIComponent encodeURI encodeURIComponent isFinite isNaN structuredClone";
  if (post && typeof root.document === "undefined") {
    const language = new Set(LANGUAGE.split(" "));
    for (let at = root; at && at !== Object.prototype; at = Object.getPrototypeOf(at)) for (const name of Object.getOwnPropertyNames(at)) if (!language.has(name)) delete at[name];
    const silent = () => {};
    root.console = { log: silent, info: silent, warn: silent, error: silent, debug: silent, table: silent, assert: silent };
  }

  const { construct, apply } = Reflect;
  const { parse, stringify } = JSON;
  const { defineProperty, getPrototypeOf } = Object;
  const { isArray, from: listOf } = Array;
  const isView = ArrayBuffer.isView;
  const BYTES_AT_MOST = 2 ** 26;
  const held = (bytes) => {
    if (bytes > BYTES_AT_MOST) throw new RangeError("the picture asked for too much memory at once");
  };
  const put = (on, name, value) => defineProperty(on, name, { value, writable: true, enumerable: false, configurable: true });
  const guarded = (name, sized) => {
    const real = root[name];
    const made = new Proxy(real, { construct: (target, given, as) => construct(target, sized(given), as) });
    put(root, name, made);
    put(real.prototype, "constructor", made);
  };
  const isBuffer = (given) => {
    for (let at = given; at !== null; at = getPrototypeOf(at)) if (at === bufferKind) return true;
    return false;
  };
  const bufferKind = ArrayBuffer.prototype;
  guarded("ArrayBuffer", (given) => {
    const [size, more] = given;
    const bytes = Number(size ?? 0);
    const most = more === undefined || more === null ? undefined : more.maxByteLength;
    held(Math.max(bytes, Number(most ?? 0)));
    return most === undefined ? [bytes] : [bytes, { maxByteLength: Number(most) }];
  });
  for (const name of Object.getOwnPropertyNames(root).filter((each) => /^(?:Big)?(?:Int|Uint|Float)\d+(?:Clamped)?Array$/.test(each))) {
    const each = root[name].BYTES_PER_ELEMENT;
    guarded(name, (given) => {
      const [first] = given;
      if (typeof first !== "object" || first === null) {
        const size = Number(first ?? 0);
        held(size * each);
        return [size];
      }
      if (isBuffer(first)) return given;
      held(Number(first.length) * each);
      const list = isView(first) || isArray(first) ? first : listOf(first);
      held(list.length * each);
      return [list];
    });
  }
  for (const [name, sized] of [
    ["repeat", (text, times) => text.length * Number(times)],
    ["padStart", (_text, long) => Number(long)],
    ["padEnd", (_text, long) => Number(long)],
  ]) {
    const real = String.prototype[name];
    put(String.prototype, name, function (count, ...more) {
      const text = String(this);
      const times = Number(count);
      held(sized(text, times));
      return apply(real, text, [times, ...more]);
    });
  }

  const finite = (value) => typeof value === "number" && Number.isFinite(value);
  const clamp = (value, low, high) => Math.min(high, Math.max(low, value));

  let seed = 1;
  Math.random = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let mixed = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };

  const chance = () => Math.random() + 2 ** -33;

  const LANCZOS = [0.99999999999980993, 676.5203681218851, -1259.1392167224028, 771.32342877765313, -176.61502916214059, 12.507343278686905, -0.13857109526572012, 9.9843695780195716e-6, 1.5056327351493116e-7];
  const lnGamma = (x) => {
    if (x < 0.5) return Math.log(Math.PI / Math.abs(Math.sin(Math.PI * x))) - lnGamma(1 - x);
    const z = x - 1;
    let sum = LANCZOS[0];
    for (let i = 1; i < 9; i++) sum += LANCZOS[i] / (z + i);
    const w = z + 7.5;
    return 0.5 * Math.log(2 * Math.PI) + (z + 0.5) * Math.log(w) - w + Math.log(sum);
  };
  const lowerGamma = (a, x) => {
    if (x <= 0) return 0;
    if (x === Infinity) return 1;
    const front = Math.exp(a * Math.log(x) - x - lnGamma(a));
    if (x < a + 1) {
      let term = 1 / a;
      let sum = term;
      for (let n = 1; n < 1e5; n++) {
        term *= x / (a + n);
        sum += term;
        if (term < sum * 1e-16) break;
      }
      return sum * front;
    }
    let b = x + 1 - a;
    let c = 1e300;
    let d = 1 / b;
    let h = d;
    for (let n = 1; n < 1e5; n++) {
      const an = -n * (n - a);
      b += 2;
      d = an * d + b;
      if (Math.abs(d) < 1e-300) d = 1e-300;
      c = b + an / c;
      if (Math.abs(c) < 1e-300) c = 1e-300;
      d = 1 / d;
      const step = d * c;
      h *= step;
      if (Math.abs(step - 1) < 1e-16) break;
    }
    return 1 - front * h;
  };
  const betaPart = (a, b, x) => {
    let c = 1;
    let d = 1 - ((a + b) * x) / (a + 1);
    if (Math.abs(d) < 1e-300) d = 1e-300;
    d = 1 / d;
    let h = d;
    for (let m = 1; m < 1e5; m++) {
      const even = (m * (b - m) * x) / ((a + 2 * m - 1) * (a + 2 * m));
      d = 1 + even * d;
      if (Math.abs(d) < 1e-300) d = 1e-300;
      c = 1 + even / c;
      if (Math.abs(c) < 1e-300) c = 1e-300;
      d = 1 / d;
      h *= d * c;
      const odd = (-(a + m) * (a + b + m) * x) / ((a + 2 * m) * (a + 2 * m + 1));
      d = 1 + odd * d;
      if (Math.abs(d) < 1e-300) d = 1e-300;
      c = 1 + odd / c;
      if (Math.abs(c) < 1e-300) c = 1e-300;
      d = 1 / d;
      const step = d * c;
      h *= step;
      if (Math.abs(step - 1) < 1e-16) break;
    }
    return h;
  };
  const lowerBeta = (a, b, x) => {
    if (x <= 0) return 0;
    if (x >= 1) return 1;
    const front = Math.exp(lnGamma(a + b) - lnGamma(a) - lnGamma(b) + a * Math.log(x) + b * Math.log1p(-x));
    return x < (a + 1) / (a + b + 2) ? (front * betaPart(a, b, x)) / a : 1 - (front * betaPart(b, a, 1 - x)) / b;
  };

  const solve = (cdf, p, low, high, start) => {
    if (!(p >= 0 && p <= 1)) return NaN;
    if (p === 0) return low;
    if (p === 1) return high;
    let left = finite(low) ? low : start - 1;
    let right = finite(high) ? high : start + 1;
    for (let width = 1; !finite(low) && cdf(left) > p && width < 1e300; width *= 2) left = start - width * 2;
    for (let width = 1; !finite(high) && cdf(right) < p && width < 1e300; width *= 2) right = start + width * 2;
    for (let n = 0; n < 200; n++) {
      const mid = (left + right) / 2;
      if (mid === left || mid === right) break;
      if (cdf(mid) < p) left = mid;
      else right = mid;
    }
    return (left + right) / 2;
  };
  const smooth = (pdf, cdf, low, high, mean, sd) => {
    const made = { pdf, cdf, inv: (p) => solve(cdf, p, low, high, finite(mean) ? mean : 0), mean, sd };
    made.sample = () => made.inv(chance());
    return made;
  };
  const counted = (pmf, below, first, last, mean, sd) => {
    const cdf = (x) => {
      const k = Math.floor(x + 1e-9);
      return Number.isNaN(k) ? NaN : k < first ? 0 : k >= last ? 1 : clamp(below(k), 0, 1);
    };
    const inv = (p) => {
      if (!(p >= 0 && p <= 1)) return NaN;
      if (p === 0) return first;
      if (p === 1) return last;
      const enough = (k) => cdf(k) >= p - 1e-12;
      let low = first - 1;
      let high = Math.min(last, Math.max(first, Math.ceil(mean)));
      for (let width = 1; !enough(high); width *= 2) [low, high] = [high, Math.min(last, high + width)];
      while (high - low > 1) {
        const mid = Math.floor((low + high) / 2);
        if (enough(mid)) high = mid;
        else low = mid;
      }
      return high;
    };
    const whole = (k) => (Number.isInteger(k) && k >= first && k <= last ? pmf(k) : 0);
    return { pmf: whole, pdf: whole, cdf, inv, mean, sd, sample: () => inv(chance()) };
  };
  const lnChoose = (n, k) => lnGamma(n + 1) - lnGamma(k + 1) - lnGamma(n - k + 1);
  const needs = (name, fits, ...given) => {
    if (!given.every(finite) || !fits) throw new Error(`dist.${name} was given ${given.map(String).join(", ")}`);
  };
  const share = (p) => (p > -1e-9 && p < 1 + 1e-9 ? clamp(p, 0, 1) : p);

  const dist = {
    normal: (mean = 0, sd = 1) => {
      needs("normal", sd >= 0, mean, sd);
      const pdf = (x) => Math.exp(-0.5 * ((x - mean) / sd) ** 2) / (sd * Math.sqrt(2 * Math.PI));
      const cdf = (x) => {
        const z = (x - mean) / sd;
        const half = 0.5 * lowerGamma(0.5, (z * z) / 2);
        return z >= 0 ? 0.5 + half : 0.5 - half;
      };
      return smooth(pdf, cdf, -Infinity, Infinity, mean, sd);
    },
    t: (df) => {
      needs("t", df > 0, df);
      const pdf = (x) => Math.exp(lnGamma((df + 1) / 2) - lnGamma(df / 2) - 0.5 * Math.log(df * Math.PI) - ((df + 1) / 2) * Math.log1p((x * x) / df));
      const cdf = (x) => {
        const square = x * x;
        const tail = square > df ? 0.5 * lowerBeta(df / 2, 0.5, df / (df + square)) : 0.5 - 0.5 * lowerBeta(0.5, df / 2, square / (df + square));
        return x >= 0 ? 1 - tail : tail;
      };
      return smooth(pdf, cdf, -Infinity, Infinity, df > 1 ? 0 : NaN, df > 2 ? Math.sqrt(df / (df - 2)) : df > 1 ? Infinity : NaN);
    },
    gamma: (shape, scale = 1) => {
      needs("gamma", shape > 0 && scale > 0, shape, scale);
      const pdf = (x) => (x < 0 || x === Infinity ? 0 : x === 0 ? (shape > 1 ? 0 : shape === 1 ? 1 / scale : Infinity) : Math.exp((shape - 1) * Math.log(x / scale) - x / scale - lnGamma(shape)) / scale);
      return smooth(pdf, (x) => lowerGamma(shape, x / scale), 0, Infinity, shape * scale, Math.sqrt(shape) * scale);
    },
    chi2: (df) => {
      needs("chi2", df > 0, df);
      return dist.gamma(df / 2, 2);
    },
    exponential: (mean = 1) => {
      needs("exponential", mean > 0, mean);
      return smooth((x) => (x < 0 ? 0 : Math.exp(-x / mean) / mean), (x) => (x <= 0 ? 0 : -Math.expm1(-x / mean)), 0, Infinity, mean, mean);
    },
    beta: (a, b) => {
      needs("beta", a > 0 && b > 0, a, b);
      const pdf = (x) => (x < 0 || x > 1 ? 0 : Math.exp(lnGamma(a + b) - lnGamma(a) - lnGamma(b) + (a === 1 ? 0 : (a - 1) * Math.log(x)) + (b === 1 ? 0 : (b - 1) * Math.log1p(-x))));
      return smooth(pdf, (x) => lowerBeta(a, b, x), 0, 1, a / (a + b), Math.sqrt((a * b) / ((a + b) ** 2 * (a + b + 1))));
    },
    F: (d1, d2) => {
      needs("F", d1 > 0 && d2 > 0, d1, d2);
      const pdf = (x) => {
        if (x < 0 || x === Infinity) return 0;
        if (x === 0) return d1 > 2 ? 0 : d1 === 2 ? 1 : Infinity;
        return Math.exp(0.5 * (d1 * Math.log(d1 * x) + d2 * Math.log(d2) - (d1 + d2) * Math.log(d1 * x + d2)) - Math.log(x) - (lnGamma(d1 / 2) + lnGamma(d2 / 2) - lnGamma((d1 + d2) / 2)));
      };
      const cdf = (x) => (x <= 0 ? 0 : x === Infinity ? 1 : lowerBeta(d1 / 2, d2 / 2, (d1 * x) / (d1 * x + d2)));
      const sd = d2 > 4 ? (d2 / (d2 - 2)) * Math.sqrt((2 * (d1 + d2 - 2)) / (d1 * (d2 - 4))) : Infinity;
      return smooth(pdf, cdf, 0, Infinity, d2 > 2 ? d2 / (d2 - 2) : Infinity, sd);
    },
    uniform: (low = 0, high = 1) => {
      needs("uniform", high > low, low, high);
      return smooth((x) => (x < low || x > high ? 0 : 1 / (high - low)), (x) => clamp((x - low) / (high - low), 0, 1), low, high, (low + high) / 2, (high - low) / Math.sqrt(12));
    },
    binomial: (n, given) => {
      const p = share(given);
      needs("binomial", Number.isInteger(n) && n >= 0 && p >= 0 && p <= 1, n, p);
      const pmf = (k) => (p === 0 ? Number(k === 0) : p === 1 ? Number(k === n) : Math.exp(lnChoose(n, k) + k * Math.log(p) + (n - k) * Math.log1p(-p)));
      return counted(pmf, (k) => (p === 0 ? 1 : p === 1 ? 0 : lowerBeta(n - k, k + 1, 1 - p)), 0, n, n * p, Math.sqrt(n * p * (1 - p)));
    },
    poisson: (mean) => {
      needs("poisson", mean >= 0, mean);
      return counted((k) => (mean === 0 ? Number(k === 0) : Math.exp(k * Math.log(mean) - mean - lnGamma(k + 1))), (k) => (mean === 0 ? 1 : 1 - lowerGamma(k + 1, mean)), 0, Infinity, mean, Math.sqrt(mean));
    },
    geometric: (given) => {
      const p = share(given);
      needs("geometric", p > 0 && p <= 1, p);
      return counted((k) => p * (1 - p) ** (k - 1), (k) => (p === 1 ? 1 : -Math.expm1(k * Math.log1p(-p))), 1, Infinity, 1 / p, Math.sqrt(1 - p) / p);
    },
  };

  const fmt = (value, wanted) => {
    const digits = wanted ?? 3;
    if (typeof value !== "number") return String(value);
    if (!Number.isFinite(value)) return Number.isNaN(value) ? "undefined" : value > 0 ? "∞" : "−∞";
    if (value === 0) return "0";
    const size = Math.abs(value);
    if (Number.isInteger(value) && size < 1e7) return String(value).replace("-", "−");
    if (wanted === undefined && size >= 10 && size < 1000) return String(Number(value.toFixed(2))).replace("-", "−");
    const shown = size >= 1e6 || size < 1e-4 ? value.toExponential(digits - 1).replace(/e([+-]?)(\d+)/, (_all, sign, power) => `×10${sign === "-" ? "⁻" : ""}${Array.from(power, (each) => "⁰¹²³⁴⁵⁶⁷⁸⁹"[each]).join("")}`) : size >= 10 ** digits ? value.toFixed(0) : String(Number(value.toPrecision(digits)));
    return shown.replace("-", "−");
  };
  const range = (from, to, step = 1) => {
    if (to === undefined) [from, to] = [0, from - 1];
    const out = [];
    for (let n = 0; n <= 10000 && (step > 0 ? from + n * step <= to + 1e-9 : from + n * step >= to - 1e-9); n++) out.push(from + n * step);
    return out;
  };

  const SAMPLES = 240;
  const call = (f, x) => {
    const y = typeof f === "function" ? f(x) : f;
    return finite(y) ? y : null;
  };
  const sampled = (f, from, to, count = SAMPLES) => Array.from({ length: count + 1 }, (_, n) => from + ((to - from) * n) / count).map((x) => [x, call(f, x)]);
  const look = (given) => (typeof given === "string" ? { label: given } : (given ?? {}));

  const curve = (f, more) => ({ layer: "curve", f, ...look(more) });
  const area = (f, from, to, more) => ({ layer: "area", f, from, to, ...look(more) });
  const bars = (of, more) => ({ layer: "bars", of, ...look(more) });
  const path = (points, more) => ({ layer: "path", points, ...look(more) });
  const point = (x, y, more) => ({ layer: "point", x, y, ...look(more) });
  const vline = (x, more) => ({ layer: "vline", x, ...look(more) });
  const hline = (y, more) => ({ layer: "hline", y, ...look(more) });
  const note = (x, y, text, more) => ({ layer: "note", x, y, label: String(text), ...look(more) });

  let plots = 0;
  const tallest = new Map();

  const plot = (given, ...rest) => {
    const options = given && !Array.isArray(given) && given.layer === undefined ? given : {};
    const layers = (options === given ? rest : [given, ...rest]).flat(Infinity).filter(Boolean);
    const [x0, x1] = Array.isArray(options.x) ? options.x.map(Number) : [0, 1];
    if (!finite(x0) || !finite(x1) || x0 >= x1) throw new Error("plot needs x: [from, to]");
    const drawn = layers.map((each) => {
      const { f, of, from, to, layer, ...more } = each;
      if (layer === "curve") {
        const low = finite(from) ? clamp(from, x0, x1) : x0;
        const high = finite(to) ? clamp(to, x0, x1) : x1;
        return { ...more, layer, points: sampled(f, low, high) };
      }
      if (layer === "area") {
        const low = clamp(finite(from) ? from : x0, x0, x1);
        const high = clamp(finite(to) ? to : x1, x0, x1);
        if (high <= low) return { ...more, layer, points: [] };
        const [under, over] = Array.isArray(f) ? f : [0, f];
        return { ...more, layer, points: sampled(over, low, high, 160).map(([x, y]) => [x, y, call(under, x)]) };
      }
      if (layer === "bars") {
        const pairs = typeof of === "function" ? range(Math.ceil(x0), Math.floor(x1)).map((x) => [x, of(x)]) : of.map((one, at) => (Array.isArray(one) ? one : [at, one]));
        const { tone, ...bare } = more;
        return { ...bare, ...(typeof tone === "function" ? {} : { tone }), layer, points: pairs.map(([x, y]) => [x, finite(y) ? y : 0, ...(typeof tone === "function" ? [tone(x, y)] : [])]) };
      }
      if (layer === "path") return { ...more, layer, points: each.points.map(([x, y]) => [x, finite(y) ? y : null]) };
      return { ...more, layer };
    });
    layers.forEach((each, n) => {
      if (each.layer !== "area" || each.tone || typeof each.f !== "function" || drawn[n].points.length === 0) return;
      const some = [0.2, 0.5, 0.8].map((part) => drawn[n].points[Math.round(part * 160)]);
      const under = layers.filter((other) => other.layer === "curve").findIndex((other) => some.every(([x, y]) => y !== null && Math.abs((call(other.f, x) ?? Infinity) - y) < 1e-9 * Math.max(1, Math.abs(y))));
      if (under >= 0) drawn[n].under = under;
    });
    const at = plots++;
    let y = Array.isArray(options.y) && options.y.every(finite) ? options.y : null;
    if (!y) {
      const all = drawn.flatMap((each) => (each.points ? each.points.flatMap((p) => [p[1], each.layer === "area" ? p[2] : null]) : [each.y])).filter(finite);
      const kinds = drawn.some((each) => each.layer === "bars" || each.layer === "area");
      let low = all.length > 0 ? all.reduce((a, b) => Math.min(a, b)) : 0;
      let high = all.length > 0 ? all.reduce((a, b) => Math.max(a, b)) : 1;
      if (kinds || (low >= 0 && low < (high - low) * 0.5)) low = Math.min(0, low);
      const key = `${at} ${x0} ${x1}`;
      const was = tallest.get(key);
      if (was) [low, high] = [Math.min(low, was[0]), Math.max(high, was[1])];
      tallest.set(key, [low, high]);
      const room = (high - low || 1) * 0.06;
      y = [low < 0 ? low - room : low, high + room];
    }
    const { x: _x, y: _y, ...kept } = options;
    return { kind: "plot", ...kept, x: [x0, x1], y, layers: drawn };
  };

  const numbered = (text) => {
    const found = /^([a-zA-Z])(\d+)$/.exec(String(text));
    return found ? "$" + found[1] + "_{" + found[2] + "}$" : String(text);
  };
  const nodeOf = (given) => {
    if (typeof given !== "object" || given === null) return { id: String(given) };
    return { ...given, id: String(given.id ?? given.label ?? "") };
  };
  const graph = (given = {}) => {
    const named = given.nodes ?? [];
    const nodes = (Array.isArray(named) ? named.map(nodeOf) : Object.entries(named).map(([id, value]) => (Array.isArray(value) ? { id, at: value } : { ...value, id }))).map((each) => ({ ...each, label: numbered(each.label ?? each.id) }));
    const edges = (given.edges ?? []).map((edge) => {
      const read = Array.isArray(edge) ? { from: edge[0], to: edge[1], ...look(edge[2]) } : edge;
      return { ...read, from: String(read.from), to: String(read.to), ...(read.label === undefined ? {} : { label: String(read.label) }) };
    });
    const known = new Set(nodes.map((each) => each.id));
    for (const edge of edges) for (const end of [edge.from, edge.to]) if (!known.has(end)) throw new Error(`the graph has an edge to ${end}, which is not one of its nodes`);
    return { ...given, kind: "graph", nodes, edges };
  };
  const branch = (given) => {
    if (Array.isArray(given)) return { ...branch(given[0]), children: given.slice(1).map(branch) };
    if (typeof given !== "object" || given === null) return { label: String(given ?? ""), children: [] };
    return { ...given, label: String(given.label ?? ""), children: (given.children ?? []).filter((each) => each !== null && each !== undefined).map(branch) };
  };
  const tree = (given, more) => ({ ...look(more), kind: "tree", root: branch(given) });
  const tape = (cells, more) => {
    const { state, ...rest } = look(more);
    return { ...rest, ...(state === undefined ? {} : { state: numbered(state) }), kind: "tape", cells: (Array.isArray(cells) ? cells : Array.from(String(cells))).map((each) => String(each)) };
  };
  const code = (text, more) => ({ ...(typeof more === "number" ? { line: more } : look(more)), kind: "code", text: Array.isArray(text) ? text.join("\n") : String(text) });
  const table = (rows, more) => ({
    ...look(more),
    kind: "table",
    rows: (Array.isArray(rows) ? rows : Object.entries(rows ?? {})).map((each) => (Array.isArray(each) ? each : [each]).map((cell) => (cell === null || cell === undefined ? "" : typeof cell === "number" ? fmt(cell, 4) : typeof cell === "object" ? cell : String(cell)))),
  });
  const stack = (items, more) => ({ ...look(more), kind: "stack", items: (items ?? []).map(String) });
  const box = (title, ...pieces) => ({ kind: "box", title: String(title ?? ""), pieces: piecesOf(pieces) });
  const row = (...given) => {
    const side = given.length === 1 && Array.isArray(given[0]) ? given[0] : given;
    const pieces = side.map((each) => piecesOf(Array.isArray(each) ? each : [each])).filter((each) => each.length > 0);
    return { kind: "row", pieces: pieces.map((each) => (each.length === 1 ? each[0] : { kind: "column", pieces: each })) };
  };
  const column = (...pieces) => ({ kind: "column", pieces: piecesOf(pieces) });

  const KINDS = new Set(["plot", "graph", "tree", "tape", "code", "table", "stack", "box", "row", "column", "text", "markup"]);
  const piecesOf = (given) => {
    const out = [];
    for (const each of Array.isArray(given) ? given.flat(Infinity) : [given]) {
      if (each === null || each === undefined || each === false || each === "") continue;
      if (typeof each === "object" && KINDS.has(each.kind)) out.push(each);
      else if (typeof each === "object" && each.layer) throw new Error(`${each.layer} belongs inside plot({ x: [from, to] }, …)`);
      else if (typeof each === "object") throw new Error("draw gave back an object the window cannot draw");
      else out.push(/^\s*<[a-z]/i.test(String(each)) ? { kind: "markup", text: String(each) } : { kind: "text", text: String(each) });
    }
    return out;
  };

  const controlOf = (key, given) => {
    if (typeof given === "boolean") return { key, kind: "switch", value: given };
    if (typeof given === "string") return { key, kind: "button", label: given, value: 0 };
    if (!Array.isArray(given) && given && typeof given === "object") {
      if (Array.isArray(given.options)) return { key, kind: "choice", label: given.label, options: given.options.map(String), value: String(given.value ?? given.options[0]) };
      if (finite(given.min) && finite(given.max)) return controlOf(key, [given.label ?? key, given.min, given.max, given.value ?? given.start ?? given.min, given.step]);
      throw new Error(`the control ${key} is neither a slider, a choice nor a switch`);
    }
    if (!Array.isArray(given)) throw new Error(`the control ${key} is neither a slider, a choice nor a switch`);
    const numbers = given.filter((each) => typeof each === "number");
    const words = given.filter((each) => typeof each === "string");
    if (numbers.length >= 2 && words.length <= 1) {
      const [min, max, start = min, step] = numbers;
      const span = max - min;
      if (!(span > 0)) throw new Error(`the slider ${key} runs from ${min} to ${max}`);
      const whole = [min, max, start].every(Number.isInteger) && span >= 3;
      return { key, kind: "slider", label: words[0], min, max, step: step > 0 ? step : whole ? 1 : Number((span / 100).toPrecision(1)), value: clamp(start, min, max) };
    }
    if (given.length >= 2 && given.every((each) => ["string", "number"].includes(typeof each))) return { key, kind: "choice", options: given.map(String), value: String(given[0]) };
    if (given.length >= 1 && typeof given[0] === "string" && Array.isArray(given[1])) return { key, kind: "choice", label: given[0], options: given[1].map(String), value: String(given[2] ?? given[1][0]) };
    if (given.length === 2 && typeof given[0] === "string" && typeof given[1] === "boolean") return { key, kind: "switch", label: given[0], value: given[1] };
    throw new Error(`the control ${key} is neither a slider, a choice nor a switch`);
  };

  const ANSWER_AT_MOST = 2 ** 22;
  let spec = null;
  let controls = [];
  const visual = (given) => {
    if (!given || typeof given.draw !== "function") throw new Error("visual({ … }) needs a draw function");
    spec = given;
    controls = Object.entries(given.controls ?? {}).map(([key, value]) => controlOf(key, value));
  };

  const countOf = (state) => {
    const given = typeof spec.steps === "function" ? spec.steps(state) : spec.steps;
    const count = Array.isArray(given) ? given.length : Number(given ?? 0);
    return finite(count) ? clamp(Math.round(count), 0, 500) : 0;
  };
  const drawAt = (given) => {
    const state = { ...Object.fromEntries(controls.map((each) => [each.key, each.value])), ...(given.values ?? {}) };
    for (const each of controls) if (each.kind === "choice" && Array.isArray(spec.controls[each.key])) {
      const original = spec.controls[each.key].flat().find((option) => String(option) === String(state[each.key]));
      if (original !== undefined) state[each.key] = original;
    }
    seed = controls.filter((each) => each.kind === "button").reduce((sum, each) => sum * 31 + Number(state[each.key] ?? 0), 7);
    plots = 0;
    const steps = countOf(state);
    const step = clamp(Math.round(given.step ?? 0), 0, Math.max(0, steps - 1));
    const pieces = piecesOf(spec.draw(spec.steps === undefined ? { step, steps, ...state } : { ...state, step, steps }));
    return { pieces, steps, step };
  };
  const about = () => ({
    title: String(spec.title ?? ""),
    predict: spec.predict ? String(spec.predict) : "",
    controls,
  });

  Object.assign(root, { visual, dist, fmt, range, plot, curve, area, bars, path, point, vline, hline, note, graph, tree, tape, code, table, stack, box, row, column });

  const answer = (asked) => {
    try {
      if (!spec) throw new Error("the block never called visual({ … })");
      if (asked.about) return { n: asked.n, about: about() };
      return { n: asked.n, ...drawAt(asked) };
    } catch (problem) {
      return { n: asked.n, error: problem instanceof Error ? `${problem.name}: ${problem.message}` : String(problem) };
    }
  };
  listen?.("message", (event) => {
    const said = answer(event.data ?? {});
    try {
      const words = stringify(said);
      if (words.length > ANSWER_AT_MOST) throw new Error("the drawing has too many marks to show");
      post(parse(words));
    } catch (problem) {
      post({ n: event.data?.n, error: String(problem) });
    }
  });
  if (!post) Object.defineProperty(root, "askVisual", { value: answer, configurable: true });
})();
