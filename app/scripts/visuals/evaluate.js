const trace = [];
const envs = [];
const frames = [];
const show = (v) => (typeof v === "object" ? `⟨λ${v.param}, ρ${"₀₁₂₃₄₅₆₇₈₉"[v.at]}⟩` : String(v));
const extend = (parent, name, value) => {
  envs.push({ parent, name, value });
  return envs.length - 1;
};
const find = (env, name) => (envs[env].name === name ? envs[env].value : find(envs[env].parent, name));
const note = (line, mark, words, env) => trace.push({ line, mark, words, env, frames: [...frames], envs: [...envs] });

const run = (e, env) => {
  if (e.num !== undefined) return e.num;
  if (e.name) {
    const value = find(env, e.name);
    note(e.line, e.name, `Look up \`${e.name}\` starting in $\rho_${env}$: it is \`${show(value)}\`.`, env);
    return value;
  }
  if (e.param) {
    note(e.line, e.src, `A function is a value: its code **and** the environment where it was written, $\rho_${env}$.`, env);
    return { param: e.param, body: e.body, at: env };
  }
  if (e.op) {
    frames.push(`□ + ${e.right.name}`);
    const left = run(e.left, env);
    frames[frames.length - 1] = `${left} + □`;
    const right = run(e.right, env);
    frames.pop();
    note(e.line, e.src, `$${left} + ${right} = ${left + right}$.`, env);
    return left + right;
  }
  if (e.let) {
    frames.push(`let ${e.let} = □`);
    const value = run(e.value, env);
    frames.pop();
    const inner = extend(env, e.let, value);
    note(e.line, `let ${e.let}`, `Bind \`${e.let}\` to \`${show(value)}\` in a new environment, $\rho_${inner}$.`, inner);
    return run(e.body, inner);
  }
  const f = run(e.fn, env);
  const inner = extend(f.at, f.param, run(e.arg, env));
  frames.push(`back to $\rho_${env}$`);
  note(e.line, e.src, `Call it. $\rho_${inner}$ extends $\rho_${f.at}$, where the function was **made**, not $\rho_${env}$, where it is called.`, inner);
  const value = run(f.body, inner);
  frames.pop();
  return value;
};

const program = ["let x = 1 in", "let f = λy. x + y in", "let x = 10 in", "f 5"];
const sum = { op: "+", left: { name: "x", line: 2 }, right: { name: "y", line: 2 }, src: "x + y", line: 2 };
const call = { fn: { name: "f", line: 4 }, arg: { num: 5 }, src: "f 5", line: 4 };
const lambda = { param: "y", body: sum, src: "λy. x + y", line: 2 };
const whole = { let: "x", line: 1, value: { num: 1 }, body: { let: "f", line: 2, value: lambda, body: { let: "x", line: 3, value: { num: 10 }, body: call } } };

const start = extend(null, "", "");
note(1, "", "Nothing is evaluated yet. Two `x`s are about to be bound.", start);
const answer = run(whole, start);
note(4, "f 5", `The result is \`${answer}\`, not \`15\`: \`f\` kept the \`x\` that was in scope where it was written.`, 3);

visual({
  title: "Static scope: which x does f see?",
  predict: "What does this program evaluate to?",
  steps: trace,
  draw({ step }) {
    const now = trace[step];
    return [
      now.words,
      row(
        [code(program, { line: now.line, mark: now.mark, label: "Program" }), stack(now.frames, "Still to do")],
        table(
          now.envs.map((env, n) => [`$\rho_${n}$`, env.name ? `\`${env.name}\` ↦ \`${show(env.value)}\`` : "empty", env.parent === null ? "" : `$\rho_${env.parent}$`]),
          { label: "Environments", head: ["", "binds", "then look in"], on: now.env },
        ),
      ),
    ];
  },
});
