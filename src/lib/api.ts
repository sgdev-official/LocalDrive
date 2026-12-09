import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  BrowseListing,
  OAuthProgress,
  OAuthProvider,
  SearchGroup,
  Status,
  UploadSummary,
} from "./types";

export const api = {
  status: () => invoke<Status>("get_status"),
  addOAuth: (provider: OAuthProvider, label: string) =>
    invoke<Status>("add_oauth", { provider, label }),
  addMega: (user: string, pass: string, twofa: string, label: string) =>
    invoke<Status>("add_mega", { user, pass, twofa, label }),
  addTerabox: (cookie: string, label: string) => invoke<Status>("add_terabox", { cookie, label }),
  addMediafire: (email: string, password: string, label: string) =>
    invoke<Status>("add_mediafire", { email, password, label }),
  addTDrive: (botToken: string, chatId: string, label: string) =>
    invoke<Status>("add_tdrive", { botToken, chatId, label }),
  createFolder: (id: string, path: string) => invoke<void>("create_folder", { id, path }),
  rebuildTDrive: (id: string) => invoke<number>("rebuild_tdrive", { id }),
  deleteTDrive: (id: string, path: string) => invoke<void>("delete_tdrive", { id, path }),
  pruneTDrive: (id: string) =>
    invoke<{ checked: number; removed: number }>("prune_tdrive", { id }),
  addS3: (
    provider: string,
    accessKey: string,
    secretKey: string,
    region: string,
    endpoint: string,
    label: string,
  ) =>
    invoke<Status>("add_s3", {
      provider,
      accessKey,
      secretKey,
      region,
      endpoint,
      label,
    }),
  addB2: (account: string, key: string, label: string) =>
    invoke<Status>("add_b2", { account, key, label }),
  openTeraboxLogin: () => invoke<void>("open_terabox_login"),
  connectTerabox: (label: string) => invoke<Status>("connect_terabox", { label }),
  closeTeraboxLogin: () => invoke<void>("close_terabox_login"),
  clearTeraboxSession: () => invoke<void>("clear_terabox_session"),
  cancelOAuth: () => invoke<void>("cancel_oauth"),
  removeAccount: (id: string) => invoke<Status>("remove_account", { id }),
  mount: (id: string, drive: string) => invoke<Status>("mount_account", { id, drive }),
  unmount: (id: string) => invoke<Status>("unmount", { id }),
  listDir: (id: string, path: string) => invoke<BrowseListing>("list_dir", { id, path }),
  downloadFile: (id: string, path: string) => invoke<string>("download_file", { id, path }),
  uploadFiles: (id: string, path: string, files: string[]) =>
    invoke<UploadSummary>("upload_files", { id, path, files }),
  searchAll: (query: string) => invoke<SearchGroup[]>("search_all", { query }),
  getLogs: (id: string) => invoke<string>("get_logs", { id }),
  openDrive: (drive: string) => invoke<void>("open_drive", { drive }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
};

export const onOAuthProgress = (handler: (progress: OAuthProgress) => void) =>
  listen<OAuthProgress>("oauth-progress", (event) => handler(event.payload));

export function describeError(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return "Something went wrong. Please try again.";
}
