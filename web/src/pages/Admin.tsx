import { useState, type FormEvent } from "react";
import { Link, NavLink, useSearchParams } from "react-router";
import {
  useAuthConfig,
  useChangePassword,
  useCreateUser,
  useNotifications,
  useSaveSystem,
  useSetUserIdentity,
  useSystems,
  useUpdateUser,
  useUsers,
  type Role,
  type SystemInput,
  type SystemSummary,
  type UserRow,
} from "../api/client";
import { PersonPicker } from "../components/PersonPicker";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";
import { schedule } from "./Home";

const TABS = [
  ["systems", "Systems"],
  ["users", "Users"],
  ["mail", "Notifications"],
  ["account", "Your account"],
] as const;

export function AdminPage({ user }: { user: UserRow }) {
  const [params] = useSearchParams();
  const tab = params.get("tab") ?? (user.role === "admin" ? "systems" : "account");
  const admin = user.role === "admin";
  return (
    <>
      <div className="page-head">
        <div>
          <h1>{admin ? "Admin" : "Your account"}</h1>
          <p className="subtitle">{admin ? "Systems whomay watches, who may sign in, and your own account." : "Change your password."}</p>
        </div>
      </div>
      {admin && (
        <nav className="tabs" aria-label="Sections">
          {TABS.map(([key, label]) => (
            <NavLink key={key} to={`/admin?tab=${key}`} className={key === tab ? "active" : ""}>{label}</NavLink>
          ))}
        </nav>
      )}
      {admin && tab === "systems" && <Systems />}
      {admin && tab === "users" && <Users me={user} />}
      {admin && tab === "mail" && <Notifications />}
      {(tab === "account" || !admin) && <OwnAccount user={user} />}
    </>
  );
}

// ---- systems ----

const INTERVALS: [string, number | null][] = [
  ["Manual only", null],
  ["Every 15 minutes", 900],
  ["Every hour", 3600],
  ["Every 6 hours", 21600],
  ["Every day", 86400],
];

type BatonConfig = { binary?: string; args?: string[]; env_prefix?: string | null };

function batonOf(s: SystemSummary | null): BatonConfig {
  const c = (s?.config ?? {}) as { baton?: BatonConfig };
  return c.baton ?? {};
}

function patternOf(s: SystemSummary | null): string {
  const c = (s?.config ?? {}) as { privileged_pattern?: string };
  return c.privileged_pattern ?? "";
}

function Systems() {
  const q = useSystems();
  const [editing, setEditing] = useState<SystemSummary | null | "new">(null);
  if (q.isPending) return <Loading what="systems" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <>
      <div className="toolbar">
        <button onClick={() => setEditing("new")}>Add a system</button>
        <span className="count">{q.data.length} systems</span>
      </div>
      <TableWrap>
        <thead>
          <tr><th>System</th><th>Connector</th><th>People source</th><th>May change it</th><th>Schedule</th><th>Next run</th><th></th></tr>
        </thead>
        <tbody>
          {q.data.length === 0 && <EmptyRow cols={7}>No systems yet. Add one to start syncing.</EmptyRow>}
          {q.data.map((s) => (
            <tr key={s.id}>
              <td><Link to={`/systems/${s.slug}`}>{s.name}</Link> <span className="muted">({s.slug})</span></td>
              <td className="muted">{batonOf(s).binary ?? s.connector ?? "—"}</td>
              <td>{s.identity_source ? "Yes" : <span className="muted">No</span>}</td>
              <td>{s.provisioning ? "Yes" : <span className="muted">No</span>}</td>
              <td className="muted">{schedule(s.sync_interval_secs)}</td>
              <td className="muted">{s.next_sync_at ? <TimeAgo at={s.next_sync_at} /> : "—"}</td>
              <td className="num"><button className="quiet" onClick={() => setEditing(s)}>Edit</button></td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
      {editing !== null && (
        <SystemForm
          existing={editing === "new" ? null : editing}
          onDone={() => setEditing(null)}
        />
      )}
    </>
  );
}

function SystemForm({ existing, onDone }: { existing: SystemSummary | null; onDone: () => void }) {
  const baton = batonOf(existing);
  const [slug, setSlug] = useState(existing?.slug ?? "");
  const [name, setName] = useState(existing?.name ?? "");
  const [binary, setBinary] = useState(baton.binary ?? "baton-");
  const [args, setArgs] = useState((baton.args ?? []).join("\n"));
  const [envPrefix, setEnvPrefix] = useState(baton.env_prefix ?? "");
  const [identitySource, setIdentitySource] = useState(existing?.identity_source ?? false);
  const [provisioning, setProvisioning] = useState(existing?.provisioning ?? false);
  const [pattern, setPattern] = useState(patternOf(existing));
  const [interval, setInterval] = useState<number | null>(existing?.sync_interval_secs ?? null);
  const save = useSaveSystem();
  const prefix = envPrefix || `${slug.toUpperCase().replace(/[^A-Z0-9]/g, "_")}_`;

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const input: SystemInput = {
      slug,
      name,
      connector: binary.split("/").pop() ?? binary,
      config: {
        baton: {
          binary,
          args: args.split("\n").map((a) => a.trim()).filter(Boolean),
          env_prefix: envPrefix || null,
        },
        ...(pattern.trim() ? { privileged_pattern: pattern.trim() } : {}),
      },
      identity_source: identitySource,
      provisioning,
      sync_interval_secs: interval,
    };
    save.mutate({ existing: existing !== null, input }, { onSuccess: onDone });
  };

  return (
    <form className="form panel" onSubmit={submit}>
      <h3>{existing ? `Edit ${existing.name}` : "Add a system"}</h3>
      <label>
        Slug
        <input type="text" value={slug} onChange={(e) => setSlug(e.target.value)} disabled={existing !== null} required pattern="[a-z0-9_-]+" placeholder="jumpcloud" />
      </label>
      <label>
        Name
        <input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder="JumpCloud (Sol1)" />
      </label>
      <label>
        Connector binary
        <input type="text" value={binary} onChange={(e) => setBinary(e.target.value)} required placeholder="baton-jumpcloud" />
        <span className="hint">A Baton connector on the server's PATH, or a full path. The image ships <code>baton-jumpcloud</code>, <code>baton-ms365</code> (Microsoft Entra ID), <code>baton-slack</code> and <code>baton-demo</code>.</span>
      </label>
      <label>
        Extra arguments, one per line
        <textarea value={args} onChange={(e) => setArgs(e.target.value)} rows={2} placeholder="--org-id=…" />
      </label>
      <label>
        Environment prefix
        <input type="text" value={envPrefix} onChange={(e) => setEnvPrefix(e.target.value)} placeholder={prefix} />
        <span className="hint">Secrets stay in the server's environment: <code>{prefix}BATON_API_KEY</code> reaches the connector as <code>BATON_API_KEY</code>.{binary.endsWith("baton-ms365") && <> Entra ID needs <code>{prefix}BATON_MS365_TENANT_ID</code>, <code>{prefix}BATON_MS365_CLIENT_ID</code> and <code>{prefix}BATON_MS365_CLIENT_SECRET</code>; whomay also uses them to read managers and titles from Microsoft Graph.</>}{binary.endsWith("baton-slack") && <> Slack needs <code>{prefix}BATON_TOKEN</code>, the app's Bot User OAuth Token.</>}</span>
      </label>
      <label className="check">
        <input type="checkbox" checked={identitySource} onChange={(e) => setIdentitySource(e.target.checked)} />
        People source: accounts here create and maintain people
      </label>
      <label className="check">
        <input type="checkbox" checked={provisioning} onChange={(e) => setProvisioning(e.target.checked)} />
        Whomay may make changes here: grant approved requests and revoke what reviews remove
      </label>
      <label>
        Privileged account pattern
        <input type="text" value={pattern} onChange={(e) => setPattern(e.target.value)} placeholder={"\\+[^@\\s]*admin[^@\\s]*(@|$)"} />
        <span className="hint">A regular expression matched against each account's login, email and name. Matching accounts are privileged: they join the person behind the regular account instead of making a person. Empty uses the default, a plus tag containing “admin”.</span>
      </label>
      <label>
        Schedule
        <select value={interval ?? ""} onChange={(e) => setInterval(e.target.value ? Number(e.target.value) : null)}>
          {INTERVALS.map(([label, secs]) => <option key={label} value={secs ?? ""}>{label}</option>)}
        </select>
      </label>
      {save.isError && <div className="notice bad">{save.error.message}</div>}
      <div className="actions">
        <button type="submit" disabled={save.isPending}>{existing ? "Save changes" : "Add system"}</button>
        <button type="button" className="quiet" onClick={onDone}>Cancel</button>
      </div>
    </form>
  );
}

// ---- users ----

function Users({ me }: { me: UserRow }) {
  const q = useUsers();
  const update = useUpdateUser();
  const setIdentity = useSetUserIdentity();
  const [adding, setAdding] = useState(false);
  const [resetting, setResetting] = useState<UserRow | null>(null);
  const [linking, setLinking] = useState<UserRow | null>(null);
  if (q.isPending) return <Loading what="users" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <>
      <div className="toolbar">
        <button onClick={() => setAdding(true)}>Add a user</button>
        <span className="count">{q.data.length} users</span>
      </div>
      <TableWrap>
        <thead>
          <tr><th>Username</th><th>Name</th><th>Is</th><th>Email</th><th>Role</th><th>Status</th><th>Last sign-in</th><th></th></tr>
        </thead>
        <tbody>
          {q.data.map((u) => (
            <tr key={u.id}>
              <td>{u.username}{u.id === me.id && <span className="muted"> (you)</span>}</td>
              <td>{u.display_name}</td>
              <td>
                {u.identity_id ? <Link to={`/people/${u.identity_id}`}>{u.identity_name ?? "a person"}</Link> : <span className="muted">Nobody yet</span>}
              </td>
              <td className="muted small">
                <EmailCell user={u} />
              </td>
              <td>
                <select
                  value={u.role}
                  disabled={u.id === me.id}
                  onChange={(e) => update.mutate({ id: u.id, role: e.target.value as Role })}
                >
                  <option value="admin">Admin</option>
                  <option value="viewer">Viewer</option>
                </select>
              </td>
              <td>{u.disabled ? <StatusPill status="disabled" /> : <StatusPill status="enabled" />}{u.sso && <> <span className="pill" title="Signs in through the identity provider">SSO</span></>}</td>
              <td className="muted"><TimeAgo at={u.last_login_at} /></td>
              <td className="num actions-inline">
                <button className="quiet" onClick={() => setLinking(u)}>{u.identity_id ? "Change person" : "Link person"}</button>
                <button className="quiet" onClick={() => setResetting(u)}>Set password</button>
                {u.id !== me.id && (
                  <button className="quiet" onClick={() => update.mutate({ id: u.id, disabled: !u.disabled })}>
                    {u.disabled ? "Enable" : "Disable"}
                  </button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
      {update.isError && <div className="notice bad">{update.error.message}</div>}
      {setIdentity.isError && <div className="notice bad">{setIdentity.error.message}</div>}
      {linking && (
        <div className="panel">
          <h3>Which person is {linking.username}?</h3>
          <p className="muted">Their reviews and approvals are found through this.</p>
          <PersonPicker onPick={(id) => { setIdentity.mutate({ id: linking.id, identity_id: id }); setLinking(null); }}>
            {linking.identity_id && (
              <li><button type="button" className="quiet" onClick={() => { setIdentity.mutate({ id: linking.id, identity_id: null }); setLinking(null); }}>Nobody</button></li>
            )}
          </PersonPicker>
          <div className="actions" style={{ marginTop: "0.5rem" }}><button type="button" className="quiet" onClick={() => setLinking(null)}>Cancel</button></div>
        </div>
      )}
      {adding && <UserForm onDone={() => setAdding(false)} />}
      {resetting && <PasswordForm user={resetting} onDone={() => setResetting(null)} />}
    </>
  );
}

function EmailCell({ user }: { user: UserRow }) {
  const update = useUpdateUser();
  const [editing, setEditing] = useState<string | null>(null);
  if (editing !== null) {
    return (
      <form className="actions-inline" onSubmit={(e) => { e.preventDefault(); update.mutate({ id: user.id, email: editing }, { onSuccess: () => setEditing(null) }); }}>
        <input type="email" value={editing} onChange={(e) => setEditing(e.target.value)} placeholder="name@example.com" autoFocus />
        <button type="submit" className="small-button" disabled={update.isPending}>Save</button>
        <button type="button" className="quiet small-button" onClick={() => setEditing(null)}>Back</button>
      </form>
    );
  }
  return (
    <>
      {user.email ?? (user.identity_id ? <span title="Their person's email is used">via their person</span> : "—")}{" "}
      <button type="button" className="quiet small-button" onClick={() => setEditing(user.email ?? "")}>Edit</button>
    </>
  );
}

function Notifications() {
  const config = useAuthConfig();
  const q = useNotifications(100);
  if (q.isPending) return <Loading what="notifications" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <>
      <p className="muted" style={{ maxWidth: "var(--measure)" }}>
        Whomay tells reviewers, approvers and owners when something waits on them, and requesters how it went.
        {config.data?.mail
          ? " Mail is configured, so these go out by email."
          : <> Mail is <b>not configured</b>: set <code>WHOMAY_SMTP_URL</code>, <code>WHOMAY_MAIL_FROM</code> and <code>WHOMAY_BASE_URL</code> for the server and these will be sent. Until then they are recorded here and marked skipped.</>}
      </p>
      <TableWrap>
        <thead>
          <tr><th>To</th><th>Subject</th><th>About</th><th>Status</th><th className="when">When</th></tr>
        </thead>
        <tbody>
          {q.data.length === 0 && <EmptyRow cols={5}>Nothing has needed telling anyone yet.</EmptyRow>}
          {q.data.map((n) => (
            <tr key={n.id}>
              <td>{n.to_name ?? n.to_email}<div className="muted small">{n.to_email}</div></td>
              <td>{n.path ? <Link to={n.path}>{n.subject}</Link> : n.subject}<div className="muted small" style={{ maxWidth: "36rem" }}>{n.body}</div></td>
              <td className="muted small">{KIND[n.kind] ?? n.kind}</td>
              <td>
                <StatusPill status={n.status} />
                {n.error && <div className="muted small">{n.error}</div>}
              </td>
              <td className="when"><TimeAgo at={n.sent_at ?? n.created_at} /></td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
    </>
  );
}

const KIND: Record<string, string> = {
  review_assigned: "Review to do",
  request_awaiting: "Approval wanted",
  request_decided: "Request settled",
  leaver_assigned: "Leaver's access",
};

function UserForm({ onDone }: { onDone: () => void }) {
  const [username, setUsername] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [password, setPassword] = useState("");
  const [role, setRole] = useState<Role>("viewer");
  const create = useCreateUser();
  return (
    <form
      className="form panel"
      onSubmit={(e) => {
        e.preventDefault();
        create.mutate({ username, display_name: displayName, password, role }, { onSuccess: onDone });
      }}
    >
      <h3>Add a user</h3>
      <label>Username<input type="text" value={username} onChange={(e) => setUsername(e.target.value)} required autoComplete="off" /></label>
      <label>Name<input type="text" value={displayName} onChange={(e) => setDisplayName(e.target.value)} /></label>
      <label>Password<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} required minLength={10} autoComplete="new-password" /><span className="hint">At least 10 characters.</span></label>
      <label>Role<select value={role} onChange={(e) => setRole(e.target.value as Role)}><option value="viewer">Viewer: read everything</option><option value="admin">Admin: also run syncs, manage systems and users</option></select></label>
      {create.isError && <div className="notice bad">{create.error.message}</div>}
      <div className="actions">
        <button type="submit" disabled={create.isPending}>Add user</button>
        <button type="button" className="quiet" onClick={onDone}>Cancel</button>
      </div>
    </form>
  );
}

function PasswordForm({ user, onDone }: { user: UserRow; onDone: () => void }) {
  const [password, setPassword] = useState("");
  const update = useUpdateUser();
  return (
    <form
      className="form panel"
      onSubmit={(e) => {
        e.preventDefault();
        update.mutate({ id: user.id, password }, { onSuccess: onDone });
      }}
    >
      <h3>Set a new password for {user.username}</h3>
      <label>New password<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} required minLength={10} autoComplete="new-password" /><span className="hint">They are signed out everywhere when it changes.</span></label>
      {update.isError && <div className="notice bad">{update.error.message}</div>}
      <div className="actions">
        <button type="submit" disabled={update.isPending}>Set password</button>
        <button type="button" className="quiet" onClick={onDone}>Cancel</button>
      </div>
    </form>
  );
}

// ---- own account ----

function OwnAccount({ user }: { user: UserRow }) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const change = useChangePassword();
  return (
    <form
      className="form panel"
      onSubmit={(e) => {
        e.preventDefault();
        change.mutate({ current_password: current, new_password: next }, { onSuccess: () => { setCurrent(""); setNext(""); } });
      }}
    >
      <h3>Change your password</h3>
      <p className="muted">
        Signed in as <b>{user.username}</b> ({user.role}).
        {user.identity_id ? <> You are <Link to={`/people/${user.identity_id}`}>{user.identity_name}</Link>.</> : " Not linked to a person yet; an admin can do that under Users."}
        {user.sso && " You sign in through the identity provider; a password here is only a fallback."}
      </p>
      <label>Current password<input type="password" value={current} onChange={(e) => setCurrent(e.target.value)} required autoComplete="current-password" /></label>
      <label>New password<input type="password" value={next} onChange={(e) => setNext(e.target.value)} required minLength={10} autoComplete="new-password" /></label>
      {change.isError && <div className="notice bad">{change.error.message === "sign in required" ? "Current password is wrong." : change.error.message}</div>}
      {change.isSuccess && <div className="notice">Password changed.</div>}
      <div className="actions"><button type="submit" disabled={change.isPending}>Change password</button></div>
    </form>
  );
}
