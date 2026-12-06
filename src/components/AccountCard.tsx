import { Cloud, Compass, Database, FolderOpen, Loader2, ScrollText, Trash2 } from "lucide-react";
import type { Account } from "../lib/types";
import { providerName } from "../lib/types";

interface AccountCardProps {
  account: Account;
  letters: string[];
  selectedLetter: string;
  busy: boolean;
  onSelectLetter: (letter: string) => void;
  onMount: () => void;
  onUnmount: () => void;
  onOpen: () => void;
  onBrowse: () => void;
  onLogs: () => void;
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
  onBrowse,
  onLogs,
  onRemove,
}: AccountCardProps) {
  const dataProvider = account.provider === "terabox" || account.provider === "mega";
  const Icon = dataProvider ? Database : Cloud;
  const tone = dataProvider ? "tone-amber" : "tone-blue";
  const mounted = account.mounted;

  return (
    <article className="account-card">
      <div className="account-main">
        <span className={`account-icon ${tone}`}>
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
            {providerName(account.provider)} · {account.id}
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
            <button type="button" className="btn btn-ghost" onClick={onBrowse} disabled={busy}>
              <Compass size={16} /> Browse
            </button>
            <button
              type="button"
              className="icon-btn subtle"
              onClick={onLogs}
              disabled={busy}
              aria-label={`Logs for ${account.label}`}
              title="Mount logs"
            >
              <ScrollText size={16} />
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
            <button type="button" className="btn btn-ghost" onClick={onBrowse} disabled={busy}>
              <Compass size={16} /> Browse
            </button>
            <button
              type="button"
              className="icon-btn subtle"
              onClick={onLogs}
              disabled={busy}
              aria-label={`Logs for ${account.label}`}
              title="Mount logs"
            >
              <ScrollText size={16} />
            </button>
            <button
              type="button"
              className="icon-btn subtle"
              onClick={onRemove}
              disabled={busy}
              aria-label={`Remove ${account.label}`}
            >
              <Trash2 size={16} />
            </button>
          </>
        )}
      </div>
    </article>
  );
}
