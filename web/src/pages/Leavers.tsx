import { useState } from "react";
import { Link } from "react-router";
import {
  canOperate,
  useActOnLeaverItem,
  useLeaverCases,
  useMyLeaverItems,
  useRevokeLeaverItem,
  type LeaverCase,
  type LeaverItem,
  type UserRow,
} from "../api/client";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo, absolute } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";
import { ForApps } from "../components/AppRefs";

export function LeaversPage({ user }: { user: UserRow }) {
  const [showClosed, setShowClosed] = useState(false);
  return (
    <>
      <p className="lede">
        When the people source stops listing someone, every account and grant they still hold becomes a case. Owners remove what is theirs, whomay revokes where it may, and each sync confirms what is gone.
      </p>
      <Mine user={user} />
      <section>
        <h2>Cases</h2>
        <label className="inline check" style={{ marginBottom: "0.75rem" }}>
          <input type="checkbox" checked={showClosed} onChange={(e) => setShowClosed(e.target.checked)} /> Show closed cases
        </label>
        <Cases status={showClosed ? null : "open"} />
      </section>
    </>
  );
}

/** What an item is: the account itself, or what the account holds. */
export function what(i: LeaverItem) {
  if (i.kind === "account") {
    return (
      <>
        The account <Link to={`/accounts/${i.account_id}`}>{i.account_name}</Link>
        {i.account_classification === "privileged" && <> <span className="pill warn">Privileged</span></>}
        {i.account_classification === "service" && <> <span className="pill">Service</span></>}
        <span className="muted"> in {i.system.name}</span>
        <ForApps apps={i.apps} />
      </>
    );
  }
  const e = i.entitlement;
  if (!e) return <span className="muted">a grant</span>;
  return (
    <>
      {e.purpose === "assignment" ? "Membership of " : <>{e.display_name} on </>}
      <Link to={`/resources/${e.resource.id}`}>{e.resource.display_name}</Link>
      <span className="muted"> in {i.system.name}</span>
      <ForApps apps={i.apps} />
    </>
  );
}

/** Where an item stands: gone, kept, waiting on a sync, or open. */
export function ItemState({ i }: { i: LeaverItem }) {
  if (i.cleared) {
    return (
      <>
        <StatusPill status="cleared" />
        {i.cleared_at && <span className="muted small" title={absolute(i.cleared_at)}> <TimeAgo at={i.cleared_at} /></span>}
        {i.action === "kept" && <span className="muted small"> (was to be kept)</span>}
      </>
    );
  }
  if (i.action === "kept") {
    return (
      <>
        <StatusPill status="kept" />
        {i.note && <span className="muted small"> “{i.note}”</span>}
        {i.acted_by && <span className="muted small"> by {i.acted_by}</span>}
      </>
    );
  }
  if (i.action === "revoked" || i.action === "manual") {
    return (
      <>
        <StatusPill status="waiting" />
        <span className="muted small"> {i.action === "revoked" ? "revoke sent" : "removed by hand"}{i.acted_by && <> by {i.acted_by}</>} <TimeAgo at={i.acted_at} /></span>
      </>
    );
  }
  return (
    <>
      <StatusPill status="open" />
      {i.error && <span className="attention small"> last revoke failed: {i.error}</span>}
    </>
  );
}

/** Buttons for one open item: revoke through the connector, done by hand, keep. */
export function ItemActions({ i, admin, mine }: { i: LeaverItem; admin: boolean; mine: boolean }) {
  const act = useActOnLeaverItem();
  const revoke = useRevokeLeaverItem();
  const [keeping, setKeeping] = useState<string | null>(null);
  if (i.cleared || i.action) return null;
  if (!admin && !mine) return null;
  const busy = act.isPending || revoke.isPending;
  if (keeping !== null) {
    return (
      <form className="actions-inline" onSubmit={(e) => { e.preventDefault(); act.mutate({ id: i.id, action: "kept", note: keeping }, { onSuccess: () => setKeeping(null) }); }}>
        <input type="text" value={keeping} onChange={(e) => setKeeping(e.target.value)} placeholder="Why it stays" autoFocus required />
        <button type="submit" disabled={busy}>Keep it</button>
        <button type="button" className="quiet" onClick={() => setKeeping(null)}>Back</button>
      </form>
    );
  }
  return (
    <span className="actions-inline">
      {admin && i.provisionable && (
        <button disabled={busy} onClick={() => revoke.mutate(i.id)}>{revoke.isPending ? "Revoking…" : "Revoke now"}</button>
      )}
      <button className="quiet" disabled={busy} onClick={() => act.mutate({ id: i.id, action: "manual" })}>Removed by hand</button>
      <button className="quiet" disabled={busy} onClick={() => setKeeping("")}>Keep</button>
      {(act.isError || revoke.isError) && <span className="attention small">{(act.error ?? revoke.error)?.message}</span>}
    </span>
  );
}

function Mine({ user }: { user: UserRow }) {
  const q = useMyLeaverItems();
  const admin = canOperate(user);
  if (q.isPending || q.isError || q.data.length === 0) return null;
  const byPerson = new Map<string, LeaverItem[]>();
  for (const i of q.data) {
    const list = byPerson.get(i.case_id) ?? [];
    list.push(i);
    byPerson.set(i.case_id, list);
  }
  return (
    <section>
      <h2>Waiting on you</h2>
      <p className="muted" style={{ marginBottom: "0.75rem" }}>
        Things you answer for that a leaver still holds{admin && ", and things nobody owns"}. Remove them in the source and say so here, or keep them on purpose with a reason.
      </p>
      <TableWrap>
        <tbody>
          {[...byPerson.entries()].map(([caseId, items]) => (
            <GroupRows key={caseId} caseId={caseId} items={items} admin={admin} me={user.identity_id ?? null} />
          ))}
        </tbody>
      </TableWrap>
    </section>
  );
}

function GroupRows({ caseId, items, admin, me }: { caseId: string; items: LeaverItem[]; admin: boolean; me: string | null }) {
  const p = items[0].person;
  return (
    <>
      <tr className="group">
        <td colSpan={3}>
          <Link to={`/people/${p.id}`}>{p.display_name}</Link> left; <Link to={`/workflows/leavers/${caseId}`}>the case</Link> lists everything.
        </td>
      </tr>
      {items.map((i) => (
        <tr key={i.id}>
          <td>{what(i)}<div className="muted small">held since <TimeAgo at={i.since} /></div></td>
          <td>{i.assignee ? <span className="muted small">{i.assignee.display_name}</span> : <span className="muted small">Nobody owns this</span>}</td>
          <td className="num actions-col"><ItemActions i={i} admin={admin} mine={!!i.assignee && i.assignee.id === me} /></td>
        </tr>
      ))}
    </>
  );
}

export function CaseProgress({ c }: { c: LeaverCase }) {
  const done = c.cleared + c.kept;
  const pct = c.items ? Math.round((done / c.items) * 100) : 0;
  const parts = [
    `${c.cleared} gone`,
    c.kept ? `${c.kept} kept` : "",
    c.waiting ? `${c.waiting} waiting for a sync` : "",
    c.open ? `${c.open} open` : "",
  ].filter(Boolean);
  return (
    <div className="progress" title={parts.join(", ")}>
      <div className="bar"><span style={{ width: `${pct}%` }} /></div>
      <span className="muted small">{done} of {c.items} settled: {parts.join(", ")}</span>
    </div>
  );
}

function Cases({ status }: { status: "open" | null }) {
  const q = useLeaverCases(status);
  if (q.isPending) return <Loading what="leaver cases" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <TableWrap>
      <thead>
        <tr><th>Person</th><th>Left</th><th>Still in</th><th style={{ width: "28%" }}>Progress</th><th>Status</th></tr>
      </thead>
      <tbody>
        {q.data.length === 0 && (
          <EmptyRow cols={5}>
            {status === "open" ? "No leaver still holds anything whomay knows about." : "No leaver cases yet."}
          </EmptyRow>
        )}
        {q.data.map((c) => (
          <tr key={c.id}>
            <td>
              <Link to={`/workflows/leavers/${c.id}`}>{c.person.display_name}</Link>
              {c.person.title && <div className="muted small">{c.person.title}</div>}
            </td>
            <td className="when"><TimeAgo at={c.left_at ?? c.opened_at} /></td>
            <td className="muted">{c.systems.length ? c.systems.join(", ") : "—"}</td>
            <td><CaseProgress c={c} /></td>
            <td>
              <StatusPill status={c.status} />
              {c.status === "closed" && c.close_note && <div className="muted small">{c.close_note}{c.closed_by && <> ({c.closed_by})</>}</div>}
            </td>
          </tr>
        ))}
      </tbody>
    </TableWrap>
  );
}
