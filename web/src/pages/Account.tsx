import { Suspense, lazy, useState } from "react";
import { Link, useParams } from "react-router";
import { canOperate, useAccountAccess, useClassifyAccount, useLinkIdentity, usePerson, type Schemas, type UserRow } from "../api/client";
import { PersonPicker } from "../components/PersonPicker";

type EffectiveAccess = Schemas["EffectiveAccess"];
import { PathChain } from "../components/PathChain";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

const AccessGraph = lazy(() =>
  import("../components/AccessGraph").then((m) => ({ default: m.AccessGraph })),
);

export function AccountPage({ user }: { user: UserRow }) {
  const { id = "" } = useParams();
  const q = useAccountAccess(id);
  if (q.isPending) return <Loading what="account" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const { account, system, direct, effective } = q.data;
  const attrs = (account.attrs ?? {}) as Record<string, unknown>;
  const since = new Map(direct.map((g) => [g.entitlement.id, g.since]));
  // Membership entitlements link to the resource (group, role) that owns them.
  const hopResource = new Map(
    direct
      .filter((g) => g.principal.kind === "entitlement")
      .map((g) => [g.principal.id, g.entitlement.resource.id]),
  );
  const str = (k: string) => (typeof attrs[k] === "string" ? (attrs[k] as string) : undefined);
  const list = (k: string) => (Array.isArray(attrs[k]) ? (attrs[k] as string[]) : []);
  const isMembership = (e: EffectiveAccess) =>
    e.entitlement.resource.traits.some((t) => t === "group" || t === "role");
  const memberships = effective.filter(isMembership);
  const access = effective.filter((e) => !isMembership(e));

  const Row = ({ e, membership = false }: { e: EffectiveAccess; membership?: boolean }) => {
    const on = (
      <>
        <Link to={`/resources/${e.entitlement.resource.id}`}>{e.entitlement.resource.display_name}</Link>{" "}
        <span className="muted">({e.entitlement.resource.resource_type})</span>
      </>
    );
    return (
      <tr>
        <td>{membership ? on : e.entitlement.display_name}</td>
        <td>{membership ? e.entitlement.display_name : on}</td>
        <td>
          <PathChain
            paths={e.paths}
            hopLink={(hop) => {
              const r = hopResource.get(hop.id);
              return r ? `/resources/${r}` : undefined;
            }}
          />
        </td>
        <td className="when">
          {since.has(e.entitlement.id) ? <TimeAgo at={since.get(e.entitlement.id)} /> : <span className="muted">through membership</span>}
        </td>
      </tr>
    );
  };

  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs">
            <Link to="/admin?tab=sources">Sources</Link>
            <span><Link to={`/sources/${system.slug}`}>{system.name}</Link></span>
            <span>{account.display_name}</span>
          </div>
          <h1>{account.display_name}</h1>
          <p className="subtitle">
            {str("primary_email") || str("login") ? <>Account <b>{str("primary_email") || str("login")}</b> in</> : <>Account in</>} <Link to={`/sources/${system.slug}`}>{system.name}</Link>.
          </p>
          <PersonLink accountId={account.id} identityId={account.identity_id ?? null} manual={attrs.identity_link === "manual"} admin={canOperate(user)} />
          <ClassificationLine account={account} admin={canOperate(user)} />
          <dl className="facts">
            {str("login") && <><dt>Login</dt><dd>{str("login")}</dd></>}
            {str("primary_email") && <><dt>Email</dt><dd>{str("primary_email")}</dd></>}
            {list("emails").length > 1 && <><dt>Other emails</dt><dd>{list("emails").filter((e) => e !== str("primary_email")).join(", ")}</dd></>}
            {str("account_type") && <><dt>Kind</dt><dd>{str("account_type")}</dd></>}
            {str("status") && <><dt>Status</dt><dd><StatusPill status={str("status")} /></dd></>}
            {str("last_login") && <><dt>Last login</dt><dd><TimeAgo at={str("last_login")} /></dd></>}
            {typeof attrs.mfa_enabled === "boolean" && <><dt>MFA</dt><dd>{attrs.mfa_enabled ? "Enabled" : "Not enabled"}</dd></>}
            <dt>Observed since</dt><dd><TimeAgo at={account.since} /></dd>
            <dt>Identifier in {system.name}</dt><dd className="muted">{account.external_id}</dd>
          </dl>
        </div>
      </div>

      <h2>Access</h2>
      <p>What this account can do in {system.name}, and how it comes to hold each one.</p>
      <TableWrap>
        <thead>
          <tr><th>Entitlement</th><th>On</th><th>How</th><th className="when">Since</th></tr>
        </thead>
        <tbody>
          {access.length === 0 && <EmptyRow cols={4}>Nothing beyond group membership.</EmptyRow>}
          {access.map((e) => <Row key={e.entitlement.id} e={e} />)}
        </tbody>
      </TableWrap>

      <h2>Memberships</h2>
      <p>Groups and roles this account belongs to.</p>
      <TableWrap>
        <thead>
          <tr><th>Member of</th><th>Entitlement</th><th>How</th><th className="when">Since</th></tr>
        </thead>
        <tbody>
          {memberships.length === 0 && <EmptyRow cols={4}>Not a member of any group or role.</EmptyRow>}
          {memberships.map((e) => <Row key={e.entitlement.id} e={e} membership />)}
        </tbody>
      </TableWrap>

      {effective.length > 0 && (
        <>
          <h2>Graph</h2>
          <p>Every entitlement this account holds, and every membership chain that carries it.</p>
          <Suspense fallback={<div className="graph-panel loading" style={{ padding: "1rem" }}>Drawing the graph…</div>}>
            <AccessGraph access={q.data} />
          </Suspense>
        </>
      )}
    </>
  );
}

const CLASS_LABEL: Record<string, string> = { regular: "Regular account", privileged: "Privileged account", service: "Service account" };

function ClassificationLine({ account, admin }: { account: Schemas["AccountRow"]; admin: boolean }) {
  const classify = useClassifyAccount(account.id);
  const value = account.classification ?? null;
  return (
    <div className="person-link">
      <p>
        {value ? <span className={`pill ${value === "privileged" ? "warn" : ""}`}>{CLASS_LABEL[value] ?? value}</span> : <span className="muted">Not classified yet</span>}
        {account.classification_source === "manual" && <span className="muted"> (set by hand)</span>}
        {account.classification_source === "rule" && <span className="muted"> (by the source's rule)</span>}
      </p>
      {admin && (
        <div className="actions-inline">
          {(["regular", "privileged", "service"] as const).filter((c) => c !== value).map((c) => (
            <button key={c} className="quiet" disabled={classify.isPending} onClick={() => classify.mutate(c)}>Mark {c}</button>
          ))}
          {account.classification_source === "manual" && <button className="quiet" disabled={classify.isPending} onClick={() => classify.mutate(null)}>Let the rule decide</button>}
        </div>
      )}
      {classify.isError && <div className="notice bad">{classify.error.message}</div>}
    </div>
  );
}

function PersonLink({ accountId, identityId, manual, admin }: { accountId: string; identityId: string | null; manual: boolean; admin: boolean }) {
  const person = usePerson(identityId ?? "");
  const link = useLinkIdentity(accountId);
  const [picking, setPicking] = useState(false);
  return (
    <div className="person-link">
      {identityId ? (
        <p>
          Belongs to{" "}
          {person.data ? <Link to={`/people/${identityId}`}>{person.data.person.display_name}</Link> : <Link to={`/people/${identityId}`}>a person</Link>}
          {manual && <span className="muted"> (linked by hand)</span>}
        </p>
      ) : (
        <p className="attention">Belongs to nobody yet.</p>
      )}
      {admin && (
        <div className="actions-inline">
          <button className="quiet" onClick={() => setPicking((p) => !p)}>{identityId ? "Change person" : "Link to a person"}</button>
          {identityId && <button className="quiet" onClick={() => link.mutate({ identity_id: null })}>Unlink</button>}
          {manual && <button className="quiet" onClick={() => link.mutate({ identity_id: identityId, automatic: true })}>Let matching decide again</button>}
        </div>
      )}
      {picking && <PersonPicker onPick={(id) => { link.mutate({ identity_id: id }); setPicking(false); }} />}
      {link.isError && <div className="notice bad">{link.error.message}</div>}
    </div>
  );
}
