import { Link, useParams } from "react-router";
import { canOperate, useCancelRequest, useFulfilRequest, useRequest, type UserRow } from "../api/client";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo, absolute } from "../components/TimeAgo";
import { ErrorNotice, Loading, TableWrap } from "../components/Table";
import { Classification, Decide, what } from "./Requests";

export function RequestPage({ user }: { user: UserRow }) {
  const { id = "" } = useParams();
  const q = useRequest(id);
  const fulfil = useFulfilRequest(id);
  const cancel = useCancelRequest(id);
  if (q.isPending) return <Loading what="request" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const r = q.data;
  const admin = canOperate(user);
  const mine = r.approvals.some((a) => a.decision === "pending" && ((a.approver && a.approver.id === user.identity_id) || (!a.approver && admin)));
  const canCancel = (r.status === "pending" || r.status === "approved") && (admin || r.requested_by_id === user.id);
  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs"><Link to="/workflows">Workflows</Link><span><Link to="/workflows/requests">Requests</Link></span><span>Request</span></div>
          <h1>{what(r)}</h1>
          <p className="subtitle">
            <StatusPill status={r.status} /> For <Link to={`/people/${r.person.id}`}>{r.person.display_name}</Link>
            {r.account_name && <>, on account <b>{r.account_name}</b> <Classification value={r.account_classification} /></>}
            {!r.account_id && <>, who has <b>no account</b> in {r.system.name} yet</>}.
            {" "}Asked by <b>{r.requested_by}</b> <TimeAgo at={r.created_at} />.
          </p>
          <blockquote className="why">{r.justification}</blockquote>
        </div>
        <div className="actions-inline">
          {canCancel && <button className="quiet" disabled={cancel.isPending} onClick={() => cancel.mutate()}>Withdraw</button>}
        </div>
      </div>

      <h2>Approvals</h2>
      <TableWrap>
        <thead><tr><th>Who</th><th>As</th><th>Decision</th><th className="when">When</th></tr></thead>
        <tbody>
          {r.approvals.map((a) => (
            <tr key={a.id}>
              <td>{a.approver ? <Link to={`/people/${a.approver.id}`}>{a.approver.display_name}</Link> : <span className="muted">Any admin</span>}</td>
              <td className="muted">{a.role === "manager" ? "Manager" : a.role === "owner" ? "Owner" : "Admin"}</td>
              <td>
                <StatusPill status={a.decision} />
                {a.note && <span className="muted small"> “{a.note}”</span>}
                {a.decided_by && <span className="muted small"> by {a.decided_by}</span>}
              </td>
              <td className="when"><TimeAgo at={a.decided_at} /></td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
      {mine && r.status === "pending" && (
        <div style={{ marginTop: "0.75rem" }}><Decide r={r} /></div>
      )}

      <h2>Fulfilment</h2>
      {r.status === "fulfilled" && (
        <p>
          Done <span title={r.fulfilled_at ? absolute(r.fulfilled_at) : undefined}><TimeAgo at={r.fulfilled_at} /></span>
          {r.fulfilment === "connector" ? " by whomay through the connector" : " by hand"}.
          {r.granted ? <> The grant has been <b>seen in a sync</b>.</> : <> Not yet seen in a sync: it shows here after the next one.</>}
        </p>
      )}
      {r.status === "approved" && (
        <>
          <p>
            Approved <TimeAgo at={r.decided_at} />.
            {r.granted && <> A sync already shows the account holding it.</>}
            {!r.granted && (r.provisionable
              ? <> Whomay may grant this through the connector.</>
              : <> Whomay may not make changes in {r.system.name}; grant it there and record it here.</>)}
          </p>
          {r.error && <div className="notice bad" style={{ marginTop: "0.5rem" }}>Last attempt failed: {r.error}</div>}
          {admin && (
            <div className="actions-inline" style={{ marginTop: "0.75rem" }}>
              {r.provisionable && r.account_id && <button disabled={fulfil.isPending} onClick={() => fulfil.mutate(false)}>{fulfil.isPending ? "Granting…" : "Grant now"}</button>}
              <button className="quiet" disabled={fulfil.isPending} onClick={() => fulfil.mutate(true)}>Record as done by hand</button>
            </div>
          )}
          {fulfil.isError && <div className="notice bad" style={{ marginTop: "0.5rem" }}>{fulfil.error.message}</div>}
        </>
      )}
      {r.status === "pending" && <p className="muted">Waiting for approval.</p>}
      {r.status === "denied" && <p className="muted">Denied; nothing to fulfil.</p>}
      {r.status === "cancelled" && <p className="muted">Withdrawn.</p>}
      {cancel.isError && <div className="notice bad">{cancel.error.message}</div>}
    </>
  );
}
