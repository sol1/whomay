import { useState } from "react";
import { Link, useParams } from "react-router";
import {
  canOperate,
  useCloseLeaverCase,
  useLeaverCase,
  useRevokeLeaverCase,
  type LeaverItem,
  type UserRow,
} from "../api/client";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo, absolute } from "../components/TimeAgo";
import { ErrorNotice, Loading, TableWrap } from "../components/Table";
import { CaseProgress, ItemActions, ItemState, what } from "./Leavers";

export function LeaverCasePage({ user }: { user: UserRow }) {
  const { id = "" } = useParams();
  const q = useLeaverCase(id);
  const revokeAll = useRevokeLeaverCase(id);
  const close = useCloseLeaverCase(id);
  const [closing, setClosing] = useState<string | null>(null);
  if (q.isPending) return <Loading what="leaver case" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const { case: c, items } = q.data;
  const admin = canOperate(user);
  const me = user.identity_id ?? null;
  const revocable = items.filter((i) => !i.cleared && !i.action && i.provisionable).length;
  const byAccount = new Map<string, LeaverItem[]>();
  for (const i of items) {
    const list = byAccount.get(i.account_id) ?? [];
    list.push(i);
    byAccount.set(i.account_id, list);
  }
  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs"><Link to="/workflows">Workflows</Link><span><Link to="/workflows/leavers">Leavers</Link></span><span>{c.person.display_name}</span></div>
          <h1>{c.person.display_name}</h1>
          <p className="subtitle">
            <StatusPill status={c.status} />{" "}
            <Link to={`/people/${c.person.id}`}>{c.person.display_name}</Link>
            {c.person.title && <>, {c.person.title},</>} left the people source{" "}
            <span title={c.left_at ? absolute(c.left_at) : undefined}><TimeAgo at={c.left_at ?? c.opened_at} /></span>.
            {" "}Case opened <TimeAgo at={c.opened_at} />
            {c.closed_at && <>, closed <TimeAgo at={c.closed_at} />{c.closed_by ? <> by <b>{c.closed_by}</b></> : " by whomay"}{c.close_note && <>: “{c.close_note}”</>}</>}.
          </p>
          <div style={{ marginTop: "0.75rem", maxWidth: "28rem" }}><CaseProgress c={c} /></div>
        </div>
        {admin && c.status === "open" && (
          <div className="actions-inline" style={{ alignItems: "flex-start" }}>
            {revocable > 0 && (
              <button disabled={revokeAll.isPending} onClick={() => revokeAll.mutate()}>
                {revokeAll.isPending ? "Revoking…" : `Revoke ${revocable === 1 ? "the one grant" : `all ${revocable} grants`} whomay can`}
              </button>
            )}
            {closing === null
              ? <button className="quiet" onClick={() => setClosing("")}>Close case</button>
              : (
                <form className="actions-inline" onSubmit={(e) => { e.preventDefault(); close.mutate(closing || null); }}>
                  <input type="text" value={closing} onChange={(e) => setClosing(e.target.value)} placeholder="Why, with things still open" autoFocus />
                  <button type="submit" disabled={close.isPending}>Close</button>
                  <button type="button" className="quiet" onClick={() => setClosing(null)}>Back</button>
                </form>
              )}
          </div>
        )}
      </div>
      {revokeAll.data && (
        <div className={`notice ${revokeAll.data.failed ? "warn" : ""}`} style={{ marginBottom: "1rem" }}>
          Sent {revokeAll.data.sent} {revokeAll.data.sent === 1 ? "revoke" : "revokes"} to the connectors
          {revokeAll.data.failed > 0 && <>, {revokeAll.data.failed} failed (see each item)</>}
          {revokeAll.data.left > 0 && <>; {revokeAll.data.left} {revokeAll.data.left === 1 ? "item needs" : "items need"} a hand: accounts, and grants in sources whomay may not change</>}.
          The next sync shows what is gone.
        </div>
      )}
      {(revokeAll.isError || close.isError) && <div className="notice bad" style={{ marginBottom: "1rem" }}>{(revokeAll.error ?? close.error)?.message}</div>}

      <h2>What they still held</h2>
      <p>
        Each account, and every direct grant on it. Access through group membership goes when the membership does. An item clears when a sync shows it gone, whoever removed it.
      </p>
      <TableWrap>
        <thead>
          <tr><th>What</th><th>Who answers</th><th>Where it stands</th><th></th></tr>
        </thead>
        <tbody>
          {[...byAccount.values()].map((group) => (
            <AccountGroup key={group[0].account_id} items={group} admin={admin} me={me} open={c.status === "open"} />
          ))}
        </tbody>
      </TableWrap>
    </>
  );
}

function AccountGroup({ items, admin, me, open }: { items: LeaverItem[]; admin: boolean; me: string | null; open: boolean }) {
  // The account item first, then its grants.
  const sorted = [...items].sort((a, b) => Number(a.kind === "grant") - Number(b.kind === "grant"));
  return (
    <>
      {sorted.map((i) => (
        <tr key={i.id} className={i.kind === "account" ? "group" : "sub"}>
          <td>
            {what(i)}
            <div className="muted small">
              {i.kind === "account" && i.account_identifier && <>{i.account_identifier}, </>}
              held since <TimeAgo at={i.since} />
            </div>
          </td>
          <td>{i.assignee ? <Link to={`/people/${i.assignee.id}`}>{i.assignee.display_name}</Link> : <span className="muted">Admins (nobody owns this)</span>}</td>
          <td><ItemState i={i} /></td>
          <td className="num actions-col">{open && <ItemActions i={i} admin={admin} mine={!!i.assignee && i.assignee.id === me} />}</td>
        </tr>
      ))}
    </>
  );
}
