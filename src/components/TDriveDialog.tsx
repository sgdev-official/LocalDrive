import { useEffect, useState } from "react";
import { Loader2, Send, ShieldCheck } from "lucide-react";
import { api, describeError } from "../lib/api";
import type { Status } from "../lib/types";
import { Modal } from "./Modal";

interface TDriveDialogProps {
  open: boolean;
  defaultLabel: string;
  onClose: () => void;
  onDone: (status: Status) => void;
}

export function TDriveDialog({ open, defaultLabel, onClose, onDone }: TDriveDialogProps) {
  const [label, setLabel] = useState(defaultLabel);
  const [token, setToken] = useState("");
  const [chat, setChat] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!open) return;
    setLabel(defaultLabel);
    setToken("");
    setChat("");
    setError("");
    setBusy(false);
  }, [open, defaultLabel]);

  const submit = async () => {
    if (!token.trim() || !chat.trim()) {
      setError("Enter the bot token and the numeric chat ID.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      const status = await api.addTDrive(token.trim(), chat.trim(), label.trim() || defaultLabel);
      onDone(status);
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal open={open} title="Connect T-Drive" onClose={busy ? () => undefined : onClose}>
      <div className="dialog-body">
        <p className="dialog-lead">
          T-Drive keeps your files in a Telegram chat. Every file is split into chunks and encrypted
          on this PC before upload, so Telegram only sees ciphertext. Browse, upload, download and
          search in the dashboard, or mount it as a drive letter.
        </p>

        <label className="field">
          <span>Drive name</span>
          <input
            value={label}
            onChange={(event) => setLabel(event.target.value)}
            placeholder={defaultLabel}
            maxLength={40}
            disabled={busy}
          />
        </label>
        <label className="field">
          <span>Bot token</span>
          <input
            value={token}
            onChange={(event) => setToken(event.target.value)}
            placeholder="123456:ABC-DEF…"
            autoComplete="off"
            spellCheck={false}
            disabled={busy}
          />
        </label>
        <label className="field">
          <span>Chat ID</span>
          <input
            value={chat}
            onChange={(event) => setChat(event.target.value)}
            placeholder="-1001234567890"
            inputMode="numeric"
            disabled={busy}
          />
        </label>

        {error && <div className="inline-error">{error}</div>}

        <div className="dialog-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="btn btn-primary" onClick={submit} disabled={busy}>
            {busy ? <Loader2 size={16} className="spin" /> : <Send size={16} />}
            {busy ? "Checking the chat…" : "Connect T-Drive"}
          </button>
        </div>
      </div>
      <div className="dialog-foot">
        <ShieldCheck size={15} />
        <span>
          Create a bot with @BotFather, add it to your chat or channel, then get the numeric ID from
          @userinfobot. Make the bot an admin so it can pin the index.
        </span>
      </div>
    </Modal>
  );
}
