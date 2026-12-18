import { useMemo } from "react";
import { Link, NavLink, useSearchParams } from "react-router";
import { canOperate, useDuplicates, useMergePeople, useOrgChart, useOrphans, usePeople, type Duplicate, type UserRow } from "../api/client";
import { OrgChart } from "../components/OrgChart";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

const TABS = [
  ["all", "Everyone"],
  ["chart", "Org chart"],
  ["leavers", "Leavers"],
  ["orphans", "Accounts with no person"],
  ["duplicates", "Possible duplicates"],
] as const;

export function PeoplePage({ user }: { user: UserRow }) {
  const [params, setParams] = useSearchParams();
  const tab = params.get("tab") ?? "all";
  const department = params.get("department");
  const admin = canOperate(user);
  return (
    <>
      <div className="page-head">
        <div>
          <h1>People</h1>
          <p className="subtitle">
            One person per human in the people source, with their accounts everywhere else matched by email, and who each reports to.
          </p>
        </div>
      </div>
      <nav className="tabs" aria-label="Sections">
        {TABS.map(([key, label]) => (
          <NavLink key={key} to={`/people?tab=${key}`} className={key === tab ? "active" : ""}>{label}</NavLink>
        ))}
      </nav>
      {tab === "orphans" && <Orphans />}
      {tab === "chart" && <Chart admin={admin} />}
      {tab === "duplicates" && <Duplicates admin={admin} />}
      {(tab === "all" || tab === "leavers") && (
        <PeopleTable
          status={tab === "leavers" ? "deprovisioned" : null}
          department={department}
          onDepartment={(d) => {
            const next = new URLSearchParams(params);
            if (d) next.set("department", d); else next.delete("department");
            setParams(next);
          }}
        />
      )}
    </>
  );
}

function PeopleTable({ status, department, onDepartment }: { status: string | null; department: string | null; onDepartment: (d: string | null) => void }) {
  const all = usePeople(status);
  const q = usePeople(status, department);
  const departments = useMemo(() => {
    const set = new Set<string>();
    for (const p of all.data ?? []) if (p.department) set.add(p.department);
    return [...set].sort((a, b) => a.localeCompare(b));
  }, [all.data]);
  if (q.isPending) return <Loading what="people" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <>
      {departments.length > 0 && (
        <div className="toolbar">
          <label className="inline">
            Department{" "}
            <select value={department ?? ""} onChange={(e) => onDepartment(e.target.value || null)}>
              <option value="">All</option>
              {departments.map((d) => <option key={d} value={d}>{d}</option>)}
            </select>
          </label>
          <span className="count">{q.data.length} people</span>
        </div>
      )}
      <TableWrap>
        <thead>
          <tr><th>Person</th><th>Title</th><th>Reports to</th><th>Status</th><th className="num">Accounts</th><th className="num">Elsewhere</th><th className="when">Since</th></tr>
        </thead>
        <tbody>
          {q.data.length === 0 && (
            <EmptyRow cols={7}>
              {status === "deprovisioned"
                ? <>Nobody has left. A person counts as a leaver when their people-source account is gone; what they still hold is then tracked under <Link to="/workflows/leavers">Leavers</Link>.</>
                : <>No people yet. Mark a system as the people source under <Link to="/admin">Admin</Link> and sync it.</>}
            </EmptyRow>
          )}
          {q.data.map((p) => (
            <tr key={p.id}>
              <td>
                <Link to={`/people/${p.id}`}>{p.display_name}</Link>
                {p.primary_email && <div className="muted small">{p.primary_email}</div>}
              </td>
              <td className="muted">
                {p.title ?? ""}
                {p.department && <div className="small">{p.department}</div>}
              </td>
              <td>{p.manager ? <Link to={`/people/${p.manager.id}`}>{p.manager.display_name}</Link> : <span className="muted">—</span>}</td>
              <td><StatusPill status={p.status} /></td>
              <td className="num">{p.accounts}{p.privileged_accounts > 0 && <span className="muted small" title="Privileged accounts"> ({p.privileged_accounts} privileged)</span>}</td>
              <td className={`num ${p.status === "deprovisioned" && p.other_accounts ? "attention" : ""}`}>{p.other_accounts}</td>
              <td className="when"><TimeAgo at={p.since} /></td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
    </>
  );
}

function Chart({ admin }: { admin: boolean }) {
  const q = useOrgChart();
  if (q.isPending) return <Loading what="org chart" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <>
      <p className="muted" style={{ marginBottom: "1rem" }}>
        Reporting lines come from the people source's manager field, or are set on a person's page. They decide who approves and reviews access.
      </p>
      <OrgChart nodes={q.data.nodes} admin={admin} />
    </>
  );
}

function Duplicates({ admin }: { admin: boolean }) {
  const q = useDuplicates();
  const merge = useMergePeople();
  if (q.isPending) return <Loading what="duplicates" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const reason = (d: Duplicate) => (d.reason === "email" ? "Same email apart from a + tag" : "Same name");
  return (
    <>
      <p className="muted" style={{ marginBottom: "0.75rem" }}>
        Two people who look like one human: the same name, or the same email apart from a plus tag the system's privileged-account rule does not know. Merging keeps one person and moves the other's accounts, reports and console login to them. If the second account is a privileged one, mark it so on the account page instead: it then joins the person and is treated as privileged.
      </p>
      <TableWrap>
        <thead>
          <tr><th>Person</th><th>Person</th><th>Why</th>{admin && <th></th>}</tr>
        </thead>
        <tbody>
          {q.data.length === 0 && <EmptyRow cols={admin ? 4 : 3}>No likely duplicates.</EmptyRow>}
          {q.data.map((d) => (
            <tr key={`${d.a.id}-${d.b.id}`}>
              <td><Link to={`/people/${d.a.id}`}>{d.a.display_name}</Link><div className="muted small">{d.a.primary_email ?? ""}</div></td>
              <td><Link to={`/people/${d.b.id}`}>{d.b.display_name}</Link><div className="muted small">{d.b.primary_email ?? ""}</div></td>
              <td className="muted">{reason(d)}</td>
              {admin && (
                <td className="num actions-inline">
                  <button className="quiet" disabled={merge.isPending} onClick={() => merge.mutate({ duplicate: d.b.id, into: d.a.id })}>Keep {d.a.display_name}</button>
                  <button className="quiet" disabled={merge.isPending} onClick={() => merge.mutate({ duplicate: d.a.id, into: d.b.id })}>Keep {d.b.display_name}</button>
                </td>
              )}
            </tr>
          ))}
        </tbody>
      </TableWrap>
      {merge.isError && <div className="notice bad" style={{ marginTop: "0.75rem" }}>{merge.error.message}</div>}
    </>
  );
}

function Orphans() {
  const q = useOrphans();
  if (q.isPending) return <Loading what="accounts" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <>
      <p className="muted" style={{ marginBottom: "0.75rem" }}>
        Accounts nobody is matched to: service accounts that need an owner, people missing from the source, or emails that differ between systems. Link them from the account page.
      </p>
      <TableWrap>
        <thead>
          <tr><th>Account</th><th>System</th><th>Email or login</th><th>Kind</th><th className="num">Grants</th><th className="when">Since</th></tr>
        </thead>
        <tbody>
          {q.data.length === 0 && <EmptyRow cols={6}>Every account belongs to someone.</EmptyRow>}
          {q.data.map((a) => {
            const attrs = (a.attrs ?? {}) as Record<string, unknown>;
            const text = (k: string) => (typeof attrs[k] === "string" ? (attrs[k] as string) : "");
            return (
              <tr key={a.id}>
                <td><Link to={`/accounts/${a.id}`}>{a.display_name}</Link></td>
                <td><Link to={`/systems/${a.system.slug}`}>{a.system.name}</Link></td>
                <td className="muted">{text("primary_email") || text("login") || a.external_id}</td>
                <td className="muted">{text("account_type") || "—"}</td>
                <td className="num">{a.grants}</td>
                <td className="when"><TimeAgo at={a.since} /></td>
              </tr>
            );
          })}
        </tbody>
      </TableWrap>
    </>
  );
}
