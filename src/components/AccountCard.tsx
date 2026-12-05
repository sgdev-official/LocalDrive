import { Cloud, Database, FolderOpen, Loader2, Trash2 } from "lucide-react";
import type { Account } from "../lib/types";

interface AccountCardProps {
  account: Account;
  letters: string[];
  selectedLetter: string;
  busy: boolean;
  onSelectLetter: (letter: string) => void;
  onMount: () => void;
  onUnmount: () => void;
  onOpen: () => void;
  onRemove: () => void;
}

export function AccountCard({
  account,
  letters,
  selectedLetter,
  busy,
  onSelectLetter,
  onMount,
  onUnmount,
  onOpen,
  onRemove,
}: AccountCardProps) {
  const Icon = account.provider === "drive" ? Cloud : Database;
  const providerName = account.provider === "drive" ? "Google Drive" : "TeraBox";
  const mounted = account.mounted;

  return (
    <article className="account-card">
      <div className="account-main">
        <span className={`account-icon ${account.provider === "drive" ? "tone-blue" : "tone-amber"}`}>
          <Icon size={20} strokeWidth={1.8} />
        </span>
        <div className="account-copy">
          <div className="account-title">
            {account.label}
            {mounted && (
              <span className="status-pill">
                <span className="status-dot" /> Mounted
              </span>
            )}
          </div>
          <div className="account-sub">
            {providerName} · {account.id}
            {mounted && ` · ${mounted}:`}
          </div>
        </div>
      </div>

      <div className="account-actions">
        {mounted ? (
          <>
            <button type="button" className="btn btn-ghost" onClick={onOpen} disabled={busy}>
              <FolderOpen size={16} /> Open {mounted}:
            </button>
            <button type="button" className="btn btn-ghost danger" onClick={onUnmount} disabled={busy}>
              {busy ? <Loader2 size={16} className="spin" /> : null} Unmount
            </button>
          </>
        ) : (
          <>
            <label className="letter-select">
              <span>Drive</span>
              <select
                value={selectedLetter}
                onChange={(event) => onSelectLetter(event.target.value)}
                disabled={busy || letters.length === 0}
                aria-label={`Drive letter for ${account.label}`}
              >
                {letters.map((letter) => (
                  <option key={letter} value={letter}>
                    {letter}:
                  </option>
                ))}
              </select>
            </label>
            <button
              type="button"
              className="btn btn-primary"
              onClick={onMount}
              disabled={busy || letters.length === 0}
            >
              {busy ? <Loader2 size={16} className="spin" /> : <Cloud size={16} />}
              Mount
            </button>
            <button type="button" className="icon-btn subtle" onClick={onRemove} disabled={busy} aria-label={`Remove ${account.label}`}>
              <Trash2 size={16} />
            </button>
          </>
        )}
      </div>
    </article>
  );
}
