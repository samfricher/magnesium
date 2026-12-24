import { useEffect, useId, useRef, useState, type ReactNode } from "react";

import { api } from "../bridge";
import { fixedKeys } from "../fixedKeys";
import { DEFAULTS, keyName, KEYS, type Prefs } from "../prefs";
import { checkAgain, choosePayment, choosePermissions, prefer, signIn } from "../shell";
import { useShell } from "../state";
import { Line } from "../surface/Rich";
import type { Payment, Permissions } from "../types";

type Options = Record<string, string>;

const PAPER_MINUTES: Options = { 25: "25", 50: "50", 90: "90" };
function Setting({ name, id, className = "", children }: { name: string; id?: string; className?: string; children: ReactNode }) {
  const made = useId();
  return (
    <div className={`setting${className}`} role="group" aria-labelledby={id ?? made}>
      <p className="setting-name" id={id ?? made}>
        {name}
      </p>
      <div className="setting-control">{children}</div>
    </div>
  );
}

type ChoiceProps = { name: string; options: Options; value: string; onPick: (value: string) => void; children?: ReactNode };

function Choice({ name, options, value, onPick, children }: ChoiceProps) {
  const group = useId();
  return (
    <Setting name={name}>
      <span className="segments" role="radiogroup" aria-label={name}>
        {Object.entries(options).map(([each, label]) => (
          <label key={each} className={`segment${each === value ? " chosen" : ""}`}>
            <input type="radio" className="visually-hidden" name={group} checked={each === value} onChange={() => onPick(each)} />
            <span>{label}</span>
          </label>
        ))}
      </span>
      {children}
    </Setting>
  );
}

type PickedPref = "answer" | "maths" | "scheme";

function PrefChoice({ pref, ...choice }: { pref: PickedPref; name: string; options: Options; children?: ReactNode }) {
  const { prefs } = useShell();
  return <Choice {...choice} value={prefs[pref]} onPick={(value) => prefer({ [pref]: value })} />;
}

function PrefSlider({ pref, least, most, ...named }: { pref: "size" | "measure"; least: number; most: number; "aria-label"?: string; "aria-labelledby"?: string }) {
  const { prefs } = useShell();
  return <input type="range" min={least} max={most} step={1} value={prefs[pref]} {...named} onChange={(event) => prefer({ [pref]: Number(event.target.value) })} />;
}

function FixedKeys({ answer }: { answer: Prefs["answer"] }) {
  return (
    <div className="fixed-keys" data-role="fixed-keys">
      {fixedKeys(answer).map((line, at) => (
        <p key={at}>
          {line.map(([keys, what], n) => (
            <span key={n}>
              {n > 0 && " · "}
              {keys.map((key, k) => (
                <span key={key}>
                  {k > 0 && " to "}
                  <span className="key-cap">{key}</span>
                </span>
              ))}{" "}
              {what}
            </span>
          ))}
        </p>
      ))}
    </div>
  );
}

function PaperTime({ front }: { front: boolean }) {
  const { spaces } = useShell();
  const [minutes, setMinutes] = useState(50);
  const own = minutes in PAPER_MINUTES ? "" : String(minutes);
  const [typed, setTyped] = useState(own);
  useEffect(() => setTyped(own), [minutes]);
  useEffect(() => {
    if (front && spaces[0]) void api.home(spaces[0].folder).then((home) => setMinutes(home.block_minutes), () => {});
  }, [front, spaces]);
  const choose = (value: number) => {
    setMinutes(value);
    void api.setBlockMinutes(value);
  };
  const leave = () => {
    const value = Math.round(Number(typed));
    if (value >= 5 && value <= 240) choose(value);
    else setTyped(own);
  };
  return (
    <Choice name="A paper’s time" options={PAPER_MINUTES} value={String(minutes)} onPick={(value) => choose(Number(value))}>
      <input
        className="text-field number"
        type="number"
        min={5}
        max={240}
        aria-label="A paper’s time in minutes"
        placeholder="other"
        value={typed}
        onChange={(event) => setTyped(event.target.value)}
        onBlur={leave}
      />
      <span className="setting-note">minutes, when a paper names none</span>
    </Choice>
  );
}

function Lessons({ front }: { front: boolean }) {
  const { setup } = useShell();
  return (
    <Section id="lessons" head="Lessons">
      {setup && (
        <Choice
          name="Before the tutor uses a tool"
          options={{ auto: "Claude Code decides", ask: "Ask me" }}
          value={setup.permissions}
          onPick={(permissions) => choosePermissions(permissions as Permissions)}
        >
          <span className="setting-note">
            {setup.permissions === "auto"
              ? "Claude Code’s auto mode allows safe steps and refuses risky ones. You are asked only when it cannot decide."
              : "You are asked before each step that is not already allowed."}
          </span>
        </Choice>
      )}
      {setup ? (
        <Choice name="Paid with" options={{ plan: "Your Claude plan", api_key: "An API key" }} value={setup.payment} onPick={(payment) => void choosePayment(payment as Payment)}>
          <span className="setting-note">
            {setup.account.problem ?? `${setup.account.name} is ${setup.account.signed_in ? "" : "not "}signed in.`}
            {!setup.account.signed_in && (
              <button className="plain" onClick={() => void signIn()}>
                Sign in
              </button>
            )}
            {(!setup.account.signed_in || setup.account.problem) && (
              <button className="plain" onClick={() => void checkAgain()}>
                Check again
              </button>
            )}
          </span>
        </Choice>
      ) : (
        <Setting name="Paid with">{null}</Setting>
      )}
      <PaperTime front={front} />
    </Section>
  );
}

function About() {
  const { about, setup } = useShell();
  const number = (version: string) => version.split("+")[0];
  const built = about && `${number(about.version)}${about.commit ? `, built from ${about.commit.slice(0, 7)}` : ", built from source"}`;
  const program = setup && (setup.runtime.version ? `. Lessons use the magnesium program ${number(setup.runtime.version)}.` : ". The magnesium program is not found.");
  return (
    <Section id="about" head="About">
      <p className="setting-note wide" data-role="version">
        Magnesium {built}
        {program}
      </p>
      <p className="setting-note wide">Your spaces stay on this Mac. The window makes no network request, and lessons use your own Claude Code.</p>
    </Section>
  );
}

function Section({ id, head, children }: { id: string; head: string; children: ReactNode }) {
  return (
    <section id={`settings-${id}`} aria-labelledby={`h-${id}`}>
      <h2 className="section-head" id={`h-${id}`}>
        {head}
      </h2>
      {children}
    </section>
  );
}

export function SettingsPage({ front }: { front: boolean }) {
  const { prefs, section } = useShell();
  const page = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (section.name) page.current?.querySelector(`#settings-${section.name}`)?.scrollIntoView({ block: "start" });
  }, [section]);

  return (
    <div className="page settings-page" data-page="settings" ref={page}>
      <div className="page-column">
        <header className="page-head">
          <h1 className="page-title">Settings</h1>
        </header>
        <Section id="reading" head="Reading">
          <Setting name="Size" id="setting-size">
            <PrefSlider pref="size" least={12} most={28} aria-labelledby="setting-size" />
            <span className="setting-value">{prefs.size}</span>
            {prefs.size !== DEFAULTS.size && (
              <button className="plain" onClick={() => prefer({ size: DEFAULTS.size })}>
                usual size
              </button>
            )}
          </Setting>
          <Choice name="Line width" options={{ 56: "Narrow", 66: "Medium", 78: "Wide" }} value={String(prefs.measure)} onPick={(measure) => prefer({ measure: Number(measure) })}>
            <PrefSlider pref="measure" least={40} most={110} aria-label="Line width in characters" />
            <span className="setting-value">{prefs.measure} characters</span>
          </Choice>
          <p className="sample">
            <Line text={"The line meets the y-axis at $\\frac{1}{V_{max}}$."} />
            <span className="sample-you">
              <Line text={"$V_{max}$ = 4 µM/s"} />
            </span>
          </p>
          <PrefChoice name="Light or dark" pref="scheme" options={{ system: "Like the Mac", light: "Light", dark: "Dark" }} />
          <Choice name="Lines that name keys" options={{ shown: "Shown", hidden: "Hidden" }} value={prefs.hints ? "shown" : "hidden"} onPick={(hints) => prefer({ hints: hints === "shown" })} />
          <PrefChoice name="Where you answer" pref="answer" options={{ card: "On the task", line: "On the one line" }}>
            <span className="setting-note">{prefs.answer === "card" ? "The task holds its own answer. The line below it is for anything else." : "One line for everything. The tutor tells an answer from a question."}</span>
          </PrefChoice>
          <PrefChoice name="Typing maths" pref="maths" options={{ built: "Built in the line", plain: "Symbols row" }} />
        </Section>

        <Section id="keys" head="Keys">
          {KEYS.filter(([, , combo]) => combo !== "none").map(([action, what, combo]) => (
            <Setting key={action} name={what} className=" key-row">
              <span className="key-cap">{keyName(combo)}</span>
            </Setting>
          ))}
          <FixedKeys answer={prefs.answer} />
        </Section>

        <Lessons front={front} />
        <About />
      </div>
    </div>
  );
}
