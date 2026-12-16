import { Link, NavLink, useSearchParams } from "react-router";
import { useOrphans, usePeople } from "../api/client";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

const TABS = [
  ["all", "Everyone"],
  ["leavers", "Leavers"],
  ["orphans", "Accounts with no person"],
] as const;

export function PeoplePage() {
  const [params] = useSearchParams();
  const tab = params.get("tab") ?? "all";
  return (
    <>
      <div className="page-head">
        <div>
          <h1>People</h1>
          <p className="subtitle">
            One person per human in the identity source, with their accounts everywhere else matched by email.
          </p>
        </div>
      </div>
      <nav className="tabs" aria-label="Sections">
        {TABS.map(([key, label]) => (
          <NavLink key={key} to={`/people?tab=${key}`} className={key === tab ? "active" : ""}>{label}</NavLink>
        ))}
      </nav>
      {tab === "orphans" ? <Orphans /> : <PeopleTable status={tab === "leavers" ? "deprovisioned" : null} />}
    </>
  );
}

function PeopleTable({ status }: { status: string | null }) {
  const q = usePeople(status);
  if (q.isPending) return <Loading what="people" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <TableWrap>
      <thead>
        <tr><th>Person</th><th>Email</th><th>Status</th><th>Source</th><th className="num">Accounts</th><th className="num">Elsewhere</th><th className="when">Since</th></tr>
      </thead>
      <tbody>
        {q.data.length === 0 && (
          <EmptyRow cols={7}>
            {status === "deprovisioned"
              ? "Nobody has left. A person counts as a leaver when their identity-source account is gone."
              : <>No people yet. Mark a system as the people source under <Link to="/admin">Admin</Link> and sync it.</>}
          </EmptyRow>
        )}
        {q.data.map((p) => (
          <tr key={p.id}>
            <td><Link to={`/people/${p.id}`}>{p.display_name}</Link></td>
            <td className="muted">{p.primary_email ?? "—"}</td>
            <td><StatusPill status={p.status} /></td>
            <td className="muted">{p.source_system ? <Link to={`/systems/${p.source_system.slug}`}>{p.source_system.name}</Link> : "—"}</td>
            <td className="num">{p.accounts}</td>
            <td className={`num ${p.status === "deprovisioned" && p.other_accounts ? "attention" : ""}`}>{p.other_accounts}</td>
            <td className="when"><TimeAgo at={p.since} /></td>
          </tr>
        ))}
      </tbody>
    </TableWrap>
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
