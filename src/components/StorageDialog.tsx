import { Boxes, Loader2 } from "lucide-react";
import { useEffect, useState } from "react";
import { api, describeError } from "../lib/api";
import type { Status } from "../lib/types";
import { Modal } from "./Modal";

interface StorageDialogProps {
  open: boolean;
  mode: "s3" | "b2";
  defaultLabel: string;
  onClose: () => void;
  onDone: (status: Status) => void;
}

const PRESETS = [
  { id: "aws", label: "Amazon S3", region: "us-east-1" },
  { id: "r2", label: "Cloudflare R2", region: "auto" },
  { id: "b2", label: "Backblaze B2 over S3", region: "us-west-004" },
  { id: "minio", label: "MinIO or self-hosted", region: "us-east-1" },
  { id: "other", label: "Other S3-compatible", region: "us-east-1" },
];

export function StorageDialog({ open, mode, defaultLabel, onClose, onDone }: StorageDialogProps) {
  const [label, setLabel] = useState(defaultLabel);
  const [preset, setPreset] = useState("aws");
  const [accessKey, setAccessKey] = useState("");
  const [secretKey, setSecretKey] = useState("");
  const [region, setRegion] = useState("us-east-1");
  const [endpoint, setEndpoint] = useState("");
  const [b2Account, setB2Account] = useState("");
  const [b2Key, setB2Key] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!open) return;
    setLabel(defaultLabel);
    setPreset("aws");
    setAccessKey("");
    setSecretKey("");
    setRegion("us-east-1");
    setEndpoint("");
    setB2Account("");
    setB2Key("");
    setError("");
    setBusy(false);
  }, [open, mode, defaultLabel]);

  const pickPreset = (id: string) => {
    setPreset(id);
    const found = PRESETS.find((item) => item.id === id);
    setRegion(found?.region ?? "us-east-1");
    setEndpoint("");
    setError("");
  };

  const submit = async () => {
    setError("");
    const name = label.trim() || defaultLabel;
    setBusy(true);
    try {
      if (mode === "b2") {
        if (!b2Account.trim() || !b2Key.trim()) {
          setError("Enter the Backblaze key ID and application key.");
          setBusy(false);
          return;
        }
        const status = await api.addB2(b2Account.trim(), b2Key.trim(), name);
        onDone(status);
      } else {
        if (!accessKey.trim() || !secretKey.trim()) {
          setError("Enter the access key and secret key.");
          setBusy(false);
          return;
        }
        if ((preset === "r2" || preset === "other") && !endpoint.trim()) {
          setError("This provider needs an endpoint URL.");
          setBusy(false);
          return;
        }
        const status = await api.addS3(
          preset,
          accessKey.trim(),
          secretKey.trim(),
          region.trim(),
          endpoint.trim(),
          name,
        );
        onDone(status);
      }
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setBusy(false);
    }
  };

  const endpointHint =
    preset === "r2"
      ? "https://<account-id>.r2.cloudflarestorage.com"
      : preset === "other"
        ? "https://your-endpoint.example.com"
        : "Optional — leave blank to use the provider default";

  return (
    <Modal
      open={open}
      title={mode === "b2" ? "Connect Backblaze B2" : "Connect object storage"}
      onClose={busy ? () => undefined : onClose}
    >
      <div className="dialog-body">
        <p className="dialog-lead">
          Buckets behave like folders: browse and upload here, or mount the whole account. Keys are
          stored locally in rclone.conf, like every other provider token.
        </p>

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

        {mode === "b2" ? (
          <>
            <label className="field">
              <span>Key ID</span>
              <input
                value={b2Account}
                onChange={(event) => setB2Account(event.target.value)}
                placeholder="Application key ID"
                autoComplete="off"
                disabled={busy}
              />
            </label>
            <label className="field">
              <span>Application key</span>
              <input
                type="password"
                value={b2Key}
                onChange={(event) => setB2Key(event.target.value)}
                autoComplete="off"
                disabled={busy}
              />
            </label>
          </>
        ) : (
          <>
            <label className="field">
              <span>Provider</span>
              <select
                value={preset}
                onChange={(event) => pickPreset(event.target.value)}
                disabled={busy}
              >
                {PRESETS.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.label}
                  </option>
                ))}
              </select>
            </label>
            <label className="field">
              <span>Access key ID</span>
              <input
                value={accessKey}
                onChange={(event) => setAccessKey(event.target.value)}
                autoComplete="off"
                disabled={busy}
              />
            </label>
            <label className="field">
              <span>Secret access key</span>
              <input
                type="password"
                value={secretKey}
                onChange={(event) => setSecretKey(event.target.value)}
                autoComplete="off"
                disabled={busy}
              />
            </label>
            <label className="field">
              <span>Region</span>
              <input
                value={region}
                onChange={(event) => setRegion(event.target.value)}
                placeholder="us-east-1"
                disabled={busy}
              />
            </label>
            <label className="field">
              <span>
                Endpoint <em>{preset === "r2" || preset === "other" ? "required" : "optional"}</em>
              </span>
              <input
                value={endpoint}
                onChange={(event) => setEndpoint(event.target.value)}
                placeholder={endpointHint}
                disabled={busy}
              />
            </label>
          </>
        )}

        {error && <div className="inline-error">{error}</div>}

        <div className="dialog-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="btn btn-primary" onClick={submit} disabled={busy}>
            {busy ? <Loader2 size={16} className="spin" /> : <Boxes size={16} />}
            {busy ? "Checking keys…" : "Connect"}
          </button>
        </div>
      </div>
      <div className="dialog-foot">
        For Cloudflare R2, give the token permission to list buckets; a single-bucket token cannot
        open the account root.
      </div>
    </Modal>
  );
}
