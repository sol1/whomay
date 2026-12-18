import { useMemo } from "react";
import { Link, useParams, useSearchParams } from "react-router";
import { canOperate, useCampaign, useCloseCampaign, useDecide, useRevokeItem, useSystems, type ReviewItem, type UserRow } from "../api/client";
import { TimeAgo, absolute } from "../components/TimeAgo";
import { ErrorNotice, Loading } from "../components/Table";
import { ItemGroup, Progress, groupItems } from "./Reviews";

export function CampaignPage({ user }: { user: UserRow }) {
  const { id = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const reviewer = params.get("reviewer");
  const pending = params.get("pending") === "1";
  const q = useCampaign(id, reviewer, pending);
  const decide = useDecide();
  const close = useCloseCampaign();
  const revoke = useRevokeItem();
  const systems = useSystems();
  const admin = canOperate(user);
  const provisionable = (slug: string) => systems.data?.find((s) => s.slug === slug)?.provisioning ?? false;
  const reviewers = useMemo(() => reviewerList(q.data?.items ?? []), [q.data]);
  if (q.isPending) return <Loading what="campaign" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const { campaign: c, items } = q.data;
  const groups = groupItems(items);
  const stillHeld = items.filter((i) => i.decision === "remove" && i.held);
  const set = (k: string, v: string | null) => {
    const next = new URLSearchParams(params);
    if (v) next.set(k, v); else next.delete(k);
    setParams(next);
  };
  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs"><Link to="/workflows">Workflows</Link><span><Link to="/workflows/reviews">Reviews</Link></span><span>{c.name}</span></div>
          <h1>{c.name}</h1>
          <p className="subtitle">
            {c.kind === "manager" ? "Managers decide about what their reports hold" : "Owners decide about who holds what they own"}
            {c.system ? <> in <Link to={`/systems/${c.system.slug}`}>{c.system.name}</Link></> : " across every system"}.
            {" "}Opened <TimeAgo at={c.created_at} />{c.due_at && <>, due <span title={absolute(c.due_at)}><TimeAgo at={c.due_at} /></span></>}
            {c.closed_at && <>, closed <TimeAgo at={c.closed_at} /></>}.
          </p>
          <div style={{ marginTop: "0.75rem", maxWidth: "28rem" }}><Progress c={c} /></div>
        </div>
        {admin && c.status === "open" && (
          <div>
            <button className="quiet" disabled={close.isPending} onClick={() => close.mutate(c.id)}>Close review</button>
            {close.isError && <div className="notice bad" style={{ marginTop: "0.5rem" }}>{close.error.message}</div>}
          </div>
        )}
      </div>

      {c.still_held > 0 && (
        <div className="notice warn" style={{ marginBottom: "1rem" }}>
          {c.still_held} {c.still_held === 1 ? "grant was" : "grants were"} marked for removal and {c.still_held === 1 ? "is" : "are"} still held. Remove them in the system; the next sync clears them here.
          {stillHeld.length > 0 && stillHeld.length < items.length && !reviewer && !pending && (
            <> <button className="quiet" onClick={() => set("pending", null)}>Show</button></>
          )}
        </div>
      )}

      <div className="toolbar">
        <label className="inline">
          Reviewer{" "}
          <select value={reviewer ?? ""} onChange={(e) => set("reviewer", e.target.value || null)}>
            <option value="">Everyone</option>
            <option value="none">Nobody to ask</option>
            {reviewers.map((r) => <option key={r.id} value={r.id}>{r.name}</option>)}
          </select>
        </label>
        <label className="inline check">
          <input type="checkbox" checked={pending} onChange={(e) => set("pending", e.target.checked ? "1" : null)} /> Pending only
        </label>
        <span className="count">{items.length} {items.length === 1 ? "grant" : "grants"}</span>
      </div>

      {groups.length === 0 && <div className="empty">Nothing matches.</div>}
      {groups.map((g) => (
        <ItemGroup
          key={g.key}
          group={g}
          decide={decide}
          showReviewer
          revoke={(i) =>
            admin && i.decision === "remove" && i.held && provisionable(i.system.slug) ? (
              <div style={{ marginTop: "0.35rem" }}>
                <button className="quiet danger" disabled={revoke.isPending} onClick={() => revoke.mutate(i.id)}>Remove it now</button>
              </div>
            ) : null
          }
        />
      ))}
      {decide.isError && <div className="notice bad" style={{ marginTop: "0.75rem" }}>{decide.error.message}</div>}
      {revoke.isError && <div className="notice bad" style={{ marginTop: "0.75rem" }}>{revoke.error.message}</div>}
      {!admin && c.status === "open" && (
        <p className="muted" style={{ marginTop: "1rem" }}>You can decide the items assigned to you; others are shown for context.</p>
      )}
    </>
  );
}

function reviewerList(items: ReviewItem[]): { id: string; name: string }[] {
  const map = new Map<string, string>();
  for (const i of items) if (i.reviewer) map.set(i.reviewer.id, i.reviewer.display_name);
  return [...map].map(([id, name]) => ({ id, name })).sort((a, b) => a.name.localeCompare(b.name));
}
