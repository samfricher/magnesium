export type SessionKit = typeof import("./surface/Session");
export type SettingsKit = typeof import("./pages/Settings");
export type SideKit = typeof import("./surface/SidePanel");

let session: Promise<SessionKit> | null = null;
let settings: Promise<SettingsKit> | null = null;
let side: Promise<SideKit> | null = null;

export const loadSession = () => (session ??= import("./surface/Session"));
export const loadSettings = () => (settings ??= import("./pages/Settings"));
export const loadSide = () => (side ??= import("./surface/SidePanel"));
