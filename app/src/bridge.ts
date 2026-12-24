import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import * as dialog from "@tauri-apps/plugin-dialog";

import type * as T from "./types";

const heard =
  <Said>(event: string) =>
  (handler: (said: Said) => void) =>
    listen<Said>(event, (each) => handler(each.payload));

export const isDemo = !("__TAURI_INTERNALS__" in window);
const WORK = [{ name: "Photos and PDFs", extensions: ["jpg", "jpeg", "png", "heic", "heif", "tif", "tiff", "webp", "bmp", "pdf"] }];

const windowCore = {
  initialFolder: () => invoke<string | null>("initial_folder"),
  workspaces: () => invoke<T.Workspace[]>("workspaces"),
  forgetFolder: (path: string) => invoke<void>("forget_folder", { path }),
  findFolders: () => invoke<number>("find_folders"),
  pickFolder: () => dialog.open({ directory: true, title: "Open a folder" }),
  pickFiles: async () => (await dialog.open({ multiple: true, title: "Photos or a PDF of your work", filters: WORK })) ?? [],
  pickMaterial: async () => (await dialog.open({ multiple: true, title: "Add material" })) ?? [],
  pickNewFolder: () => dialog.save({ title: "Make a new folder", defaultPath: "My space" }),
  visitFolder: (path: string) => invoke<T.Home>("visit_folder", { path }),
  newFolder: (path: string) => invoke<T.Home>("new_folder", { path }),
  home: (folder: string) => invoke<T.Home>("home", { folder }),
  setUp: (folder: string) => invoke<T.Home>("set_up", { folder }),
  setup: () => invoke<T.Setup>("setup"),
  account: () => invoke<T.Account>("account"),
  setPayment: (payment: T.Payment) => invoke<T.Account>("set_payment", { payment }),
  setPermissions: (permissions: T.Permissions) => invoke<void>("set_permissions", { permissions }),
  models: () => invoke<T.ModelChoice>("models"),
  askModels: () => invoke<T.ModelChoice>("ask_models"),
  setPick: (model: string, effort: string | null) => invoke<T.ModelChoice>("set_pick", { model, effort }),
  sessionModels: (at: T.ModelAt) => invoke<T.ModelChoice>("session_models", at),
  setSessionModel: (at: T.ModelAt, model: string, effort: string | null) => invoke<T.ModelChoice>("set_session_model", { ...at, model, effort }),
  signIn: () => invoke<void>("sign_in"),
  about: () => invoke<T.About>("about"),
  showWindow: () => invoke<void>("show_window"),
  firstFrame: () => invoke<void>("first_frame"),
  closeWindow: () => invoke<void>("close_window"),
  visualMemory: () => invoke<number | null>("visual_memory"),
  lessons: (folder: string) => invoke<T.LessonInfo[]>("lessons", { folder }),
  lessonPage: (folder: string, session: string, before: number | null, limit: number) =>
    invoke<T.LessonPage>("lesson_page", { folder, session, before, limit }),
  touchSession: (folder: string, session: string) => invoke<void>("touch_session", { folder, session }),
  renameSession: (folder: string, session: string, title: string) => invoke<void>("rename_session", { folder, session, title }),
  shareFile: (path: string, folder: string, at: { x: number; y: number; width: number; height: number }) =>
    invoke<void>("share_file", { folder, path, ...at }),
  openSession: (resume: boolean, where: { folder: string; session: string | null; title?: string }) =>
    invoke<T.Opened>("open_session", { resume, ...where }),
  send: (text: string, signals?: T.Signals) => invoke<void>("send", { text, signals }),
  sendNewLesson: (goal: string) => invoke<void>("send_new_lesson", { goal }),
  sendShown: (shown: string, sent: string) => invoke<void>("send_shown", { shown, sent }),
  interrupt: () => invoke<void>("interrupt"),
  decide: (id: string, decision: T.Decision) => invoke<void>("decide", { id, decision }),
  answer: (id: string, answers: T.Answer[]) => invoke<void>("answer", { id, answers }),
  stop: (stoppedAt: string | null) => invoke<void>("stop", { stoppedAt }),
  plan: (folder: string) => invoke<T.Plan>("plan", { folder }),
  setBlockMinutes: (minutes: number) => invoke<void>("set_block_minutes", { minutes }),
  attach: (path: string, group: string, folder: string) => invoke<string>("attach", { path, group, folder }),
  attachBytes: (name: string, bytes: Uint8Array, group: string, folder: string) =>
    invoke<string>("attach_bytes", { name, bytes: Array.from(bytes), group, folder }),
  cameraDevices: () => invoke<T.CameraDevice[]>("camera_devices"),
  takePhoto: (at: { x: number; y: number }, group: "working" | "attached", folder: string, pick: T.CameraPick | undefined, tab: string) =>
    invoke<string[]>("take_photo", { ...at, group, folder, pick, tab }),
  onPhotos: heard<T.PhotosArrived>("photos"),
  addMaterial: (paths: string[], folder: string) => invoke<T.Added>("add_material", { paths, folder }),
  addPastedText: (text: string, folder: string) => invoke<T.Added>("add_pasted_text", { text, folder }),
  materialList: (folder: string) => invoke<T.Materials>("material_list", { folder }),
  marks: (folder: string) => invoke<T.Mark[] | null>("marks", { folder }),
  strike: (folder: string, session: string | null, answer: string, struck: boolean) => invoke<T.Struck>("strike", { folder, session, answer, struck }),
  courseMap: (folder: string, target: string | null = null) => invoke<T.CourseMap | null>("course_map", { folder, target }),
  strikeLine: (folder: string, asked: T.LineStruck) => invoke<void>("strike_line", { folder, asked }),
  standing: (folder: string, change?: T.StandingChange) => invoke<T.StandingWish[]>("standing", { folder, change }),
  loggedMessage: (folder: string, event: string) => invoke<T.LoggedMessage>("logged_message", { folder, event }),
  answersOnly: (folder: string) => invoke<boolean>("answers_only", { folder }),
  onDrop: (handler: (paths: string[]) => void, hover: (over: boolean) => void) =>
    getCurrentWebview().onDragDropEvent(({ payload }) => {
      hover(payload.type === "enter" || payload.type === "over");
      if (payload.type === "drop") handler(payload.paths);
    }),
  source: (path: string, folder: string) => invoke<T.Source>("source", { path, folder }),
  sourcePdf: (path: string, folder: string) => invoke<ArrayBuffer>("source_pdf", { path, folder }),
  openFile: (path: string, folder?: string) => invoke<void>("open_file", { path, folder }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  image: (path: string) => invoke<string>("image", { path }),
  paperStart: (paper: T.Paper, minutes: number, folder: string) => invoke<T.PaperSitting>("paper_start", { paper, minutes, folder }),
  paperEnd: (files: string[], folder: string) => invoke<T.Words | null>("paper_end", { files, folder }),
  windowState: () => invoke<unknown>("window_state"),
  setWindowState: (value: unknown) => invoke<void>("set_window_state", { value }),
  setMenu: (spec: T.MenuSpec) => invoke<void>("set_menu", { spec }),
  onMenu: heard<T.MenuChoice>("menu"),
  onEvent: heard<T.AgentEvent>("agent"),
  glassState: () => invoke<T.GlassState>("glass_state"),
  setGlass: (material: T.GlassMaterial | null, dark: boolean | null) => invoke<void>("set_glass", { material, dark }),
};

export type Core = typeof windowCore;

export let api: Core;

const ready = isDemo ? import("./demo").then((demo) => demo.demoCore()) : Promise.resolve(windowCore);

export async function core(): Promise<Core> {
  api = await ready;
  return api;
}
