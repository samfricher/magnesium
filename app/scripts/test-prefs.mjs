import assert from "node:assert/strict";
import { registerHooks } from "node:module";

registerHooks({
  resolve(name, context, next) {
    try {
      return next(name, context);
    } catch (error) {
      if (name.startsWith(".") && !name.endsWith(".ts")) return next(`${name}.ts`, context);
      throw error;
    }
  },
});
const { cleanPrefs, DEFAULTS } = await import("../src/prefs.ts");

for (const line of ["bare", "ruled", "soft"]) assert.equal(cleanPrefs({ line }).line, line);
assert.equal(cleanPrefs({ line: "dotted" }).line, DEFAULTS.line);
assert.equal(cleanPrefs({}).line, DEFAULTS.line);

console.log("prefs: ok");
