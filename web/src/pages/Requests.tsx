import { useEffect, useMemo, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router";
import {
  canOperate,
  useApproveRequest,
  useAwaiting,
  useCreateRequest,
  usePerson,
  useRequestPreview,
  useRequests,
  useResources,
  useSystems,
  type AccessRequest,
  type UserRow,
} from "../api/client";
import { ForApps } from "../components/AppRefs";
import { PersonPicker } from "../components/PersonPicker";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

export function RequestsPage({ user }: { user: UserRow }) {
  const [params] = useSearchParams();
  const admin = canOperate(user);
  const [all, setAll] = useState(false);
  const [asking, setAsking] = useState(params.has("entitlement"));
  return (
    <>
      <div className="tab-head">
        <p className="lede">
          Ask for access, for yourself or your reports. The person's manager and the owners of what is asked for approve; then it is granted, by whomay where it may, or by hand.
        </p>
        <div>
          <button onClick={() => setAsking((a) => !a)}>Ask for access</button>
        </div>
      </div>
      {asking && <NewRequest user={user} onDone={() => setAsking(false)} initialEntitlement={params.get("entitlement")} />}
      <Awaiting />
      <section>
        <h2>{all ? "Every request" : "Your requests"}</h2>
        {admin && (
          <label className="inline check" style={{ marginBottom: "0.75rem" }}>
            <input type="checkbox" checked={all} onChange={(e) => setAll(e.target.checked)} /> Show everyone's
          </label>
        )}
        <RequestTable all={all} />
      </section>
    </>
  );
}

export function what(r: AccessRequest) {
  const e = r.entitlement;
  return (
    <>
      {e.purpose === "assignment" ? "Membership of " : <>{e.display_name} on </>}
      <Link to={`/resources/${e.resource.id}`}>{e.resource.display_name}</Link>
      <span className="muted"> in {r.system.name}</span>
      <ForApps apps={r.apps} />
    </>
  );
}

export function Classification({ value }: { value: string | null | undefined }) {
  if (!value || value === "regular") return null;
  return <span className={`pill ${value === "privileged" ? "warn" : ""}`}>{value === "privileged" ? "Privileged" : "Service"}</span>;
}

function Awaiting() {
  const q = useAwaiting();
  if (q.isPending || q.isError || q.data.length === 0) return null;
  return (
    <section>
      <h2>Waiting on you</h2>
      <TableWrap>
        <tbody>
          {q.data.map((r) => (
            <tr key={r.id}>
              <td>
                <Link to={`/people/${r.person.id}`}>{r.person.display_name}</Link> asks for {what(r)}
                {r.account_classification === "privileged" && <> <Classification value="privileged" /></>}
                <div className="muted small">“{r.justification}” by {r.requested_by}, <TimeAgo at={r.created_at} /></div>
              </td>
              <td className="num"><Decide r={r} /></td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
    </section>
  );
}

export function Decide({ r }: { r: AccessRequest }) {
  const approve = useApproveRequest(r.id);
  const [note, setNote] = useState<string | null>(null);
  if (note !== null) {
    return (
      <form className="actions-inline" onSubmit={(e) => { e.preventDefault(); approve.mutate({ approve: false, note }); }}>
        <input type="text" value={note} onChange={(e) => setNote(e.target.value)} placeholder="Why (optional)" autoFocus />
        <button type="submit" disabled={approve.isPending}>Deny</button>
        <button type="button" className="quiet" onClick={() => setNote(null)}>Back</button>
      </form>
    );
  }
  return (
    <span className="actions-inline">
      <button className="quiet" disabled={approve.isPending} onClick={() => approve.mutate({ approve: true })}>Approve</button>
      <button className="quiet danger" disabled={approve.isPending} onClick={() => setNote("")}>Deny</button>
      {approve.isError && <span className="attention small">{approve.error.message}</span>}
    </span>
  );
}

function RequestTable({ all }: { all: boolean }) {
  const q = useRequests(all);
  if (q.isPending) return <Loading what="requests" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <TableWrap>
      <thead>
        <tr><th>For</th><th>What</th><th>Status</th><th>Approvals</th><th className="when">Asked</th></tr>
      </thead>
      <tbody>
        {q.data.length === 0 && <EmptyRow cols={5}>No requests{all ? "" : " of yours"} yet.</EmptyRow>}
        {q.data.map((r) => (
          <tr key={r.id}>
            <td>
              <Link to={`/people/${r.person.id}`}>{r.person.display_name}</Link>
              {r.account_classification === "privileged" && <> <Classification value="privileged" /></>}
            </td>
            <td><Link to={`/workflows/requests/${r.id}`}>{what(r)}</Link></td>
            <td><StatusPill status={r.status} />{r.status === "fulfilled" && r.granted && <span className="muted small"> seen in sync</span>}</td>
            <td className="muted small">
              {r.approvals.filter((a) => a.decision === "approved").length} of {r.approvals.length} approved
              {r.approvals.some((a) => a.decision === "denied") && ", one denied"}
            </td>
            <td className="when"><TimeAgo at={r.created_at} /></td>
          </tr>
        ))}
      </tbody>
    </TableWrap>
  );
}

function NewRequest({ user, onDone, initialEntitlement }: { user: UserRow; onDone: () => void; initialEntitlement: string | null }) {
  const navigate = useNavigate();
  const [personId, setPersonId] = useState<string | null>(user.identity_id ?? null);
  const [picking, setPicking] = useState(!user.identity_id);
  const person = usePerson(personId ?? "");
  const systems = useSystems();
  const [systemSlug, setSystemSlug] = useState("");
  const [filter, setFilter] = useState("");
  const resources = useResources(systemSlug, null);
  const [resourceId, setResourceId] = useState<string | null>(null);
  const [entitlementId, setEntitlementId] = useState<string | null>(initialEntitlement);
  const [accountId, setAccountId] = useState<string | null>(null);
  const [why, setWhy] = useState("");
  const create = useCreateRequest();
  const preview = useRequestPreview(personId, entitlementId);

  // Resources of the chosen system that match the filter; entitlements of
  // the chosen resource come from the resource page's data.
  const shown = useMemo(() => {
    const list = (resources.data ?? []).filter((r) => r.entitlements > 0);
    const f = filter.trim().toLowerCase();
    return (f ? list.filter((r) => r.display_name.toLowerCase().includes(f)) : list).slice(0, 12);
  }, [resources.data, filter]);

  useEffect(() => {
    if (preview.data && preview.data.accounts.length > 0 && !accountId) setAccountId(preview.data.accounts[0].id);
  }, [preview.data, accountId]);

  return (
    <form
      className="form panel"
      onSubmit={(e) => {
        e.preventDefault();
        if (!entitlementId) return;
        create.mutate(
          { identity_id: personId, account_id: accountId, entitlement_id: entitlementId, justification: why },
          { onSuccess: (r) => { onDone(); void navigate(`/workflows/requests/${r.id}`); } },
        );
      }}
    >
      <h3>Ask for access</h3>
      <div>
        <span className="label">For</span>{" "}
        {personId && person.data ? <Link to={`/people/${personId}`}>{person.data.person.display_name}</Link> : <span className="muted">nobody chosen</span>}{" "}
        <button type="button" className="quiet" onClick={() => setPicking((p) => !p)}>{personId ? "Someone else" : "Choose a person"}</button>
        {picking && <PersonPicker onPick={(id) => { setPersonId(id); setPicking(false); setAccountId(null); }} />}
        {!canOperate(user) && <div className="hint">Yourself or one of your reports.</div>}
      </div>
      {!initialEntitlement && (
        <>
          <label>
            Source
            <select value={systemSlug} onChange={(e) => { setSystemSlug(e.target.value); setResourceId(null); setEntitlementId(null); }}>
              <option value="">Choose a source</option>
              {(systems.data ?? []).map((s) => <option key={s.slug} value={s.slug}>{s.name}</option>)}
            </select>
          </label>
          {systemSlug && (
            <label>
              Resource
              <input type="search" placeholder="Type part of a group, app or role name" value={filter} onChange={(e) => setFilter(e.target.value)} />
              <ul className="choices">
                {shown.map((r) => (
                  <li key={r.id}>
                    <button type="button" className={`quiet ${r.id === resourceId ? "selected" : ""}`} onClick={() => { setResourceId(r.id); setEntitlementId(null); }}>{r.display_name}</button>{" "}
                    <span className="muted">{r.resource_type_name}</span>
                  </li>
                ))}
                {resources.data && shown.length === 0 && <li className="muted">Nothing matches.</li>}
              </ul>
            </label>
          )}
          {resourceId && <EntitlementChoice resourceId={resourceId} value={entitlementId} onChange={setEntitlementId} />}
        </>
      )}
      {initialEntitlement && <p className="muted">Asking for the entitlement chosen on the resource page.</p>}
      {preview.data && preview.data.accounts.length > 1 && (
        <label>
          Which account
          <select value={accountId ?? ""} onChange={(e) => setAccountId(e.target.value || null)}>
            {preview.data.accounts.map((a) => (
              <option key={a.id} value={a.id}>{a.display_name}{a.classification && a.classification !== "regular" ? ` (${a.classification})` : ""}</option>
            ))}
          </select>
          <span className="hint">Privileged access belongs on the privileged account.</span>
        </label>
      )}
      {preview.data && preview.data.accounts.length === 0 && (
        <div className="notice warn">This person has no account in that source yet. The request can still be made; it has to be fulfilled by hand.</div>
      )}
      <label>
        Why
        <textarea value={why} onChange={(e) => setWhy(e.target.value)} rows={2} required placeholder="What they need it for" />
      </label>
      {preview.data && (
        <p className="muted small">
          {preview.data.approvers.length === 0
            ? "Nobody is set to approve this (no manager, no owner), so admins will decide."
            : <>Approval needed from {preview.data.approvers.map((a, i) => <span key={a.person.id}>{i > 0 && ", "}{a.person.display_name} <span className="muted">({a.role})</span></span>)}.</>}
        </p>
      )}
      {create.isError && <div className="notice bad">{create.error.message}</div>}
      <div className="actions">
        <button type="submit" disabled={!entitlementId || !personId || create.isPending}>Send request</button>
        <button type="button" className="quiet" onClick={onDone}>Cancel</button>
      </div>
    </form>
  );
}

function EntitlementChoice({ resourceId, value, onChange }: { resourceId: string; value: string | null; onChange: (id: string) => void }) {
  const [entitlements, setEntitlements] = useState<{ id: string; display_name: string; purpose: string }[] | null>(null);
  useEffect(() => {
    let live = true;
    setEntitlements(null);
    void fetch(`/api/v1/resources/${resourceId}`)
      .then((r) => r.json())
      .then((d: { entitlements: { entitlement: { id: string; display_name: string; purpose: string } }[] }) => {
        if (!live) return;
        const list = d.entitlements.map((e) => e.entitlement);
        setEntitlements(list);
        if (list.length === 1) onChange(list[0].id);
      });
    return () => { live = false; };
  }, [resourceId, onChange]);
  if (!entitlements) return <div className="muted">Loading entitlements…</div>;
  return (
    <label>
      Entitlement
      <select value={value ?? ""} onChange={(e) => onChange(e.target.value)} required>
        <option value="">Choose</option>
        {entitlements.map((e) => <option key={e.id} value={e.id}>{e.display_name}{e.purpose === "assignment" ? " (membership)" : ""}</option>)}
      </select>
    </label>
  );
}
