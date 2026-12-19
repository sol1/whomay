import { Link, useParams } from "react-router";
import { canOperate, useResource, type UserRow } from "../api/client";
import { Owners } from "../components/Owners";
import { PathChain } from "../components/PathChain";
import { TimeAgo } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

const PURPOSE: Record<string, string> = {
  assignment: "Membership",
  permission: "Permission",
  ownership: "Ownership",
};

export function ResourcePage({ user }: { user: UserRow }) {
  const { id = "" } = useParams();
  const q = useResource(id);
  if (q.isPending) return <Loading what="resource" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const { resource, system, entitlements } = q.data;
  const holders = entitlements.reduce((n, e) => n + e.holders.length, 0);

  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs">
            <Link to="/admin?tab=sources">Sources</Link>
            <span><Link to={`/sources/${system.slug}`}>{system.name}</Link></span>
            <span><Link to={`/sources/${system.slug}?tab=resources&type=${resource.resource_type}`}>{resource.resource_type_name}</Link></span>
            <span>{resource.display_name}</span>
          </div>
          <h1>{resource.display_name}</h1>
          <p className="subtitle">
            {resource.resource_type_name} in <Link to={`/sources/${system.slug}`}>{system.name}</Link>,
            observed since <TimeAgo at={resource.since} />.
            {" "}{entitlements.length} {entitlements.length === 1 ? "entitlement" : "entitlements"}, {holders} {holders === 1 ? "holder" : "holders"} in all.
          </p>
          <Owners kind="resource" id={resource.id} admin={canOperate(user)} />
          <dl className="facts">
            <dt>Identifier in {system.name}</dt><dd className="muted">{resource.external_id}</dd>
            {urlOf(resource.attrs) && <><dt>Address</dt><dd><a href={urlOf(resource.attrs)} target="_blank" rel="noreferrer">{urlOf(resource.attrs)}</a></dd></>}
            {targetsOf(resource.attrs).length > 0 && <><dt>Lets traffic through to</dt><dd className="muted">{targetsText(null, targetsOf(resource.attrs))}</dd></>}
          </dl>
        </div>
      </div>

      {entitlements.length === 0 && (
        <div className="empty">Nothing can be granted on this resource, so nobody holds anything on it.</div>
      )}
      {entitlements.map(({ entitlement, holders }) => (
        <section key={entitlement.id}>
          <h2>
            {entitlement.display_name}{" "}
            <span className="pill" style={{ verticalAlign: "middle" }}>{PURPOSE[entitlement.purpose] ?? entitlement.purpose}</span>
            {entitlement.purpose !== "ownership" && (
              <Link className="button quiet small-button" to={`/workflows/requests?entitlement=${entitlement.id}`} style={{ marginLeft: "0.75rem", verticalAlign: "middle" }}>Ask for this</Link>
            )}
          </h2>
          <TableWrap className="holders">
            <thead>
              <tr><th>Who may</th><th>How</th></tr>
            </thead>
            <tbody>
              {holders.length === 0 && <EmptyRow cols={2}>Nobody holds this.</EmptyRow>}
              {holders.map((h, i) => (
                <tr key={`${h.account.id}-${i}`}>
                  <td><Link to={`/accounts/${h.account.id}`}>{h.account.display_name}</Link></td>
                  <td><PathChain paths={h.paths} /></td>
                </tr>
              ))}
            </tbody>
          </TableWrap>
        </section>
      ))}
    </>
  );
}

type Attrs = { url?: unknown; profile?: { url?: unknown; targets?: unknown } } | null | undefined;

/** The address a source publishes for a resource, from its profile or its link. */
export function urlOf(attrs: unknown): string | undefined {
  const a = attrs as Attrs;
  const u = a?.profile?.url ?? a?.url;
  return typeof u === "string" && u ? u : undefined;
}

/** Network targets a control publishes for a resource, as it gave them. */
export function targetsOf(attrs: unknown): unknown[] {
  const a = attrs as Attrs;
  return Array.isArray(a?.profile?.targets) ? a.profile.targets : [];
}

/** Hosts, networks and ports in one line; the URL when that is all there is. */
export function targetsText(url: string | null | undefined, targets: unknown): string {
  const list = Array.isArray(targets) ? targets : [];
  const parts = list.map((t) => {
    if (typeof t === "string") return t;
    if (t && typeof t === "object") {
      const o = t as { host?: unknown; cidr?: unknown; ports?: unknown; protocol?: unknown };
      const where = typeof o.host === "string" ? o.host : typeof o.cidr === "string" ? o.cidr : "";
      const ports = Array.isArray(o.ports) ? o.ports.join(",") : typeof o.ports === "string" ? o.ports : "";
      return [where, ports && `:${ports}`, typeof o.protocol === "string" ? ` ${o.protocol}` : ""].join("");
    }
    return "";
  }).filter(Boolean);
  if (parts.length === 0) return url ?? "";
  return url ? `${parts.join(", ")} (${url})` : parts.join(", ");
}
