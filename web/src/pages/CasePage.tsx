import { useState } from "react";
import { Link, useNavigate, useParams } from "react-router";
import { canOperate, useCase, useCloseCase, useReinstate, useRevokeCase, useSuspensionToLeaver, type CaseItem, type UserRow } from "../api/client";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo } from "../components/TimeAgo";
import { ErrorNotice, Loading, TableWrap } from "../components/Table";
import { CaseProgress, ItemActions, ItemState, kindInfo, leaving, what } from "./Cases";

export function CasePage({ user }: { user: UserRow }) {
  const { id = "" } = useParams();
  const q = useCase(id);
  const revokeAll = useRevokeCase(id);
  const close = useCloseCase(id);
  const reinstate = useReinstate(id);
  const toLeaver = useSuspensionToLeaver(id);
  const navigate = useNavigate();
  const [closing, setClosing] = useState<string | null>(null);
  const [askLeaver, setAskLeaver] = useState(false);
  if (q.isPending) return <Loading what="case" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const { case: c, items } = q.data;
  const info = kindInfo(c.kind);
  const admin = canOperate(user);
  const me = user.identity_id ?? null;
  const open = c.status === "open";
  const revocable = items.filter((i) => !i.cleared && !i.action && i.provisionable).length;
  const steps = items.filter((i) => i.target === "app");
  const adds = items.filter((i) => i.kind === "add" && i.target !== "app");
  const byAccount = new Map<string, CaseItem[]>();
  for (const i of items) {
    if (i.target === "app" || i.kind === "add" || !i.account_id) continue;
    const list = byAccount.get(i.account_id) ?? [];
    list.push(i);
    byAccount.set(i.account_id, list);
  }
  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs"><Link to="/workflows">Workflows</Link><span><Link to={info.path}>{info.plural}</Link></span><span>{c.person.display_name}</span></div>
          <h1>{c.person.display_name}</h1>
          <p className="subtitle">
            <StatusPill status={c.status} />{" "}
            <Link to={`/people/${c.person.id}`}>{c.person.display_name}</Link>
            {c.person.title && <>, {c.person.title},</>} {leaving(c)}.
            {" "}Case opened <TimeAgo at={c.opened_at} /> by {c.opened_by ? <b>{c.opened_by}</b> : "whomay"}
            {c.closed_at && <>, closed <TimeAgo at={c.closed_at} />{c.closed_by ? <> by <b>{c.closed_by}</b></> : " by whomay"}{c.close_note && <>: “{c.close_note}”</>}</>}.
            {c.note && <> “{c.note}”</>}
          </p>
          <div style={{ marginTop: "0.75rem", maxWidth: "28rem" }}><CaseProgress c={c} /></div>
        </div>
        {admin && open && (
          <div className="actions-inline" style={{ alignItems: "flex-start" }}>
            {c.kind === "suspender" && (
              <>
                <button disabled={reinstate.isPending} onClick={() => reinstate.mutate(undefined, { onSuccess: (r) => void navigate(`/workflows/cases/${r.id}`) })}>
                  {reinstate.isPending ? "Reinstating…" : "Back at work"}
                </button>
                {askLeaver
                  ? (
                    <span className="actions-inline">
                      <span className="muted small">Close this and open a leaver case for today?</span>
                      <button className="danger" disabled={toLeaver.isPending} onClick={() => toLeaver.mutate(undefined, { onSuccess: (l) => void navigate(`/workflows/cases/${l.id}`) })}>Yes, not coming back</button>
                      <button className="quiet" onClick={() => setAskLeaver(false)}>Back</button>
                    </span>
                  )
                  : <button className="quiet" onClick={() => setAskLeaver(true)}>Not coming back</button>}
              </>
            )}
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
          {revokeAll.data.left > 0 && <>; {revokeAll.data.left} {revokeAll.data.left === 1 ? "item needs" : "items need"} a hand: accounts, manual steps, and grants in sources whomay may not change</>}.
          The next sync shows what is gone.
        </div>
      )}
      {(revokeAll.isError || close.isError || reinstate.isError || toLeaver.isError) && <div className="notice bad" style={{ marginBottom: "1rem" }}>{(revokeAll.error ?? close.error ?? reinstate.error ?? toLeaver.error)?.message}</div>}

      {adds.length > 0 && (
        <>
          <h2>What they get</h2>
          <p>
            Each entitlement is carried by an access request its owners approve; whomay grants it where the source allows, else somebody does and records it here. An account waits for the source to show it. An item clears when a sync shows it in place.
          </p>
          <TableWrap>
            <thead>
              <tr><th>What</th><th>Who answers</th><th>Where it stands</th><th></th></tr>
            </thead>
            <tbody>
              {adds.map((i) => (
                <tr key={i.id}>
                  <td>{what(i)}</td>
                  <td>{i.assignee ? <Link to={`/people/${i.assignee.id}`}>{i.assignee.display_name}</Link> : <span className="muted">Operators (nobody owns this)</span>}</td>
                  <td><ItemState i={i} /></td>
                  <td className="num actions-col">{open && <ItemActions i={i} admin={admin} mine={!!i.assignee && i.assignee.id === me} />}</td>
                </tr>
              ))}
            </tbody>
          </TableWrap>
        </>
      )}

      {(byAccount.size > 0 || c.kind === "leaver") && (
        <>
          <h2 style={{ marginTop: adds.length ? "2rem" : undefined }}>
            {c.kind === "suspender" ? "The checklist" : c.kind === "mover" ? "What goes, or stays" : c.left_at ? "What they still hold" : "What they hold"}
          </h2>
          <p>
            {c.kind === "suspender"
              ? "Cut what connects and disable each account at its source; logins stay, which is what makes this not a leaver. A step clears when the person who did it records it, or when a sync shows the grant gone or the account disabled."
              : c.kind === "mover"
                ? "What the person holds that the new role does not call for. The owner keeps it on purpose or removes it; an item clears when a sync shows it gone."
                : "Each account, and every direct grant on it. Access through group membership goes when the membership does. An item clears when a sync shows it gone, whoever removed it."}
          </p>
          <TableWrap>
            <thead>
              <tr><th>What</th><th>Who answers</th><th>Where it stands</th><th></th></tr>
            </thead>
            <tbody>
              {byAccount.size === 0 && <tr className="empty"><td colSpan={4}>No account or grant whomay knows about.</td></tr>}
              {[...byAccount.values()].map((group) => (
                <AccountGroup key={group[0].account_id ?? group[0].id} items={group} admin={admin} me={me} open={open} />
              ))}
            </tbody>
          </TableWrap>
        </>
      )}

      {steps.length > 0 && (
        <>
          <h2 style={{ marginTop: "2rem" }}>Steps to do by hand</h2>
          <p>Apps no source shows. The app's owner does the step and records it here; nothing else can clear it. Whomay then records the person as {c.kind === "leaver" ? "no longer holding" : "holding"} the app.</p>
          <TableWrap>
            <thead>
              <tr><th>Step</th><th>Who answers</th><th>Where it stands</th><th></th></tr>
            </thead>
            <tbody>
              {steps.map((i) => (
                <tr key={i.id}>
                  <td>
                    {what(i)}
                    {i.app && <div className="muted small"><Link to={`/apps/${i.app.slug}`}>How to do it</Link></div>}
                  </td>
                  <td>{i.assignee ? <Link to={`/people/${i.assignee.id}`}>{i.assignee.display_name}</Link> : <span className="muted">Operators (nobody owns this app)</span>}</td>
                  <td><ItemState i={i} /></td>
                  <td className="num actions-col">{open && <ItemActions i={i} admin={admin} mine={!!i.assignee && i.assignee.id === me} />}</td>
                </tr>
              ))}
            </tbody>
          </TableWrap>
        </>
      )}
    </>
  );
}

function AccountGroup({ items, admin, me, open }: { items: CaseItem[]; admin: boolean; me: string | null; open: boolean }) {
  // The account item first, then its grants.
  const sorted = [...items].sort((a, b) => Number(a.target === "grant") - Number(b.target === "grant"));
  return (
    <>
      {sorted.map((i) => (
        <tr key={i.id} className={i.target === "account" ? "group" : "sub"}>
          <td>
            {what(i)}
            <div className="muted small">
              {i.target === "account" && i.account_identifier && <>{i.account_identifier}, </>}
              held since <TimeAgo at={i.since} />
            </div>
          </td>
          <td>{i.assignee ? <Link to={`/people/${i.assignee.id}`}>{i.assignee.display_name}</Link> : <span className="muted">Operators (nobody owns this)</span>}</td>
          <td><ItemState i={i} /></td>
          <td className="num actions-col">{open && <ItemActions i={i} admin={admin} mine={!!i.assignee && i.assignee.id === me} />}</td>
        </tr>
      ))}
    </>
  );
}
