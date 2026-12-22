import { Link, NavLink, useParams, useSearchParams } from "react-router";
import {
  canOperate,
  useAccounts,
  useGrants,
  useResources,
  useStartSync,
  useSyncRuns,
  useSystems,
  type SyncRunRow,
  type UserRow,
} from "../api/client";
import { Owners } from "../components/Owners";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo, absolute } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

const TABS = ["accounts", "resources", "grants", "syncs"] as const;
type Tab = (typeof TABS)[number];

export function SystemPage({ user }: { user: UserRow }) {
  const { slug = "" } = useParams();
  const [params] = useSearchParams();
  const tab = (TABS as readonly string[]).includes(params.get("tab") ?? "")
    ? (params.get("tab") as Tab)
    : "accounts";
  const systems = useSystems();
  const system = systems.data?.find((s) => s.slug === slug);
  const start = useStartSync(slug);

  if (systems.isPending) return <Loading what="source" />;
  if (systems.isError) return <ErrorNotice error={systems.error} />;
  if (!system) {
    return <div className="empty">There is no source called <b>{slug}</b>. <Link to="/admin?tab=sources">Back to sources</Link>.</div>;
  }
  const running = system.last_sync?.status === "running" || start.isPending;

  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs"><Link to="/admin?tab=sources">Sources</Link><span>{system.name}</span></div>
          <h1>{system.name}</h1>
          <p className="subtitle">
            {system.connector ? <>Observed by <b>{system.connector}</b>. </> : "No connector configured. "}
            {system.accounts.toLocaleString()} accounts, {system.grants.toLocaleString()} current grants.
          </p>
          <Owners kind="system" id={system.id} admin={canOperate(user)} />
        </div>
        <div>
          <StatusPill status={system.last_sync?.status} />{" "}
          {system.last_sync && <TimeAgo at={system.last_sync.finished_at ?? system.last_sync.started_at} />}{" "}
          <button disabled={running} onClick={() => start.mutate()} style={{ marginLeft: "0.75rem" }}>
            {running ? "Syncing…" : "Sync now"}
          </button>
          {start.isError && <div className="notice bad" style={{ marginTop: "0.5rem" }}>{String(start.error.message)}</div>}
        </div>
      </div>

      <nav className="tabs" aria-label="Sections">
        {TABS.map((t) => (
          <NavLink key={t} to={`/sources/${slug}?tab=${t}`} className={t === tab ? "active" : ""}>
            {t[0].toUpperCase() + t.slice(1)}
          </NavLink>
        ))}
      </nav>

      {tab === "accounts" && <Accounts slug={slug} />}
      {tab === "resources" && <Resources slug={slug} />}
      {tab === "grants" && <Grants slug={slug} />}
      {tab === "syncs" && <Syncs slug={slug} />}
    </>
  );
}

function Accounts({ slug }: { slug: string }) {
  const q = useAccounts(slug);
  if (q.isPending) return <Loading what="accounts" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <TableWrap>
      <thead>
        <tr><th>Account</th><th>Login</th><th>Email</th><th>Status</th><th>Person</th><th>Since</th></tr>
      </thead>
      <tbody>
        {q.data.length === 0 && <EmptyRow cols={6}>No accounts observed yet. Run a sync.</EmptyRow>}
        {q.data.map((a) => {
          const attrs = (a.attrs ?? {}) as Record<string, unknown>;
          const text = (k: string) => (typeof attrs[k] === "string" ? (attrs[k] as string) : "");
          return (
            <tr key={a.id}>
              <td><Link to={`/accounts/${a.id}`}>{a.display_name}</Link></td>
              <td className="muted">{text("login") || "—"}</td>
              <td className="muted">{text("primary_email") || "—"}</td>
              <td>{text("status") ? <StatusPill status={text("status")} /> : "—"}</td>
              <td className="muted">{a.identity_id ? "Known" : "Not yet matched"}</td>
              <td><TimeAgo at={a.since} /></td>
            </tr>
          );
        })}
      </tbody>
    </TableWrap>
  );
}

function Resources({ slug }: { slug: string }) {
  const [params, setParams] = useSearchParams();
  const type = params.get("type");
  const all = useResources(slug, null);
  const q = useResources(slug, type);
  const types = [...new Set(all.data?.map((r) => r.resource_type) ?? [])].sort();
  if (q.isPending) return <Loading what="resources" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <>
      <div className="toolbar">
        <label>
          Type{" "}
          <select
            value={type ?? ""}
            onChange={(e) => {
              const next = new URLSearchParams(params);
              if (e.target.value) next.set("type", e.target.value); else next.delete("type");
              setParams(next);
            }}
          >
            <option value="">All types</option>
            {types.map((t) => <option key={t} value={t}>{t}</option>)}
          </select>
        </label>
        <span className="count">{q.data.length.toLocaleString()} resources</span>
      </div>
      <TableWrap>
        <thead>
          <tr><th>Resource</th><th>Type</th><th>Identifier</th><th className="num">Entitlements</th><th>Since</th></tr>
        </thead>
        <tbody>
          {q.data.length === 0 && <EmptyRow cols={5}>No resources of this type.</EmptyRow>}
          {q.data.map((r) => (
            <tr key={r.id}>
              <td><Link to={`/resources/${r.id}`}>{r.display_name}</Link></td>
              <td>{r.resource_type_name}</td>
              <td className="muted">{r.external_id}</td>
              <td className="num">{r.entitlements}</td>
              <td><TimeAgo at={r.since} /></td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
    </>
  );
}

function Grants({ slug }: { slug: string }) {
  const q = useGrants(slug);
  if (q.isPending) return <Loading what="grants" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <>
      <div className="toolbar"><span className="count">Newest {q.data.length.toLocaleString()} current grants</span></div>
      <TableWrap>
        <thead>
          <tr><th>Who</th><th>Holds</th><th>On</th><th>Since</th></tr>
        </thead>
        <tbody>
          {q.data.length === 0 && <EmptyRow cols={4}>No grants observed yet. Run a sync.</EmptyRow>}
          {q.data.map((g) => (
            <tr key={g.id}>
              <td>
                {g.principal.kind === "account"
                  ? <Link to={`/accounts/${g.principal.id}`}>{g.principal.display_name}</Link>
                  : <span className="pill">{g.principal.display_name}</span>}
              </td>
              <td>{g.entitlement.display_name}</td>
              <td>
                <Link to={`/resources/${g.entitlement.resource.id}`}>{g.entitlement.resource.display_name}</Link>{" "}
                <span className="muted">({g.entitlement.resource.resource_type})</span>
              </td>
              <td><TimeAgo at={g.since} /></td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
    </>
  );
}

function Syncs({ slug }: { slug: string }) {
  const q = useSyncRuns(slug);
  if (q.isPending) return <Loading what="sync runs" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <TableWrap>
      <thead>
        <tr><th>Started</th><th>Status</th><th>Result</th></tr>
      </thead>
      <tbody>
        {q.data.length === 0 && <EmptyRow cols={3}>This source has never been synced.</EmptyRow>}
        {q.data.map((r) => (
          <tr key={r.id}>
            <td title={absolute(r.started_at)}><TimeAgo at={r.started_at} /></td>
            <td><StatusPill status={r.status} /></td>
            <td>{r.error ? <span style={{ color: "var(--bad)" }}>{r.error}</span> : summarise(r)}</td>
          </tr>
        ))}
      </tbody>
    </TableWrap>
  );
}

function summarise(r: SyncRunRow): string {
  const s = (r.stats ?? {}) as Record<string, number>;
  if (r.status === "running") return "In progress";
  if (!("grants" in s)) return "";
  const parts = [
    `${s.accounts ?? 0} accounts`,
    `${s.grants ?? 0} grants`,
    s.grants_new ? `${s.grants_new} new` : "",
    s.closed_grants ? `${s.closed_grants} ended` : "",
    s.unresolved_principals ? `${s.unresolved_principals} unresolved` : "",
  ].filter(Boolean);
  return parts.join(", ");
}
