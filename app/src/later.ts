import { lazy } from "react";

const session = () => import("./surface/Session");
const settings = () => import("./pages/Settings");

export const Session = lazy(async () => ({ default: (await session()).Session }));
export const SettingsPage = lazy(async () => ({ default: (await settings()).SettingsPage }));
export const SidePanel = lazy(async () => ({ default: (await import("./surface/SidePanel")).SidePanel }));

export const loadTheRest = () => void session().then(settings);
