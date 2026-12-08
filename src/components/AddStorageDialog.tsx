import { Box, Boxes, Cloud, Database, Flame, HardDrive, Lock, Send } from "lucide-react";
import { useEffect, useState } from "react";
import type { OAuthProvider } from "../lib/types";
import { PROVIDER_NAMES } from "../lib/types";
import { Modal } from "./Modal";
import { ProviderCard } from "./ProviderCard";

interface AddStorageDialogProps {
  open: boolean;
  onClose: () => void;
  onOAuth: (provider: OAuthProvider) => void;
  onMega: () => void;
  onTerabox: () => void;
  onMediaFire: () => void;
  onTDrive: () => void;
  onBucket: (mode: "s3" | "b2") => void;
}

const OAUTH_CARDS: Array<{
  provider: OAuthProvider;
  icon: typeof Cloud;
  tone: "blue" | "amber" | "slate";
  description: string;
  badge?: string;
}> = [
  {
    provider: "drive",
    icon: Cloud,
    tone: "blue",
    description: "One or more Google accounts.",
    badge: "Multi-account",
  },
  { provider: "dropbox", icon: Box, tone: "blue", description: "Dropbox files on a drive letter." },
  { provider: "onedrive", icon: Cloud, tone: "blue", description: "Personal or work OneDrive." },
  { provider: "box", icon: Box, tone: "blue", description: "Box accounts through OAuth." },
  { provider: "pcloud", icon: Cloud, tone: "blue", description: "pCloud storage, OAuth." },
  { provider: "yandex", icon: HardDrive, tone: "blue", description: "Yandex Disk, OAuth." },
];

export function AddStorageDialog({
  open,
  onClose,
  onOAuth,
  onMega,
  onTerabox,
  onMediaFire,
  onTDrive,
  onBucket,
}: AddStorageDialogProps) {
  const [query, setQuery] = useState("");

  useEffect(() => {
    if (open) setQuery("");
  }, [open]);

  const match = (...text: string[]) =>
    !query.trim() || text.join(" ").toLowerCase().includes(query.trim().toLowerCase());

  return (
    <Modal open={open} title="Add storage" onClose={onClose} wide>
      <div className="dialog-body add-storage">
        <p className="dialog-lead">
          Connect the cloud you already pay for. Every provider mounts as a drive letter and also
          works inside this dashboard without mounting.
        </p>
        <div className="search-bar compact">
          <input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Filter providers…"
            autoFocus
            aria-label="Filter providers"
          />
        </div>

        <div className="provider-grid">
          {OAUTH_CARDS.filter((card) => match(card.provider, card.description)).map((card) => (
            <ProviderCard
              key={card.provider}
              icon={card.icon}
              tone={card.tone}
              name={PROVIDER_NAMES[card.provider]}
              description={card.description}
              badge={card.badge}
              onClick={() => onOAuth(card.provider)}
            />
          ))}
          {match("mega") && (
            <ProviderCard
              icon={Lock}
              tone="amber"
              name="MEGA"
              description="Email, password and optional 2FA."
              onClick={onMega}
            />
          )}
          {match("terabox") && (
            <ProviderCard
              icon={Database}
              tone="amber"
              name="TeraBox"
              description="In-app sign-in, multiple accounts."
              badge="Multi-account"
              onClick={onTerabox}
            />
          )}
          {match("mediafire") && (
            <ProviderCard
              icon={Flame}
              tone="amber"
              name="MediaFire"
              description="Email and password. Dashboard only."
              onClick={onMediaFire}
            />
          )}
          {match("tdrive t-drive telegram") && (
            <ProviderCard
              icon={Send}
              tone="amber"
              name="T-Drive"
              description="Telegram-backed drive, encrypted. Dashboard only."
              onClick={onTDrive}
            />
          )}
          {match("s3 r2 object bucket") && (
            <ProviderCard
              icon={Boxes}
              tone="slate"
              name="S3 / R2 bucket"
              description="AWS, Cloudflare R2, MinIO, Wasabi…"
              onClick={() => onBucket("s3")}
            />
          )}
          {match("backblaze b2") && (
            <ProviderCard
              icon={Flame}
              tone="slate"
              name="Backblaze B2"
              description="Native B2 key ID and app key."
              onClick={() => onBucket("b2")}
            />
          )}
        </div>
      </div>
    </Modal>
  );
}
