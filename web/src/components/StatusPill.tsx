const TONE: Record<string, "ok" | "warn" | "bad" | ""> = {
  succeeded: "ok",
  enabled: "ok",
  running: "warn",
  pending: "warn",
  disabled: "warn",
  failed: "bad",
  deleted: "bad",
  revoked: "bad",
};

const LABEL: Record<string, string> = {
  succeeded: "Synced",
  running: "Syncing",
  failed: "Failed",
  enabled: "Enabled",
  disabled: "Disabled",
  deleted: "Deleted",
  pending: "Pending",
  revoked: "Revoked",
};

export function StatusPill({ status }: { status: string | null | undefined }) {
  if (!status) return <span className="pill">Never synced</span>;
  return <span className={`pill ${TONE[status] ?? ""}`}>{LABEL[status] ?? status}</span>;
}
