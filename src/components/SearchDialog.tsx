import { useEffect, useState } from "react";
import { FileSearch, Loader2, Search } from "lucide-react";
import { api, describeError } from "../lib/api";
import type { SearchGroup, SearchHit } from "../lib/types";
import { Modal } from "./Modal";

interface SearchDialogProps {
  open: boolean;
  initialQuery?: string;
  onClose: () => void;
  onOpenHit: (hit: SearchHit) => void;
}

function formatSize(size: number): string {
  if (size < 0) return "";
  if (size < 1024) return `${size} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = size / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value >= 10 ? 0 : 1)} ${units[unit]}`;
}

export function SearchDialog({ open, initialQuery = "", onClose, onOpenHit }: SearchDialogProps) {
  const [query, setQuery] = useState("");
  const [groups, setGroups] = useState<SearchGroup[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const run = async (textArg?: string) => {
    const text = (textArg ?? query).trim();
    if (!text) {
      setError("Type part of a file name first.");
      return;
    }
    setBusy(true);
    setError("");
    setGroups(null);
    try {
      setGroups(await api.searchAll(text));
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    if (!open) return;
    const next = initialQuery.trim();
    setQuery(next);
    setGroups(null);
    setError("");
    if (next) void run(next);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, initialQuery]);

  const total = groups?.reduce((count, group) => count + group.hits.length, 0) ?? 0;

  return (
    <Modal open={open} title="Search every drive" onClose={onClose} wide>
      <div className="search-body">
        <p className="dialog-lead">
          Find a file name across every connected account. Accounts without a search API, including
          TeraBox, are scanned through rclone directly. No mount is required.
        </p>

        <div className="search-bar">
          <Search size={16} />
          <input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !busy) void run();
            }}
            placeholder="e.g. invoice 2026"
            maxLength={80}
            autoFocus
          />
          <button type="button" className="btn btn-primary" onClick={() => void run()} disabled={busy}>
            {busy ? <Loader2 size={15} className="spin" /> : <Search size={15} />}
            {busy ? "Searching…" : "Search"}
          </button>
        </div>

        {error && <div className="inline-error">{error}</div>}

        {busy && (
          <div className="search-status">
            <Loader2 size={16} className="spin" /> Listing file names from each account in parallel.
          </div>
        )}

        {groups && (
          <div className="search-results">
            {groups.length === 0 && (
              <div className="browse-empty">Connect an account first, then search again.</div>
            )}
            {groups.map((group) => (
              <section className="search-group" key={group.accountId}>
                <header>
                  <strong>{group.label}</strong>
                  <span>
                    {group.error
                      ? group.error
                      : `${group.hits.length} match${group.hits.length === 1 ? "" : "es"}${
                          group.truncated ? " (showing first 100)" : ""
                        }`}
                  </span>
                </header>
                {group.hits.map((hit) => (
                  <div className="search-hit" key={`${hit.accountId}:${hit.path}`}>
                    <FileSearch size={15} />
                    <span className="search-hit-name">{hit.name}</span>
                    <span className="search-hit-path" title={hit.path}>
                      {hit.path}
                    </span>
                    <span className="browse-meta">{formatSize(hit.size)}</span>
                    <button
                      type="button"
                      className="btn btn-ghost browse-action"
                      onClick={() => onOpenHit(hit)}
                    >
                      Show
                    </button>
                  </div>
                ))}
              </section>
            ))}
            {groups.length > 0 && !busy && (
              <p className="search-total">
                {total} file{total === 1 ? "" : "s"} found. Matches stop at 100 per account.
              </p>
            )}
          </div>
        )}
      </div>
      <div className="dialog-foot">
        Searches run for up to about 40 seconds per account, four accounts at a time.
      </div>
    </Modal>
  );
}
