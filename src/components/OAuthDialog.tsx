import { useEffect, useRef, useState } from "react";
import { Check, ExternalLink, Loader2, ShieldCheck } from "lucide-react";
import { api, describeError, onOAuthProgress } from "../lib/api";
import type { OAuthProvider, Status } from "../lib/types";
import { Modal } from "./Modal";

interface OAuthDialogProps {
  open: boolean;
  provider: OAuthProvider;
  providerLabel: string;
  defaultLabel: string;
  onClose: () => void;
  onDone: (status: Status) => void;
}

type Phase = "ready" | "waiting" | "finishing" | "error";

export function OAuthDialog({
  open,
  provider,
  providerLabel,
  defaultLabel,
  onClose,
  onDone,
}: OAuthDialogProps) {
  const [phase, setPhase] = useState<Phase>("ready");
  const [label, setLabel] = useState(defaultLabel);
  const [url, setUrl] = useState<string | null>(null);
  const [message, setMessage] = useState("");
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    setPhase("ready");
    setUrl(null);
    setMessage("");
    setLabel(defaultLabel);
  }, [open, defaultLabel, provider]);

  useEffect(() => {
    if (!open) return;
    const pending = onOAuthProgress((progress) => {
      if (!alive.current) return;
      if (progress.stage === "waiting") {
        setPhase("waiting");
        if (progress.url) setUrl(progress.url);
      } else if (progress.stage === "finishing") {
        setPhase("finishing");
      } else if (progress.stage === "error") {
        setPhase("error");
        setMessage(progress.message ?? "Sign-in failed.");
      }
    });
    return () => {
      void pending.then((unlisten) => unlisten());
    };
  }, [open]);

  const start = async () => {
    setPhase("waiting");
    setMessage("");
    setUrl(null);
    try {
      const status = await api.addOAuth(provider, label.trim() || defaultLabel);
      if (alive.current) onDone(status);
    } catch (error) {
      if (alive.current) {
        setPhase("error");
        setMessage(describeError(error));
      }
    }
  };

  const cancel = () => {
    void api.cancelOAuth();
    onClose();
  };

  return (
    <Modal
      open={open}
      title={`Connect ${providerLabel}`}
      onClose={phase === "waiting" ? cancel : onClose}
    >
      {phase === "ready" && (
        <div className="dialog-body">
          <p className="dialog-lead">
            Your browser opens for {providerLabel} sign-in. LocalDrive never sees your password — it
            only stores the access token rclone receives.
          </p>
          <label className="field">
            <span>Account name</span>
            <input
              value={label}
              onChange={(event) => setLabel(event.target.value)}
              placeholder={defaultLabel}
              maxLength={40}
              autoFocus
            />
          </label>
          <div className="dialog-actions">
            <button type="button" className="btn btn-ghost" onClick={onClose}>
              Cancel
            </button>
            <button type="button" className="btn btn-primary" onClick={start}>
              Continue to {providerLabel}
            </button>
          </div>
        </div>
      )}

      {(phase === "waiting" || phase === "finishing") && (
        <div className="dialog-body center">
          <div className="auth-orbit">
            <Loader2 size={26} className="spin" />
          </div>
          <h3>{phase === "finishing" ? "Finishing up…" : "Waiting for your browser"}</h3>
          <p className="dialog-lead">
            {phase === "finishing"
              ? "Saving the account and refreshing your drive list."
              : `Sign in with the ${providerLabel} account you want to mount. This window updates on its own.`}
          </p>
          {url && phase === "waiting" && (
            <button type="button" className="btn btn-ghost" onClick={() => void api.openUrl(url)}>
              <ExternalLink size={16} /> Reopen sign-in page
            </button>
          )}
          <div className="dialog-actions">
            <button type="button" className="btn btn-ghost" onClick={cancel}>
              Cancel
            </button>
          </div>
        </div>
      )}

      {phase === "error" && (
        <div className="dialog-body center">
          <div className="auth-orbit error">!</div>
          <h3>Sign-in didn’t finish</h3>
          <p className="dialog-lead">{message}</p>
          <div className="dialog-actions">
            <button type="button" className="btn btn-ghost" onClick={onClose}>
              Close
            </button>
            <button type="button" className="btn btn-primary" onClick={start}>
              Try again
            </button>
          </div>
        </div>
      )}

      <div className="dialog-foot">
        <ShieldCheck size={15} />
        <span>Tokens stay on this PC in your rclone config.</span>
        <Check size={15} className="foot-check" />
      </div>
    </Modal>
  );
}
