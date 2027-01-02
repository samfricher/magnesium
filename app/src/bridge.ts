import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import * as dialog from "@tauri-apps/plugin-dialog";

import type { Saved } from "./state";
import type * as T from "./types";

const heard =
  <Said>(event: string) =>
  (handler: (said: Said) => void) =>
    listen<Said>(event, (each) => handler(each.payload));

const WORK = [{ name: "Photos and PDFs", extensions: ["jpg", "jpeg", "png", "heic", "heif", "tif", "tiff", "webp", "bmp", "pdf"] }];

export const api = {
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
  setPayment: (payment: T.Payment) => invoke<T.Account>("set_payment", { payment }),
  setPermissions: (permissions: T.Permissions) => invoke<void>("set_permissions", { permissions }),
  account: (provider: T.Provider) => invoke<T.Account>("account", { provider }),
  cancelSignIn: (provider: T.Provider) => invoke<void>("cancel_sign_in", { provider }),
  connect: (provider: T.Provider) => invoke<T.Account>("connect", { provider }),
  disconnect: (provider: T.Provider) => invoke<boolean>("disconnect", { provider }),
  askModels: (provider: T.Provider) => invoke<void>("ask_models", {provider}),
  sessionModels: (at: T.ModelAt) => invoke<T.ModelChoice>("session_models", at),
  setSessionModel: (at: T.ModelAt, provider: T.Provider, model: string, effort: string | null) => invoke<T.ModelChoice>("set_session_model", { ...at, provider, model, effort }),
  signIn: (provider: T.Provider) => invoke<void>("sign_in", {provider}),
  about: () => invoke<T.About>("about"),
  showWindow: () => invoke<void>("show_window"),
  firstFrame: () => invoke<void>("first_frame"),
  closeWindow: () => invoke<void>("close_window"),
  lessons: (folder: string) => invoke<T.LessonInfo[]>("lessons", { folder }),
  lessonPage: (folder: string, session: string, before: number | null, limit: number) =>
    invoke<T.LessonPage>("lesson_page", { folder, session, before, limit }),
  touchSession: (folder: string, session: string) => invoke<void>("touch_session", { folder, session }),
  shareFile: (path: string, folder: string, at: { x: number; y: number; width: number; height: number }) =>
    invoke<void>("share_file", { folder, path, ...at }),
  openSession: (resume: boolean, where: { folder: string; session: string | null; title?: string }) =>
    invoke<void>("open_session", { resume, ...where }),
  send: (text: string, signals?: T.Signals) => invoke<void>("send", { text, signals }),
  sendNewLesson: (goal: string) => invoke<void>("send_new_lesson", { goal }),
  interrupt: () => invoke<void>("interrupt"),
  decide: (id: string, decision: T.Decision) => invoke<void>("decide", { id, decision }),
  answer: (id: string, answers: T.Answer[]) => invoke<void>("answer", { id, answers }),
  stop: () => invoke<void>("stop"),
  plan: (folder: string) => invoke<T.Plan>("plan", { folder }),
  attach: (path: string, group: string, folder: string) => invoke<string>("attach", { path, group, folder }),
  attachBytes: async (name: string, picture: Blob, group: string, folder: string) =>
    invoke<string>("attach_bytes", await new Blob([JSON.stringify([folder, group, name]), "\n", picture]).arrayBuffer()),
  addMaterial: (paths: string[], folder: string) => invoke<T.Added>("add_material", { paths, folder }),
  addPastedText: (text: string, folder: string) => invoke<T.Added>("add_pasted_text", { text, folder }),
  searchSays: (paths: string[], folder: string) => invoke<T.Added>("search_says", { paths, folder }),
  materialList: (folder: string) => invoke<T.Materials>("material_list", { folder }),
  marks: (folder: string) => invoke<T.Mark[] | null>("marks", { folder }),
  courseMap: (folder: string, target: string | null = null) => invoke<T.CourseMap | T.NoMap>("course_map", { folder, target }),
  standing: (folder: string, change?: T.StandingChange) => invoke<T.StandingWish[]>("standing", { folder, change }),
  loggedMessage: (folder: string, event: string) => invoke<T.LoggedMessage>("logged_message", { folder, event }),
  onDrop: (handler: (paths: string[]) => void, hover: (over: boolean) => void) =>
    getCurrentWebview().onDragDropEvent(({ payload }) => {
      hover(payload.type === "enter" || payload.type === "over");
      if (payload.type === "drop") handler(payload.paths);
    }),
  source: (path: string, folder: string) => invoke<T.Source>("source", { path, folder }),
  sourcePdf: (path: string, folder: string) => invoke<ArrayBuffer>("source_pdf", { path, folder }),
  openFile: (path: string, folder: string) => invoke<void>("open_file", { path, folder }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  image: (path: string, folder: string) => invoke<string>("image", { path, folder }),
  windowState: () => invoke<Saved | null>("window_state"),
  setWindowState: (value: Saved) => invoke<void>("set_window_state", { value }),
  setMenu: (spec: T.MenuSpec) => invoke<void>("set_menu", { spec }),
  onMenu: heard<T.MenuChoice>("menu"),
  onEvent: heard<T.AgentEvent>("agent"),
};

