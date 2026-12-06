import { useEffect, useRef, useState } from "react";
import { RefreshCw, ScrollText } from "lucide-react";
import { api, describeError } from "../lib/api";
import type { Account } from "../lib/types";
import { Modal } from "./Modal";

interface LogDialogProps {
  open: boolean;
  account: Account | null;
  onClose: () => void;
}

export function LogDialog({ open, account, onClose }: LogDialogProps) {
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const view = useRef<HTMLPreElement | null>(null);

  const load = async () => {
    if (!account) return;
    setLoading(true);
    try {
      const next = await api.getLogs(account.id);
      setText(next);
      setError("");
      window.setTimeout(() => {
        if (view.current) view.current.scrollTop = view.current.scrollHeight;
      }, 0);
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (!open || !account) return;
    setText("");
    setError("");
    void load();
    const timer = window.setInterval(() => void load(), 2500);
    return () => window.clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, account?.id]);

  return (
    <Modal open={open} title={`Mount log · ${account?.label ?? ""}`} onClose={onClose} wide>
      <div className="log-body">
        <div className="log-toolbar">
          <span className="muted">
            {loading ? "Reading…" : "Live tail, refreshed every few seconds"}
          </span>
          <button type="button" className="btn btn-ghost" onClick={() => void load()} disabled={loading}>
            <RefreshCw size={14} className={loading ? "spin" : undefined} /> Refresh
          </button>
        </div>
        {error && <div className="inline-error">{error}</div>}
        <pre className="log-view" ref={view}>
          {text || "No mount log yet. Mount this account once and its rclone log will appear here."}
        </pre>
      </div>
      <div className="dialog-foot">
        <ScrollText size={14} />
        <span>The last 32 KB of this account's rclone mount log, stored on this PC.</span>
      </div>
    </Modal>
  );
}
