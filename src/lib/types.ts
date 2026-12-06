export type Provider =
  | "drive"
  | "dropbox"
  | "onedrive"
  | "box"
  | "pcloud"
  | "yandex"
  | "mega"
  | "terabox";

export type OAuthProvider = Exclude<Provider, "terabox" | "mega">;

export const PROVIDER_NAMES: Record<Provider, string> = {
  drive: "Google Drive",
  dropbox: "Dropbox",
  onedrive: "OneDrive",
  box: "Box",
  pcloud: "pCloud",
  yandex: "Yandex Disk",
  mega: "MEGA",
  terabox: "TeraBox",
};

export function providerName(provider: string): string {
  return PROVIDER_NAMES[provider as Provider] ?? "Cloud storage";
}

export interface Account {
  id: string;
  provider: Provider;
  label: string;
  mounted: string | null;
}

export interface Mount {
  id: string;
  remote: string;
  drive: string;
  started: number;
}

export interface Status {
  engine: string | null;
  accounts: Account[];
  mounts: Mount[];
  letters: string[];
}

export interface OAuthProgress {
  stage: "launching" | "waiting" | "finishing" | "error";
  url?: string;
  message?: string;
}

export interface BrowseEntry {
  name: string;
  path: string;
  isDir: boolean;
  size: number;
  modified: string;
}

export interface BrowseListing {
  path: string;
  entries: BrowseEntry[];
}

export interface SearchHit {
  accountId: string;
  label: string;
  provider: Provider;
  name: string;
  path: string;
  size: number;
}

export interface SearchGroup {
  accountId: string;
  label: string;
  hits: SearchHit[];
  error: string | null;
  truncated: boolean;
}
