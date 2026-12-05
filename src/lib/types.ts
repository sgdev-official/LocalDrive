export type Provider = "drive" | "terabox";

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
