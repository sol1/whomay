import { useState, type FormEvent } from "react";
import { Link, useNavigate, useParams } from "react-router";
import {
  canOperate,
  isAdmin,
  useAddBacking,
  useApp,
  useDeleteApp,
  useRemoveBacking,
  useResource,
  useResources,
  useSaveApp,
  useSystems,
  type AppDetail,
  type BackingKind,
  type BackingRow,
  type Layer,
  type UserRow,
} from "../api/client";
import { Owners } from "../components/Owners";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

export function AppPage({ user }: { user: UserRow }) {
  const { slug = "" } = useParams();
  const q = useApp(slug);
  const [editing, setEditing] = useState(false);
  const operator = canOperate(user);
  if (q.isPending) return <Loading what="app" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const { app, holders, recorded } = q.data;
  const names = new Map(app.backings.map((b) => [b.id, b.kind === "source" ? `account in ${b.source.name}` : b.display_name]));
  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs"><Link to="/apps">Apps</Link><span>{app.name}</span></div>
          <h1>{app.name}</h1>
          <p className="subtitle">
            {app.description || "No description yet."}{" "}
            {app.backings.length === 0
              ? <>A manual app: no source shows who holds it, so whomay knows only what cases record: {recorded.length.toLocaleString()} {recorded.length === 1 ? "person holds" : "people hold"} it.</>
              : app.gated
                ? <>Gated by a network control. {app.people_both.toLocaleString()} {app.people_both === 1 ? "person" : "people"} can both log in and connect; {app.people_login_only.toLocaleString()} can log in but not connect; <b className={app.people_connect_only ? "attention" : ""}>{app.people_connect_only.toLocaleString()} can connect but {app.people_connect_only === 1 ? "has" : "have"} no login</b>.</>
                : <>{app.holders.toLocaleString()} {app.holders === 1 ? "account holds" : "accounts hold"} it, {app.people.toLocaleString()} {app.people === 1 ? "person" : "people"}.</>}
          </p>
          <Owners kind="app" id={app.id} admin={operator} />
        </div>
        {operator && !editing && (
          <div><button className="quiet" onClick={() => setEditing(true)}>Edit</button></div>
        )}
      </div>
      {editing && <EditApp app={app} admin={isAdmin(user)} onDone={() => setEditing(false)} />}

      {app.instructions && (
        <section className="panel">
          <h3>By hand</h3>
          <p style={{ whiteSpace: "pre-wrap" }}>{app.instructions}</p>
        </section>
      )}

      <h2>Backings</h2>
      <p>The access paths that mean "has this app". A person holds the app when any of them reaches one of their accounts. A backing on a network control answers "may they connect"; every other one answers "may they log in".</p>
      <TableWrap>
        <thead>
          <tr><th>Backing</th><th>Layer</th><th>Means</th><th>Source</th><th className="num">Accounts</th>{operator && <th></th>}</tr>
        </thead>
        <tbody>
          {app.backings.length === 0 && <EmptyRow cols={operator ? 6 : 5}>Nothing backs this app yet.</EmptyRow>}
          {app.backings.map((b) => <BackingLine key={b.id} slug={app.slug} b={b} operator={operator} />)}
        </tbody>
      </TableWrap>
      {operator && <AddBacking slug={app.slug} />}

      <h2>Holders</h2>
      <TableWrap>
        <thead>
          <tr><th>Person</th><th>Account</th><th>Source</th><th>Kind</th><th>Layer</th><th>Through</th></tr>
        </thead>
        <tbody>
          {holders.length === 0 && <EmptyRow cols={6}>{app.backings.length === 0 ? "A manual app has no observed holders; the people cases have recorded are below." : "Nobody holds this now."}</EmptyRow>}
          {holders.map((h) => (
            <tr key={h.account_id}>
              <td>{h.person ? <Link to={`/people/${h.person.id}`}>{h.person.display_name}</Link> : <span className="attention">nobody matched</span>}</td>
              <td><Link to={`/accounts/${h.account_id}`}>{h.account_name}</Link></td>
              <td><Link to={`/sources/${h.source.slug}`}>{h.source.name}</Link></td>
              <td>{h.classification === "privileged" ? <span className="pill warn">Privileged</span> : h.classification === "service" ? <span className="pill">Service</span> : <span className="muted">Regular</span>}</td>
              <td><LayerPill layers={h.layers} /></td>
              <td className="muted">{h.via.map((id) => names.get(id) ?? "?").join(", ")}</td>
            </tr>
          ))}
        </tbody>
      </TableWrap>

      {(app.backings.length === 0 || recorded.length > 0) && (
        <>
          <h2>Recorded holders</h2>
          <p className="muted">People a joiner or leaver case has recorded as holding this app, since no source can show it.</p>
          <TableWrap>
            <thead>
              <tr><th>Person</th><th>Title</th></tr>
            </thead>
            <tbody>
              {recorded.length === 0 && <EmptyRow cols={2}>Nobody recorded yet. A done joiner step records a holder; a done leaver step removes one.</EmptyRow>}
              {recorded.map((p) => (
                <tr key={p.id}>
                  <td><Link to={`/people/${p.id}`}>{p.display_name}</Link></td>
                  <td className="muted">{p.title ?? ""}</td>
                </tr>
              ))}
            </tbody>
          </TableWrap>
        </>
      )}
    </>
  );
}

/** Login, Connect, or both, as a small marker. */
export function LayerPill({ layers }: { layers: Layer[] }) {
  const login = layers.includes("login");
  const connect = layers.includes("connect");
  if (login && connect) return <span className="pill ok" title="Can log in and can connect">Login and connect</span>;
  if (connect) return <span className="pill warn" title="A network control lets them reach it">Connect</span>;
  return <span className="pill" title="An account, binding or licence lets them in">Login</span>;
}

function means(b: BackingRow): string {
  switch (b.kind) {
    case "source":
      return "Having any account in the source";
    case "resource":
      return b.layer === "connect"
        ? `May open ${b.detail ? `this ${b.detail.toLowerCase()}` : "this control"}`
        : `Any grant on ${b.detail ? `this ${b.detail.toLowerCase()}` : "this resource"}`;
    case "entitlement":
      return b.layer === "connect" ? "May open it through this entitlement" : "Holding this entitlement";
  }
}

function BackingLine({ slug, b, operator }: { slug: string; b: BackingRow; operator: boolean }) {
  const remove = useRemoveBacking(slug);
  return (
    <tr>
      <td>
        {b.kind === "source" ? b.source.name : b.display_name}
        {!b.live && <> <span className="pill warn" title="The source no longer shows this; the backing reaches nobody until it comes back">Not in the source now</span></>}
      </td>
      <td><LayerPill layers={[b.layer]} /></td>
      <td className="muted">{means(b)}</td>
      <td><Link to={`/sources/${b.source.slug}`}>{b.source.name}</Link></td>
      <td className="num">{b.holders.toLocaleString()}</td>
      {operator && (
        <td className="num">
          <button className="quiet" disabled={remove.isPending} onClick={() => remove.mutate(b.id)}>Remove</button>
        </td>
      )}
    </tr>
  );
}

function AddBacking({ slug }: { slug: string }) {
  const systems = useSystems();
  const add = useAddBacking(slug);
  const [open, setOpen] = useState(false);
  const [kind, setKind] = useState<BackingKind>("resource");
  const [source, setSource] = useState("");
  const [filter, setFilter] = useState("");
  const [resourceId, setResourceId] = useState<string | null>(null);
  const [entitlement, setEntitlement] = useState("");
  const resources = useResources(source, null);
  const resource = useResource(resourceId ?? "");
  const picked = resources.data?.find((r) => r.id === resourceId) ?? null;
  const shown = (resources.data ?? [])
    .filter((r) => r.resource_type !== "user")
    .filter((r) => !filter.trim() || r.display_name.toLowerCase().includes(filter.trim().toLowerCase()) || r.external_id.toLowerCase().includes(filter.trim().toLowerCase()))
    .slice(0, 40);
  const reset = () => { setOpen(false); setFilter(""); setResourceId(null); setEntitlement(""); };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    add.mutate(
      {
        kind,
        source,
        resource_external_id: kind === "source" ? null : (picked?.external_id ?? null),
        entitlement_external_id: kind === "entitlement" ? entitlement || null : null,
      },
      { onSuccess: reset },
    );
  };
  if (!open) {
    return <div className="actions-inline"><button className="quiet" onClick={() => setOpen(true)}>Add a backing</button></div>;
  }
  return (
    <form className="form" onSubmit={submit}>
      <h2>A new backing</h2>
      <div className="row">
        <label>
          Source
          <select value={source} onChange={(e) => { setSource(e.target.value); setResourceId(null); setEntitlement(""); }} required>
            <option value="">Choose a source</option>
            {(systems.data ?? []).map((s) => <option key={s.slug} value={s.slug}>{s.name}</option>)}
          </select>
        </label>
        <label>
          Means
          <select value={kind} onChange={(e) => { setKind(e.target.value as BackingKind); setResourceId(null); setEntitlement(""); }}>
            <option value="resource">Any grant on a resource (an application, a licence)</option>
            <option value="entitlement">One entitlement (a group's membership, a role)</option>
            <option value="source">Any account in the source</option>
          </select>
        </label>
      </div>
      {source && kind !== "source" && (
        <label>
          Resource
          <input type="search" value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="Type to narrow the list" />
          <select size={Math.min(8, Math.max(2, shown.length + 1))} value={resourceId ?? ""} onChange={(e) => { setResourceId(e.target.value || null); setEntitlement(""); }} required>
            <option value="">{resources.isPending ? "Loading…" : shown.length === 0 ? "Nothing matches" : "Choose one"}</option>
            {shown.map((r) => <option key={r.id} value={r.id}>{r.display_name} ({r.resource_type})</option>)}
          </select>
        </label>
      )}
      {source && kind === "entitlement" && resourceId && (
        <label>
          Entitlement
          <select value={entitlement} onChange={(e) => setEntitlement(e.target.value)} required>
            <option value="">{resource.isPending ? "Loading…" : "Choose one"}</option>
            {(resource.data?.entitlements ?? []).map((e) => (
              <option key={e.entitlement.id} value={e.entitlement.external_id}>{e.entitlement.display_name} ({e.holders.length} holders)</option>
            ))}
          </select>
        </label>
      )}
      <div className="actions">
        <button type="submit" disabled={add.isPending || !source || (kind !== "source" && !picked) || (kind === "entitlement" && !entitlement)}>Add backing</button>
        <button type="button" className="quiet" onClick={reset}>Cancel</button>
      </div>
      {add.isError && <div className="notice bad">{add.error.message}</div>}
    </form>
  );
}

function EditApp({ app, admin, onDone }: { app: AppDetail["app"]; admin: boolean; onDone: () => void }) {
  const save = useSaveApp();
  const remove = useDeleteApp();
  const navigate = useNavigate();
  const [name, setName] = useState(app.name);
  const [description, setDescription] = useState(app.description);
  const [instructions, setInstructions] = useState(app.instructions);
  const [confirm, setConfirm] = useState("");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    save.mutate(
      { slug: app.slug, input: { name, description, instructions } },
      { onSuccess: (saved) => { onDone(); if (saved.slug !== app.slug) void navigate(`/apps/${saved.slug}`, { replace: true }); } },
    );
  };
  return (
    <form className="form" onSubmit={submit}>
      <label>
        Name
        <input type="text" value={name} onChange={(e) => setName(e.target.value)} required />
        <span className="hint">The address follows the name.</span>
      </label>
      <label>
        Description
        <input type="text" value={description} onChange={(e) => setDescription(e.target.value)} />
      </label>
      <label>
        How access is given and taken away by hand
        <textarea value={instructions} onChange={(e) => setInstructions(e.target.value)} rows={3} />
        <span className="hint">What a checklist item will say when no connector covers it.</span>
      </label>
      <div className="actions">
        <button type="submit" disabled={save.isPending || !name.trim()}>Save</button>
        <button type="button" className="quiet" onClick={onDone}>Cancel</button>
      </div>
      {save.isError && <div className="notice bad">{save.error.message}</div>}
      {admin && (
        <div className="panel" style={{ marginTop: "1rem" }}>
          <h3>Remove this app</h3>
          <p className="hint">The app, its backings and its owners go. Nothing observed changes: the grants and accounts it pointed at stay as they are. Type the name to confirm.</p>
          <div className="actions-inline">
            <input type="text" value={confirm} onChange={(e) => setConfirm(e.target.value)} placeholder={app.name} />
            <button type="button" className="danger" disabled={confirm.trim() !== app.name || remove.isPending} onClick={() => remove.mutate(app.slug, { onSuccess: () => void navigate("/apps") })}>Remove app</button>
          </div>
          {remove.isError && <div className="notice bad">{remove.error.message}</div>}
        </div>
      )}
    </form>
  );
}
