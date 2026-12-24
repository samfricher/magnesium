import type { Setup } from "./types";

export function setupReady(setup: Setup | null): boolean {
  return setup !== null && setup.runtime.state === "ready" && setup.account.installed && setup.account.signed_in;
}
