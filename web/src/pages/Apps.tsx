import { useState, type FormEvent } from "react";
import { Link, NavLink } from "react-router";
import {
  canOperate,
  useAcceptSuggestion,
  useAppSuggestions,
  useApps,
  useSaveApp,
  type AppRow,
  type Suggestion,
  type UserRow,
} from "../api/client";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

/** What backs an app, in a few words. */
export function backedBy(app: AppRow): string {
  if (app.backings.length === 0) return "";
  return app.backings.map((b) => (b.kind === "source" ? `every account in ${b.source.name}` : b.display_name)).join(", ");
}

/** Every app, with what backs it and how many hold it. Shared by the home page and the Apps page. */
export function AppsTable() {
  const apps = useApps();
  if (apps.isPending) return <Loading what="apps" />;
  if (apps.isError) return <ErrorNotice error={apps.error} />;
  return (
    <TableWrap>
      <thead>
        <tr>
          <th>App</th>
          <th>Backed by</th>
          <th className="num">Accounts</th>
          <th className="num">People</th>
          <th>Owners</th>
        </tr>
      </thead>
      <tbody>
        {apps.data.length === 0 && (
          <EmptyRow cols={5}>
            No apps defined yet. <Link to="/apps">Define one, or accept a suggestion</Link>: whomay proposes one for every application and licence a source shows.
          </EmptyRow>
        )}
        {apps.data.map((a) => (
          <tr key={a.id}>
            <td>
              <Link to={`/apps/${a.slug}`}>{a.name}</Link>
              {a.description && <div className="muted small">{a.description}</div>}
            </td>
            <td className="muted">
              {a.backings.length === 0 ? <span className="pill" title="No source shows who holds this; workflows record it">Manual</span> : backedBy(a)}
              {a.gated && <> <span className="pill" title="A network control decides who may reach it; the app page shows who can connect and who can log in">Gated</span></>}
              {a.backings.some((b) => !b.live) && <> <span className="pill warn" title="A backing points at something the source no longer shows">Stale backing</span></>}
            </td>
            <td className="num">{a.backings.length === 0 ? <span className="muted">—</span> : a.holders.toLocaleString()}</td>
            <td className="num">{a.backings.length === 0 ? <span title="People cases have recorded as holding it">{a.recorded.toLocaleString()}</span> : a.people.toLocaleString()}</td>
            <td>
              {a.owners.length === 0
                ? <span className="attention">nobody</span>
                : a.owners.map((o, i) => <span key={o.id}>{i > 0 && ", "}<Link to={`/people/${o.id}`}>{o.display_name}</Link></span>)}
            </td>
          </tr>
        ))}
      </tbody>
    </TableWrap>
  );
}

/** Apps and bundles sit side by side (ADR-0020, decision 4). */
export function AppsTabs() {
  return (
    <nav className="tabs" aria-label="Apps">
      <NavLink to="/apps" end>Apps</NavLink>
      <NavLink to="/bundles">Bundles</NavLink>
    </nav>
  );
}

export function AppsPage({ user }: { user: UserRow }) {
  const operator = canOperate(user);
  const [defining, setDefining] = useState(false);
  return (
    <>
      <div className="page-head">
        <div>
          <h1>Apps</h1>
          <p className="subtitle">
            What people get access to, as this organisation names it. Each app is backed by what the sources show about it: an application or licence, a group whose membership means access, every account in a source, or nothing at all when nobody syncs it.
          </p>
        </div>
        {operator && !defining && (
          <div><button onClick={() => setDefining(true)}>Define an app</button></div>
        )}
      </div>
      <AppsTabs />
      {defining && <DefineApp onDone={() => setDefining(false)} />}
      <AppsTable />
      <Suggestions operator={operator} />
    </>
  );
}

function DefineApp({ onDone }: { onDone: () => void }) {
  const save = useSaveApp();
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [instructions, setInstructions] = useState("");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    save.mutate(
      { slug: null, input: { name, description, instructions } },
      { onSuccess: onDone },
    );
  };
  return (
    <form className="form" onSubmit={submit}>
      <h2>A new app</h2>
      <label>
        Name
        <input type="text" value={name} onChange={(e) => setName(e.target.value)} required autoFocus placeholder="VPN certificate" />
      </label>
      <label>
        Description
        <input type="text" value={description} onChange={(e) => setDescription(e.target.value)} placeholder="What it is, for someone who does not know" />
      </label>
      <label>
        How access is given and taken away by hand
        <textarea value={instructions} onChange={(e) => setInstructions(e.target.value)} rows={3} placeholder="Issue a certificate from the CA and send it; revoke it on the CA when they leave." />
        <span className="hint">What a checklist item will say when no connector covers it. Leave empty when a backing does the work.</span>
      </label>
      <div className="actions">
        <button type="submit" disabled={save.isPending || !name.trim()}>Define app</button>
        <button type="button" className="quiet" onClick={onDone}>Cancel</button>
      </div>
      {save.isError && <div className="notice bad">{save.error.message}</div>}
      <p className="hint">Backings are attached on the app's own page once it exists.</p>
    </form>
  );
}

function Suggestions({ operator }: { operator: boolean }) {
  const q = useAppSuggestions();
  const accept = useAcceptSuggestion();
  const [busy, setBusy] = useState<string | null>(null);
  if (q.isPending || q.isError || q.data.length === 0) return null;
  const key = (s: Suggestion) => `${s.kind}:${s.source.slug}:${s.resource_external_id ?? ""}`;
  return (
    <>
      <h2>Suggested apps</h2>
      <p>
        Applications and licences the sources show, and sources that are not people sources, that no app is backed by yet. Accepting one makes an app with that one backing; rename it or add more backings on its page. Something that belongs to an app that already exists is attached from that app's page instead.
      </p>
      <TableWrap>
        <thead>
          <tr><th>Suggestion</th><th>What</th><th>Source</th><th className="num">Accounts</th><th></th></tr>
        </thead>
        <tbody>
          {q.data.map((s) => (
            <tr key={key(s)}>
              <td>{s.display_name}</td>
              <td className="muted">{s.kind === "source" ? "Every account in the source" : s.detail}</td>
              <td><Link to={`/sources/${s.source.slug}`}>{s.source.name}</Link></td>
              <td className="num">{s.holders.toLocaleString()}</td>
              <td className="num">
                {operator && (
                  <button
                    className="quiet"
                    disabled={busy !== null}
                    onClick={() => { setBusy(key(s)); accept.mutate(s, { onSettled: () => setBusy(null) }); }}
                  >
                    {busy === key(s) ? "Accepting…" : "Accept"}
                  </button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
      {accept.isError && <div className="notice bad">{accept.error.message}</div>}
    </>
  );
}
