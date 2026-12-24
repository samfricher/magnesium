import { useEffect, useId, useRef, useState, type ReactNode } from "react";

import { api } from "../bridge";
import { fixedKeys } from "../fixedKeys";
import { useGlassState } from "../glass";
import { colourOf, comboOf, DEFAULTS, faceCss, INKS, keyName, KEYS, type KeyAction, type Prefs } from "../prefs";
import { checkAgain, choosePayment, choosePermissions, prefer, signIn } from "../shell";
import { useShell } from "../state";
import { Line } from "../surface/Rich";
import type { Payment, Permissions } from "../types";

type Options = Record<string, string>;

const FACES: Options = { charter: "Charter", iowan: "Iowan Old Style", newyork: "New York", system: "System", mono: "Mono" };
const VOICES: Options = { system: "System", reading: "Same as reading", mono: "Mono" };
const PAPER_MINUTES: Options = { 25: "25", 50: "50", 90: "90" };
const MAC_FACES = `Athelas, Avenir Next, Baskerville, Big Caslon, Charter, Cochin, Didot, Futura, Georgia, Gill Sans, Helvetica Neue, Hoefler Text,
  Iowan Old Style, Menlo, New York, Optima, Palatino, Seravek, SF Mono, Superclarendon, Times New Roman`.split(/,\s+/);

const PLAIN_TEXT = { spellCheck: false, autoCorrect: "off", autoCapitalize: "none" };
const HEX = /^#[0-9a-f]{6}$/i;

function installed(face: string): boolean {
  const canvas = document.createElement("canvas").getContext("2d")!;
  const width = (font: string) => {
    canvas.font = `40px ${font}`;
    return canvas.measureText("mmmmmmmmmmlliWW@#0Qq").width;
  };
  return ["monospace", "serif", "sans-serif"].some((fallback) => width(`"${face.replace(/["\\;{}]/g, "")}", ${fallback}`) !== width(fallback));
}

function Setting({ name, id, className = "", action, children }: { name: string; id?: string; className?: string; action?: string; children: ReactNode }) {
  const made = useId();
  return (
    <div className={`setting${className}`} role="group" aria-labelledby={id ?? made} data-key-action={action}>
      <p className="setting-name" id={id ?? made}>
        {name}
      </p>
      <div className="setting-control">{children}</div>
    </div>
  );
}

type ChoiceProps = { name: string; options: Options; value: string; onPick: (value: string) => void; face?: (value: string) => string; children?: ReactNode };

function Choice({ name, options, value, onPick, face, children }: ChoiceProps) {
  const group = useId();
  return (
    <Setting name={name}>
      <span className="segments" role="radiogroup" aria-label={name}>
        {Object.entries(options).map(([each, label]) => (
          <label key={each} className={`segment${each === value ? " chosen" : ""}`} style={face && { fontFamily: face(each) }}>
            <input type="radio" className="visually-hidden" name={group} checked={each === value} onChange={() => onPick(each)} />
            <span>{label}</span>
          </label>
        ))}
      </span>
      {children}
    </Setting>
  );
}

type PickedPref = "line" | "answer" | "maths" | "scheme";

function PrefChoice({ pref, ...choice }: { pref: PickedPref; name: string; options: Options; children?: ReactNode }) {
  const { prefs } = useShell();
  return <Choice {...choice} value={prefs[pref]} onPick={(value) => prefer({ [pref]: value })} />;
}

function PrefSlider({ pref, least, most, ...named }: { pref: "size" | "measure"; least: number; most: number; "aria-label"?: string; "aria-labelledby"?: string }) {
  const { prefs } = useShell();
  return <input type="range" min={least} max={most} step={1} value={prefs[pref]} {...named} onChange={(event) => prefer({ [pref]: Number(event.target.value) })} />;
}

function FontField({ name, pref, known, fallback }: { name: string; pref: "face" | "voice"; known: Options; fallback: string }) {
  const { prefs } = useShell();
  const value = prefs[pref].toLowerCase() in known ? prefs[pref].toLowerCase() : "";
  const [typed, setTyped] = useState(value ? "" : prefs[pref]);
  const missing = typed.trim() !== "" && !installed(typed);
  const noted = useId();
  const pickKnown = (face: string) => {
    setTyped("");
    prefer({ [pref]: face });
  };
  return (
    <Choice name={name} options={known} value={value} onPick={pickKnown} face={(face) => faceCss(face, fallback)}>
      <span className="font-other">
        <input
          className="text-field"
          list="mac-faces"
          aria-label={`${name}: another font on this Mac`}
          aria-invalid={missing}
          aria-describedby={missing ? noted : undefined}
          placeholder="Another font on this Mac"
          value={typed}
          {...PLAIN_TEXT}
          style={typed.trim() && !missing ? { fontFamily: faceCss(typed, fallback) } : undefined}
          onChange={({ target }) => {
            setTyped(target.value);
            if (target.value.trim() !== "" && installed(target.value)) prefer({ [pref]: target.value.trim() });
          }}
        />
        {missing && (
          <span className="setting-note" id={noted}>
            not on this Mac
          </span>
        )}
      </span>
    </Choice>
  );
}

const PALETTES = {
  ink: {
    light: "#2f3f86 #2e5b4a #4e3c8c #3b3e44 #1f4e8c #0f6b6b #7a3b2e #8a5a00 #6b2d5c #1e2023",
    dark: "#9aa9ee #86c2a6 #bdaeef #c7cad0 #8fb7f0 #7fd0d0 #e0a090 #e6c070 #e0a0d0 #e3e3df",
  },
  ground: {
    light: "#fafaf8 #ffffff #f6f3ec #f2f2f2 #eef1f4 #f7f1e3 #edf3ee #fdf8f0",
    dark: "#1c1d20 #000000 #15171a #222326 #1b1e24 #201d1a #181c1a #26262a",
  },
  text: {
    light: "#1e2023 #000000 #2b2b2b #3a3530 #1d2733 #2f2a24",
    dark: "#e3e3df #ffffff #d8d8d2 #ece6da #dfe6ee #cfcfcf",
  },
};

function Swatch({ group, name, face, chosen, onPick }: { group: string; name: string; face: string; chosen: boolean; onPick: () => void }) {
  return (
    <label className={chosen ? "swatch chosen" : "swatch"} title={name}>
      <input type="radio" className="visually-hidden" name={group} aria-label={name} checked={chosen} onChange={onPick} />
      <span className="swatch-face" style={{ background: face }} />
    </label>
  );
}

function ColourField({ kind, name, scheme }: { kind: keyof typeof PALETTES; name: string; scheme: "light" | "dark" }) {
  const { prefs } = useShell();
  const pref = scheme === "dark" ? (`${kind}Dark` as const) : kind;
  const value = prefs[pref];
  const onPick = (colour: string) => prefer({ [pref]: colour });
  const palette = PALETTES[kind][scheme].split(" ");
  const hex = colourOf(value, scheme === "dark") || palette[0];
  const label = `in ${scheme}`;
  const [open, setOpen] = useState(false);
  const [typed, setTyped] = useState(hex);
  useEffect(() => setTyped(hex), [hex]);
  const group = useId();
  const well = useRef<HTMLButtonElement>(null);
  const close = () => {
    setOpen(false);
    well.current?.focus();
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    close();
  };
  return (
    <span className="colour-field">
      <button
        type="button"
        ref={well}
        className="colour-well"
        data-drive={`colour-${kind}-${scheme}`}
        aria-expanded={open}
        aria-label={`${name} ${label}: ${hex}`}
        onClick={() => setOpen(!open)}
      >
        <span className="swatch-face" style={{ background: hex }} />
        <span>{label}</span>
      </button>
      {kind !== "ink" && value !== "" && (
        <button type="button" className="plain" onClick={() => onPick("")}>
          the window’s own
        </button>
      )}
      {open && (
        <span className="colour-picker" role="group" aria-label={`${name} ${label}`} onKeyDown={onKeyDown}>
          <span className="swatches" role="radiogroup" aria-label={`${name} ${label}: colours`}>
            {palette.map((colour) => (
              <Swatch key={colour} group={group} name={colour} face={colour} chosen={colour === hex} onPick={() => onPick(colour)} />
            ))}
          </span>
          <input
            className="text-field hex"
            aria-label={`${name} ${label}: any colour, as #rrggbb`}
            aria-invalid={!HEX.test(typed.trim())}
            value={typed}
            {...PLAIN_TEXT}
            maxLength={7}
            onChange={({ target }) => {
              setTyped(target.value);
              if (HEX.test(target.value.trim())) onPick(target.value.trim().toLowerCase());
            }}
          />
          <button type="button" className="plain" onClick={close}>
            Done
          </button>
        </span>
      )}
    </span>
  );
}

function setKey(keys: Prefs["keys"], action: KeyAction, combo: string): KeyAction | undefined {
  const other = combo === "none" ? undefined : KEYS.find(([each]) => each !== action && keys[each] === combo)?.[0];
  prefer({ keys: { ...keys, ...(other && { [other]: "none" }), [action]: combo } });
  return other;
}

function KeyRow({ action, what, keys }: { action: KeyAction; what: string; keys: Prefs["keys"] }) {
  const [listening, setListening] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const combo = keys[action];
  const usual = DEFAULTS.keys[action];
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (!listening || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    event.stopPropagation();
    const none = event.key === "Backspace" || event.key === "Delete";
    const pressed = none ? "none" : comboOf(event);
    if (event.key !== "Escape" && !pressed) {
      if (!["Meta", "Control", "Alt", "Shift"].includes(event.key)) setSaid("Hold ⌘, ⌃ or ⌥ with the key.");
      return;
    }
    setListening(false);
    if (event.key === "Escape") return;
    const other = setKey(keys, action, pressed!);
    if (!none) setSaid(other ? `${keyName(pressed!)} was ${KEYS.find(([each]) => each === other)![1]}; that has no key now.` : null);
  };
  return (
    <Setting name={what} className=" key-row" action={action}>
      <button
        type="button"
        className={`key-cap${listening ? " listening" : combo === "none" ? " unset" : ""}`}
        aria-label={`${what}: ${listening ? "press the new keys" : keyName(combo) || "no key"}. Choose to change it.`}
        onClick={() => {
          setSaid(null);
          setListening(!listening);
        }}
        onBlur={() => setListening(false)}
        onKeyDown={onKeyDown}
      >
        {listening ? "Press the new keys…" : keyName(combo) || "none"}
      </button>
      {combo !== usual && (
        <button className="plain" onClick={() => setKey(keys, action, usual)}>
          back to {keyName(usual)}
        </button>
      )}
      <span className="setting-note" role="status">
        {said ?? (listening && "Delete leaves it with no key; Esc keeps it as it was.")}
      </span>
    </Setting>
  );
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
                  <span className="key-cap static">{key}</span>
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

function GlassSetting({ level }: { level: number }) {
  const glass = useGlassState();
  const liquid = glass?.liquid !== false;
  const words = level === 0 ? "Solid" : level < 0 ? `Frosted glass, ${-level} of 10` : `Liquid Glass, ${level} of 10`;
  return (
    <Setting name="The window" id="setting-glass">
      <span className={`glass-scale${liquid ? "" : " half"}`}>
        <input
          type="range"
          min={-10}
          max={liquid ? 10 : 0}
          step={1}
          value={liquid ? level : Math.min(level, 0)}
          aria-labelledby="setting-glass"
          data-drive="glass"
          aria-valuetext={words}
          disabled={glass !== null && !glass.can}
          onChange={(event) => prefer({ glass: Number(event.target.value) })}
        />
        <span className="glass-ends" aria-hidden="true">
          <span>Frosted</span>
          <span>Solid</span>
          {liquid && <span>Liquid Glass</span>}
        </span>
      </span>
      {glass && !glass.can && <span className="setting-note">This window cannot draw glass here, so it stays solid.</span>}
      {glass?.can && glass.reduce && level !== 0 && <span className="setting-note">Solid while the Mac is set to reduce transparency or increase contrast.</span>}
    </Setting>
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
  const [macFaces] = useState(() => MAC_FACES.filter(installed));
  useEffect(() => {
    if (section.name) page.current?.querySelector(`#settings-${section.name}`)?.scrollIntoView({ block: "start" });
  }, [section]);

  return (
    <div className="page settings-page" data-page="settings" ref={page}>
      <div className="page-column">
        <header className="page-head">
          <h1 className="page-title">Settings</h1>
        </header>
        <datalist id="mac-faces">
          {macFaces.map((face) => (
            <option key={face} value={face} />
          ))}
        </datalist>

        <Section id="reading" head="Reading">
          <FontField name="The tutor’s words" pref="face" known={FACES} fallback="charter" />
          <FontField name="Your own words" pref="voice" known={VOICES} fallback="system" />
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
          <p className="sample" style={{ fontFamily: faceCss(prefs.face) }}>
            <Line text={"The line meets the y-axis at $\\frac{1}{V_{max}}$."} />
            <span className="sample-you" style={{ fontFamily: prefs.voice === "reading" ? faceCss(prefs.face) : faceCss(prefs.voice, "system") }}>
              <Line text={"$V_{max}$ = 4 µM/s"} />
            </span>
          </p>
          <Choice name="Lines that name keys" options={{ shown: "Shown", hidden: "Hidden" }} value={prefs.hints ? "shown" : "hidden"} onPick={(hints) => prefer({ hints: hints === "shown" })} />
          <PrefChoice name="Your line" pref="line" options={{ bare: "Bare line", ruled: "Ruled line", soft: "Soft field" }} />
          <PrefChoice name="Where you answer" pref="answer" options={{ card: "On the task", line: "On the one line" }}>
            <span className="setting-note">{prefs.answer === "card" ? "The task holds its own answer. The line below it is for anything else." : "One line for everything. The tutor tells an answer from a question."}</span>
          </PrefChoice>
          <PrefChoice name="Typing maths" pref="maths" options={{ built: "Built in the line", plain: "Symbols row" }} />
        </Section>

        <Section id="appearance" head="Appearance">
          <PrefChoice name="Light or dark" pref="scheme" options={{ system: "Like the Mac", light: "Light", dark: "Dark" }} />
          <GlassSetting level={prefs.glass} />
          <Setting name="Ink">
            <ColourField kind="ink" name="Ink" scheme="light" />
            <ColourField kind="ink" name="Ink" scheme="dark" />
            <span className="swatches" role="radiogroup" aria-label="Ink">
              {Object.entries(INKS).map(([name, [light, dark]]) => (
                <Swatch
                  key={name}
                  group="settings-ink"
                  name={name}
                  face={`linear-gradient(135deg, ${light} 50%, ${dark} 50%)`}
                  chosen={prefs.ink === name && prefs.inkDark === name}
                  onPick={() => prefer({ ink: name, inkDark: name })}
                />
              ))}
            </span>
          </Setting>
          <Setting name="Ground">
            <ColourField kind="ground" name="Ground" scheme="light" />
            <ColourField kind="ground" name="Ground" scheme="dark" />
          </Setting>
          <Setting name="Text">
            <ColourField kind="text" name="Text" scheme="light" />
            <ColourField kind="text" name="Text" scheme="dark" />
          </Setting>
        </Section>

        <Section id="keys" head="Keys">
          <p className="setting-note wide">Choose a key to change it.</p>
          {KEYS.map(([action, what]) => (
            <KeyRow key={action} action={action} what={what} keys={prefs.keys} />
          ))}
          <FixedKeys answer={prefs.answer} />
        </Section>

        <Lessons front={front} />
        <About />
      </div>
    </div>
  );
}
