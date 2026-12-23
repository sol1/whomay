import { useState } from "react";
import { Link, useNavigate, useParams } from "react-router";
import { canOperate, useMergePeople, usePerson, useSetManager, type PersonDetail, type UserRow } from "../api/client";
import { PersonPicker } from "../components/PersonPicker";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo, absolute } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";
import { LayerPill } from "./AppPage";
import { targetsText } from "./Resource";

/** The human-readable handle of an account: email, else login. */
export function identifier(attrs: unknown): string {
  const a = (attrs ?? {}) as Record<string, unknown>;
  const str = (k: string) => (typeof a[k] === "string" && (a[k] as string).trim() ? (a[k] as string) : "");
  return str("primary_email") || str("login") || "—";
}

export function PersonPage({ user }: { user: UserRow }) {
  const { id = "" } = useParams();
  const q = usePerson(id);
  if (q.isPending) return <Loading what="person" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const { person, accounts, apps, reach, lines, merged_into, owns, leaver_case } = q.data;
  const admin = canOperate(user);
  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs"><Link to="/people">People</Link><span>{person.display_name}</span></div>
          <h1>{person.display_name}</h1>
          <p className="subtitle">
            <StatusPill status={person.status} />{" "}
            {person.title && <b>{person.title}</b>}
            {person.title && person.department && ", "}
            {person.department && <>{person.department}</>}
            {(person.title || person.department) && ". "}
            {person.primary_email && <b>{person.primary_email}</b>}
            {person.source_system
              ? <> From <Link to={`/sources/${person.source_system.slug}`}>{person.source_system.name}</Link>, known since <TimeAgo at={person.since} />.</>
              : <> Not from a people source.</>}
          </p>
          {merged_into && (
            <div className="notice" style={{ marginTop: "0.75rem" }}>
              This person was merged into <Link to={`/people/${merged_into.id}`}>{merged_into.display_name}</Link>. Everything they had is there now.
            </div>
          )}
          {leaver_case && leaver_case.status === "open" && (
            <div className="notice bad" style={{ marginTop: "0.75rem" }}>
              {leaver_case.left_at
                ? "This person has left but still holds"
                : `This person is leaving${leaver_case.effective_at ? ` on ${leaver_case.effective_at}` : ""} and holds`}{" "}
              {leaver_case.open + leaver_case.waiting} of {leaver_case.items} things whomay knows about.{" "}
              <Link to={`/workflows/cases/${leaver_case.id}`}>Open the leaver case</Link>.
            </div>
          )}
          {leaver_case && leaver_case.status === "closed" && (
            <div className="notice" style={{ marginTop: "0.75rem" }}>
              Left; the <Link to={`/workflows/cases/${leaver_case.id}`}>leaver case</Link> is closed{leaver_case.kept > 0 && <>, with {leaver_case.kept} {leaver_case.kept === 1 ? "thing" : "things"} kept on purpose</>}.
            </div>
          )}
          {canOperate(user) && person.status === "active" && !(leaver_case && leaver_case.status === "open") && (
            <p className="muted small" style={{ marginTop: "0.75rem" }}>
              Leaving? <Link to={`/workflows/leavers?person=${person.id}`}>Open a leaver case</Link> with their last day.
            </p>
          )}
          <dl className="facts">
            {person.starts_at && <><dt>{person.starts_at > new Date().toISOString().slice(0, 10) ? "Starts on" : "Started"}</dt><dd>{person.starts_at}</dd></>}
            {person.employee_type && <><dt>Employee type</dt><dd>{person.employee_type}</dd></>}
            {person.employee_id && <><dt>Employee id</dt><dd>{person.employee_id}</dd></>}
            {person.location && <><dt>Location</dt><dd>{person.location}</dd></>}
          </dl>
        </div>
      </div>

      {!merged_into && <ReportingLine detail={q.data} admin={admin} />}

      <h2>Accounts</h2>
      <p>
        Every account matched to this person. Open one to see what it may do.
        {person.privileged_accounts > 0 && <> <b>{person.privileged_accounts === 1 ? "One is a privileged account" : `${person.privileged_accounts} are privileged accounts`}</b>, reviewed and requested on their own terms.</>}
      </p>
      <TableWrap>
        <thead>
          <tr><th>Source</th><th>Account</th><th>Kind</th><th>Email or login</th><th className="num">Grants</th><th className="when">Since</th></tr>
        </thead>
        <tbody>
          {accounts.length === 0 && <EmptyRow cols={6}>No current accounts.</EmptyRow>}
          {accounts.map((a) => (
            <tr key={a.id}>
              <td><Link to={`/sources/${a.system.slug}`}>{a.system.name}</Link></td>
              <td><Link to={`/accounts/${a.id}`}>{a.display_name}</Link></td>
              <td>{a.classification === "privileged" ? <span className="pill warn">Privileged</span> : a.classification === "service" ? <span className="pill">Service</span> : <span className="muted">Regular</span>}</td>
              <td className="muted">{identifier(a.attrs)}</td>
              <td className="num">{a.grants}</td>
              <td className="when"><TimeAgo at={a.since} /></td>
            </tr>
          ))}
        </tbody>
      </TableWrap>

      <h2>Apps</h2>
      <p>What this person holds, as the organisation names it. An app reaches them through the backings shown; <Link to="/apps">Apps</Link> says what backs each.</p>
      <TableWrap>
        <thead>
          <tr><th>App</th><th>Layer</th><th>Through</th></tr>
        </thead>
        <tbody>
          {apps.length === 0 && <EmptyRow cols={3}>No app defined yet reaches this person's accounts.</EmptyRow>}
          {apps.map((a) => (
            <tr key={a.id}>
              <td><Link to={`/apps/${a.slug}`}>{a.name}</Link></td>
              <td><LayerPill layers={[...(a.login ? ["login" as const] : []), ...(a.connect ? ["connect" as const] : [])]} /></td>
              <td className="muted">{a.via.join(", ")}</td>
            </tr>
          ))}
        </tbody>
      </TableWrap>

      {reach.length > 0 && (
        <>
          <h2>Can reach</h2>
          <p>Network controls this person may open now: where their traffic is let through, whether or not an account waits behind it.</p>
          <TableWrap>
            <thead>
              <tr><th>Control</th><th>Opens</th><th>Target</th><th>Through</th></tr>
            </thead>
            <tbody>
              {reach.map((r) => (
                <tr key={`${r.resource_id}-${r.entitlement}-${r.account_id}`}>
                  <td><Link to={`/sources/${r.source.slug}`}>{r.source.name}</Link></td>
                  <td><Link to={`/resources/${r.resource_id}`}>{r.resource_name}</Link> <span className="muted">({r.resource_type})</span></td>
                  <td className="muted">{targetsText(r.url, r.targets)}</td>
                  <td className="muted">{r.entitlement}{r.provenance !== "direct" && <>, {r.provenance.replace("_", " ")}</>}, as <Link to={`/accounts/${r.account_id}`}>{r.account_name}</Link></td>
                </tr>
              ))}
            </tbody>
          </TableWrap>
        </>
      )}

      {owns.length > 0 && (
        <>
          <h2>Owns</h2>
          <p>What this person answers for. Owners approve requests and review who holds access to what they own.</p>
          <TableWrap>
            <thead><tr><th>What</th><th>Kind</th><th>Source</th><th>How</th></tr></thead>
            <tbody>
              {owns.map((o) => (
                <tr key={`${o.kind}-${o.id}`}>
                  <td>
                    {o.kind === "system" ? <Link to={`/sources/${o.system.slug}`}>{o.display_name}</Link>
                      : o.kind === "resource" ? <Link to={`/resources/${o.id}`}>{o.display_name}</Link>
                      : o.display_name}
                  </td>
                  <td className="muted">{o.kind === "system" ? "Whole source (default)" : o.kind === "resource" ? o.detail : `Entitlement on ${o.detail}`}</td>
                  <td>{o.kind === "system" ? <span className="muted">—</span> : <Link to={`/sources/${o.system.slug}`}>{o.system.name}</Link>}</td>
                  <td className="muted">{o.source === "connector" ? "The source says so" : "Set in whomay"}</td>
                </tr>
              ))}
            </tbody>
          </TableWrap>
        </>
      )}

      {lines.length > 0 && (
        <>
          <h2>Reporting history</h2>
          <p>Every manager this person has had, as whomay recorded it.</p>
          <TableWrap>
            <thead><tr><th>Reported to</th><th>Source</th><th className="when">From</th><th className="when">Until</th></tr></thead>
            <tbody>
              {lines.map((l, i) => (
                <tr key={i}>
                  <td>{l.manager ? <Link to={`/people/${l.manager.id}`}>{l.manager.display_name}</Link> : <span className="muted">Nobody</span>}</td>
                  <td className="muted">{l.source === "manual" ? "Set in whomay" : "People source"}</td>
                  <td className="when" title={absolute(l.from)}><TimeAgo at={l.from} /></td>
                  <td className="when">{l.until ? <span title={absolute(l.until)}><TimeAgo at={l.until} /></span> : <span className="muted">now</span>}</td>
                </tr>
              ))}
            </tbody>
          </TableWrap>
        </>
      )}

      {admin && !merged_into && <Merge detail={q.data} />}
    </>
  );
}

function ReportingLine({ detail, admin }: { detail: PersonDetail; admin: boolean }) {
  const { person, chain, reports } = detail;
  const set = useSetManager(person.id);
  const [picking, setPicking] = useState(false);
  return (
    <section className="reporting">
      <h2>Reporting line</h2>
      <div className="line-row">
        <div>
          {chain.length === 0 ? (
            <p>
              Reports to <b>nobody</b>.
              {person.manager_source === "manual" && <span className="muted"> Set in whomay.</span>}
              {!person.manager_source && <span className="muted"> The people source names no manager.</span>}
            </p>
          ) : (
            <p className="chain">
              Reports to{" "}
              {chain.map((m, i) => (
                <span key={m.id}>
                  {i > 0 && <span className="muted"> who reports to </span>}
                  <Link to={`/people/${m.id}`}>{m.display_name}</Link>
                  {m.title && <span className="muted"> ({m.title})</span>}
                </span>
              ))}
              {person.manager_source === "manual" && <span className="muted">. Set in whomay, not by the people source.</span>}
            </p>
          )}
          {admin && (
            <div className="actions-inline" style={{ marginTop: "0.5rem" }}>
              <button className="quiet" onClick={() => setPicking((p) => !p)}>{chain.length ? "Change manager" : "Set manager"}</button>
              {chain.length > 0 && <button className="quiet" onClick={() => set.mutate({ manager_id: null, mode: "manual" })}>Reports to nobody</button>}
              {person.manager_source === "manual" && (
                <button className="quiet" onClick={() => set.mutate({ manager_id: null, mode: "source" })}>Let the people source decide</button>
              )}
            </div>
          )}
          {picking && (
            <PersonPicker exclude={[person.id]} onPick={(id) => { set.mutate({ manager_id: id, mode: "manual" }); setPicking(false); }} />
          )}
          {set.isError && <div className="notice bad" style={{ marginTop: "0.5rem" }}>{set.error.message}</div>}
        </div>
      </div>
      <h3 style={{ marginTop: "1.25rem" }}>Direct reports</h3>
      {reports.length === 0 ? (
        <p className="muted">Nobody reports to {person.display_name}.</p>
      ) : (
        <ul className="org-loose">
          {reports.map((r) => (
            <li key={r.id}>
              <Link to={`/people/${r.id}`}>{r.display_name}</Link>
              {r.title && <span className="muted"> {r.title}</span>}
              {r.status !== "active" && <> <StatusPill status={r.status} /></>}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function Merge({ detail }: { detail: PersonDetail }) {
  const { person } = detail;
  const merge = useMergePeople();
  const navigate = useNavigate();
  const [picking, setPicking] = useState(false);
  return (
    <section>
      <h2>Merge</h2>
      <p>
        If {person.display_name} and another person are the same human, fold this one into the other. Their accounts, reports and console login move across, and this record closes.
      </p>
      <div className="actions-inline" style={{ marginTop: "0.5rem" }}>
        <button className="quiet" onClick={() => setPicking((p) => !p)}>Merge into another person</button>
      </div>
      {picking && (
        <PersonPicker
          exclude={[person.id]}
          placeholder="Who stays? Type their name or email"
          onPick={(into) => {
            merge.mutate({ duplicate: person.id, into }, { onSuccess: () => void navigate(`/people/${into}`) });
            setPicking(false);
          }}
        />
      )}
      {merge.isError && <div className="notice bad" style={{ marginTop: "0.5rem" }}>{merge.error.message}</div>}
    </section>
  );
}
