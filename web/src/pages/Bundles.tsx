import { useState, type FormEvent } from "react";
import { Link, useNavigate, useParams } from "react-router";
import {
  canOperate,
  useAddBundleItem,
  useAppChoices,
  useApps,
  useBundle,
  useBundles,
  useDeleteBundle,
  useRemoveBundleItem,
  useSaveBundle,
  type Bundle,
  type BundleItem,
  type UserRow,
} from "../api/client";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";
import { TimeAgo } from "../components/TimeAgo";
import { AppsTabs } from "./Apps";
import { LayerPill } from "./AppPage";

export function BundlesPage({ user }: { user: UserRow }) {
  const operator = canOperate(user);
  const bundles = useBundles();
  const [making, setMaking] = useState(false);
  return (
    <>
      <div className="page-head">
        <div>
          <h1>Bundles</h1>
          <p className="subtitle">
            Named sets of apps a joiner starts from: a role's access, written down once. A bundle can name the title it suits. A colleague's access can be saved as one when a joiner case is opened.
          </p>
        </div>
        {operator && !making && <div><button onClick={() => setMaking(true)}>Make a bundle</button></div>}
      </div>
      <AppsTabs />
      {making && <BundleForm onDone={() => setMaking(false)} />}
      {bundles.isPending && <Loading what="bundles" />}
      {bundles.isError && <ErrorNotice error={bundles.error} />}
      {bundles.data && (
        <TableWrap>
          <thead>
            <tr><th>Bundle</th><th>Suits the title</th><th className="num">Lines</th><th>Changed</th></tr>
          </thead>
          <tbody>
            {bundles.data.length === 0 && (
              <EmptyRow cols={4}>No bundles yet. Make one here, or save a colleague's access as one from the joiner form.</EmptyRow>
            )}
            {bundles.data.map((b) => (
              <tr key={b.id}>
                <td>
                  <Link to={`/bundles/${b.slug}`}>{b.name}</Link>
                  {b.description && <div className="muted small">{b.description}</div>}
                </td>
                <td className="muted">{b.title_match ?? "—"}</td>
                <td className="num">{b.items.length}</td>
                <td className="when"><TimeAgo at={b.updated_at} /></td>
              </tr>
            ))}
          </tbody>
        </TableWrap>
      )}
    </>
  );
}

function BundleForm({ bundle, onDone }: { bundle?: Bundle; onDone: () => void }) {
  const save = useSaveBundle();
  const navigate = useNavigate();
  const [name, setName] = useState(bundle?.name ?? "");
  const [description, setDescription] = useState(bundle?.description ?? "");
  const [title, setTitle] = useState(bundle?.title_match ?? "");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    save.mutate(
      { slug: bundle?.slug ?? null, input: { name, description, title_match: title || null } },
      {
        onSuccess: (b) => {
          onDone();
          if (!bundle || b.slug !== bundle.slug) void navigate(`/bundles/${b.slug}`);
        },
      },
    );
  };
  return (
    <form className="form" onSubmit={submit} style={{ marginBottom: "1.5rem" }}>
      <h2>{bundle ? "Edit the bundle" : "A new bundle"}</h2>
      <label>
        Name
        <input type="text" value={name} onChange={(e) => setName(e.target.value)} required autoFocus placeholder="Support engineer" />
      </label>
      <label>
        Description
        <input type="text" value={description} onChange={(e) => setDescription(e.target.value)} placeholder="What someone in this role needs on day one" />
      </label>
      <label>
        Suits the title
        <input type="text" value={title} onChange={(e) => setTitle(e.target.value)} placeholder="As the people source spells it" />
        <span className="hint">Optional. A joiner with this title is offered the bundle.</span>
      </label>
      <div className="actions-inline">
        <button type="submit" disabled={save.isPending}>{save.isPending ? "Saving…" : "Save"}</button>
        <button type="button" className="quiet" onClick={onDone}>Cancel</button>
        {save.isError && <span className="attention small">{save.error.message}</span>}
      </div>
    </form>
  );
}

export function BundlePage({ user }: { user: UserRow }) {
  const { slug = "" } = useParams();
  const q = useBundle(slug);
  const remove = useRemoveBundleItem(slug);
  const del = useDeleteBundle();
  const navigate = useNavigate();
  const operator = canOperate(user);
  const [editing, setEditing] = useState(false);
  const [confirm, setConfirm] = useState("");
  if (q.isPending) return <Loading what="bundle" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const b = q.data;
  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs"><Link to="/bundles">Bundles</Link><span>{b.name}</span></div>
          <h1>{b.name}</h1>
          <p className="subtitle">
            {b.description || "No description yet."}{" "}
            {b.title_match ? <>Suits the title <b>{b.title_match}</b>.</> : <span className="muted">No title named.</span>}
            {" "}{b.items.length} {b.items.length === 1 ? "line" : "lines"}.
          </p>
        </div>
        {operator && !editing && <div><button className="quiet" onClick={() => setEditing(true)}>Edit</button></div>}
      </div>
      {editing && <BundleForm bundle={b} onDone={() => setEditing(false)} />}

      <h2>Lines</h2>
      <TableWrap>
        <thead>
          <tr><th>App</th><th>What a joiner gets</th><th>Source</th><th></th></tr>
        </thead>
        <tbody>
          {b.items.length === 0 && <EmptyRow cols={4}>Nothing yet. Add an app below.</EmptyRow>}
          {b.items.map((i) => (
            <tr key={i.id}>
              <td><Link to={`/apps/${i.app.slug}`}>{i.app.name}</Link> <LayerPill layers={[i.app.layer]} /></td>
              <td>
                {line(i)}
                {!i.live && <> <span className="pill warn" title="The source no longer shows this; a joiner from the bundle skips it">Stale</span></>}
              </td>
              <td className="muted">{i.system?.name ?? "—"}</td>
              <td className="num actions-col">
                {operator && <button className="quiet" disabled={remove.isPending} onClick={() => remove.mutate(i.id)}>Remove</button>}
              </td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
      {operator && <AddLine slug={slug} />}

      {operator && (
        <section className="danger-zone">
          <h3>Delete this bundle</h3>
          <p className="muted">Cases that started from it keep their items. Type the bundle's name to confirm.</p>
          <div className="actions-inline actions">
            <input type="text" value={confirm} onChange={(e) => setConfirm(e.target.value)} placeholder={b.name} />
            <button className="danger" disabled={confirm !== b.name || del.isPending} onClick={() => del.mutate(slug, { onSuccess: () => void navigate("/bundles") })}>Delete</button>
            {del.isError && <span className="attention small">{del.error.message}</span>}
          </div>
        </section>
      )}
    </>
  );
}

function line(i: BundleItem) {
  if (i.target === "app") return <>A step for the app's owner <span className="pill">Manual</span></>;
  if (i.target === "account") return <>An account in {i.system?.name}</>;
  return <>{i.display_name}</>;
}

/** Add a line: pick an app, then what about it. */
function AddLine({ slug }: { slug: string }) {
  const apps = useApps();
  const [appSlug, setAppSlug] = useState("");
  const choices = useAppChoices(appSlug || null);
  const [pick, setPick] = useState("");
  const add = useAddBundleItem(slug);
  const app = apps.data?.find((a) => a.slug === appSlug);
  const options = choices.data
    ? [
        ...choices.data.entitlements.map((e) => ({
          key: `e:${e.system_id}:${e.resource_external_id}:${e.entitlement_external_id}`,
          label: `${e.purpose === "assignment" ? "Membership of" : e.entitlement_name + " on"} ${e.resource_name} in ${e.system.name}`,
          body: { app_id: app?.id ?? "", system_id: e.system_id, resource_external_id: e.resource_external_id, entitlement_external_id: e.entitlement_external_id },
        })),
        ...choices.data.sources.map((s) => ({
          key: `s:${s.system_id}`,
          label: `An account in ${s.system.name}`,
          body: { app_id: app?.id ?? "", system_id: s.system_id, resource_external_id: null, entitlement_external_id: null },
        })),
        ...(choices.data.manual
          ? [{ key: "m", label: "A step for the app's owner (manual app)", body: { app_id: app?.id ?? "", system_id: null, resource_external_id: null, entitlement_external_id: null } }]
          : []),
      ]
    : [];
  const chosen = options.find((o) => o.key === pick) ?? (options.length === 1 ? options[0] : null);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!chosen) return;
    add.mutate(chosen.body, { onSuccess: () => { setPick(""); } });
  };
  return (
    <form className="form" onSubmit={submit} style={{ marginTop: "1rem" }}>
      <h3>Add a line</h3>
      <div className="row">
        <label>
          App
          <select value={appSlug} onChange={(e) => { setAppSlug(e.target.value); setPick(""); }}>
            <option value="">Choose an app</option>
            {(apps.data ?? []).map((a) => <option key={a.id} value={a.slug}>{a.name}</option>)}
          </select>
        </label>
        {appSlug && (
          <label>
            What a joiner gets
            {choices.isPending ? <span className="muted">Loading…</span> : (
              <select value={chosen?.key ?? ""} onChange={(e) => setPick(e.target.value)}>
                {options.length !== 1 && <option value="">Choose</option>}
                {options.map((o) => <option key={o.key} value={o.key}>{o.label}</option>)}
              </select>
            )}
          </label>
        )}
      </div>
      <div className="actions-inline">
        <button type="submit" disabled={!chosen || add.isPending}>{add.isPending ? "Adding…" : "Add the line"}</button>
        {add.isError && <span className="attention small">{add.error.message}</span>}
      </div>
    </form>
  );
}
