import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { OAuthProgress, Status } from "./types";

export const api = {
  status: () => invoke<Status>("get_status"),
  addGoogle: (label: string) => invoke<Status>("add_google", { label }),
  addTerabox: (cookie: string, label: string) => invoke<Status>("add_terabox", { cookie, label }),
  cancelOAuth: () => invoke<void>("cancel_oauth"),
  removeAccount: (id: string) => invoke<Status>("remove_account", { id }),
  mount: (id: string, drive: string) => invoke<Status>("mount_account", { id, drive }),
  unmount: (id: string) => invoke<Status>("unmount", { id }),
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
