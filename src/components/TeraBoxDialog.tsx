import { useEffect, useState } from "react";
import { Database, Loader2 } from "lucide-react";
import { api, describeError } from "../lib/api";
import type { Status } from "../lib/types";
import { Modal } from "./Modal";

interface TeraBoxDialogProps {
  open: boolean;
  defaultLabel: string;
  onClose: () => void;
  onDone: (status: Status) => void;
}

export function TeraBoxDialog({ open, defaultLabel, onClose, onDone }: TeraBoxDialogProps) {
  const [label, setLabel] = useState(defaultLabel);
  const [cookie, setCookie] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!open) return;
    setLabel(defaultLabel);
    setCookie("");
    setBusy(false);
    setError("");
  }, [open, defaultLabel]);

  const submit = async () => {
    if (!cookie.trim()) {
      setError("Paste your ndus cookie first.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      const status = await api.addTerabox(cookie.trim(), label.trim() || defaultLabel);
      onDone(status);
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal open={open} title="Connect TeraBox" onClose={busy ? () => undefined : onClose}>
      <div className="dialog-body">
        <p className="dialog-lead">
          TeraBox has no official API. LocalDrive uses the community rclone connector, which needs the
          <code> ndus </code> cookie from a signed-in browser session.
        </p>

        <ol className="steps">
          <li>
            Open <strong>terabox.com</strong> and sign in.
          </li>
          <li>
            Press <kbd>F12</kbd> → <strong>Application</strong> → <strong>Cookies</strong> → terabox.com.
          </li>
          <li>
            Copy the value of <code>ndus</code> and paste it below.
          </li>
        </ol>

        <label className="field">
          <span>Account name</span>
          <input
            value={label}
            onChange={(event) => setLabel(event.target.value)}
            placeholder={defaultLabel}
            maxLength={40}
            disabled={busy}
          />
        </label>

        <label className="field">
          <span>
            ndus cookie <em>or full cookie string</em>
          </span>
          <textarea
            value={cookie}
            onChange={(event) => setCookie(event.target.value)}
            placeholder="ndus=xxxxxxxxxxxxxxxx"
            rows={3}
            spellCheck={false}
            disabled={busy}
          />
        </label>

        {error && <div className="inline-error">{error}</div>}

        <div className="dialog-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="btn btn-primary" onClick={submit} disabled={busy}>
            {busy ? <Loader2 size={16} className="spin" /> : <Database size={16} />}
            {busy ? "Checking access…" : "Connect"}
          </button>
        </div>
      </div>
      <div className="dialog-foot">
        The cookie is stored only on this PC, inside your local rclone config.
      </div>
    </Modal>
  );
}
