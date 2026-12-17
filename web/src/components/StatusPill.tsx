const TONE: Record<string, "ok" | "warn" | "bad" | ""> = {
  succeeded: "ok",
  enabled: "ok",
  active: "ok",
  running: "warn",
  pending: "warn",
  disabled: "warn",
  suspended: "warn",
  stale: "warn",
  failed: "bad",
  deleted: "bad",
  revoked: "bad",
  deprovisioned: "bad",
  approved: "ok",
  fulfilled: "ok",
  denied: "bad",
  cancelled: "",
  keep: "ok",
  remove: "bad",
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
  active: "Active",
  suspended: "Suspended",
  deprovisioned: "Left",
  stale: "Stale",
  approved: "Approved",
  fulfilled: "Fulfilled",
  denied: "Denied",
  cancelled: "Withdrawn",
  keep: "Keep",
  remove: "Remove",
};

export function StatusPill({ status }: { status: string | null | undefined }) {
  if (!status) return <span className="pill">Never synced</span>;
  return <span className={`pill ${TONE[status] ?? ""}`}>{LABEL[status] ?? status}</span>;
}
