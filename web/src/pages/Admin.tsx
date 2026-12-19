import { useState, type FormEvent } from "react";
import { Link, NavLink, useSearchParams } from "react-router";
import {
  type ConnectorEntry,
  type ConnectorInput,
  type ConnectorPaste,
  type ConnectorSetting,
  type ConnectorType,
  type GroupInput,
  type GroupRow,
  isAdmin,
  isStale,
  type MailSecurity,
  type OidcAuthMethod,
  type Role,
  type SettingKind,
  type SettingsPatch,
  type SettingStatus,
  type SettingsView,
  type SupportState,
  type SystemInput,
  type SystemSummary,
  useAddGroupMember,
  useAuthConfig,
  useChangePassword,
  useConnectorCheck,
  useConnectors,
  useCreateUser,
  useDeleteConnector,
  useDeleteGroup,
  useDeleteSystem,
  useGroupMembers,
  useGroups,
  useMe,
  useNotifications,
  useRemovalPreview,
  useRemoveGroupMember,
  type UserRow,
  useSaveConnector,
  useSaveGroup,
  useSaveSettings,
  useSaveSystem,
  useSaveSystemSettings,
  useSettings,
  useSetUserIdentity,
  useStartSync,
  useSupport,
  useSupportAction,
  useSystems,
  useSystemSettings,
  useTestMail,
  useTestOidc,
  useUpdateUser,
  useUsers,
} from "../api/client";
import { PersonPicker } from "../components/PersonPicker";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";
import { schedule } from "./Home";

const TABS = [
  ["sources", "Sources"],
  ["connectors", "Connectors"],
  ["users", "Users"],
  ["groups", "Groups"],
  ["mail", "Notifications"],
  ["settings", "Settings"],
  ["account", "Your account"],
] as const;

export function AdminPage({ user }: { user: UserRow }) {
  const [params] = useSearchParams();
  const tab = params.get("tab") ?? (isAdmin(user) ? "sources" : "account");
  const admin = isAdmin(user);
  return (
    <>
      <div className="page-head">
        <div>
          <h1>{admin ? "Admin" : "Your account"}</h1>
          <p className="subtitle">{admin ? "The sources whomay reads, the connectors that reach them, who may sign in, how the console is reached, and your own account." : "Change your password."}</p>
        </div>
      </div>
      {admin && <SupportIntro />}
      {admin && <SupportLinks />}
      {admin && (
        <nav className="tabs" aria-label="Sections">
          {TABS.map(([key, label]) => (
            <NavLink key={key} to={`/admin?tab=${key}`} className={key === tab ? "active" : ""}>{label}</NavLink>
          ))}
        </nav>
      )}
      {admin && (tab === "sources" || tab === "systems") && <Systems />}
      {admin && tab === "connectors" && <Connectors />}
      {admin && tab === "users" && <Users me={user} />}
      {admin && tab === "groups" && <Groups />}
      {admin && tab === "mail" && <Notifications />}
      {admin && tab === "settings" && <SettingsTab />}
      {(tab === "account" || !admin) && <OwnAccount user={user} />}
    </>
  );
}

// ---- sources (the system table) ----

const INTERVALS: [string, number | null][] = [
  ["Manual only", null],
  ["Every 15 minutes", 900],
  ["Every hour", 3600],
  ["Every 6 hours", 21600],
  ["Every day", 86400],
];

type BatonConfig = { binary?: string; args?: string[]; env_prefix?: string | null };

/** The dropdown's entry for a connector whomay has no type for. */
const OTHER = "other";

function batonOf(s: SystemSummary | null): BatonConfig {
  const c = (s?.config ?? {}) as { baton?: BatonConfig };
  return c.baton ?? {};
}

function patternOf(s: SystemSummary | null): string {
  const c = (s?.config ?? {}) as { privileged_pattern?: string };
  return c.privileged_pattern ?? "";
}

function networkTypesOf(s: SystemSummary | null): string {
  const c = (s?.config ?? {}) as { network_types?: string[] };
  return (c.network_types ?? []).join(", ");
}

function basename(binary: string): string {
  return binary.split("/").pop() ?? binary;
}

/** The catalogue type a source runs through, matched on the binary's file name. */
function typeFor(types: ConnectorType[], binary: string | null | undefined): ConnectorType | null {
  if (!binary) return null;
  const base = basename(binary);
  return types.find((t) => basename(t.binary) === base) ?? null;
}

function defaultPrefix(slug: string): string {
  return `${slug.toUpperCase().replace(/[^A-Z0-9]/g, "_")}_`;
}

/** Which of a type's options and switches the stored arguments set, and what is left over. */
function splitArgs(args: string[], settings: ConnectorSetting[]) {
  const values: Record<string, string> = {};
  const flags: Record<string, boolean> = {};
  const rest: string[] = [];
  for (const a of args) {
    const eq = a.indexOf("=");
    const key = eq === -1 ? a : a.slice(0, eq);
    const s = settings.find((x) => x.key === key && (x.kind === "arg" || x.kind === "flag"));
    if (!s) rest.push(a);
    else if (s.kind === "flag") flags[key] = true;
    else values[key] = eq === -1 ? "" : a.slice(eq + 1);
  }
  return { values, flags, rest };
}

function Systems() {
  const q = useSystems();
  const connectors = useConnectors();
  const [editing, setEditing] = useState<SystemSummary | null | "new">(null);
  if (q.isPending || connectors.isPending) return <Loading what="sources" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  if (connectors.isError) return <ErrorNotice error={connectors.error} />;
  const catalogue = connectors.data.map((e) => e.connector);
  return (
    <>
      <p className="lede">
        A source is a connector and what it observes: the accounts, groups, roles and applications of one place. Apps, under their own tab in the top bar, are what people get access to; a source is how whomay sees them.
      </p>
      <div className="toolbar">
        <button onClick={() => setEditing("new")}>Add a source</button>
        <span className="count">{q.data.length} {q.data.length === 1 ? "source" : "sources"}</span>
      </div>
      <TableWrap>
        <thead>
          <tr><th>Source</th><th>Connector</th><th>People source</th><th>May change it</th><th>Schedule</th><th>Last sync</th><th></th></tr>
        </thead>
        <tbody>
          {q.data.length === 0 && (
            <EmptyRow cols={7}>
              Nothing is connected yet. Add a source, or from the command line:
              <pre><code>whomay-server sync --source jumpcloud --name JumpCloud --connector baton-jumpcloud</code></pre>
            </EmptyRow>
          )}
          {q.data.map((s) => {
            const binary = batonOf(s).binary ?? s.connector;
            const type = typeFor(catalogue, binary);
            return (
              <tr key={s.id}>
                <td><Link to={`/sources/${s.slug}`}>{s.name}</Link> <span className="muted">({s.slug})</span></td>
                <td>
                  {type ? type.name : <span className="muted">{binary ?? "—"}</span>} <Readiness system={s} />
                </td>
                <td>{s.identity_source ? "Yes" : <span className="muted">No</span>}</td>
                <td>{s.provisioning ? "Yes" : <span className="muted">No</span>}</td>
                <td className="muted">{schedule(s.sync_interval_secs)}</td>
                <td>
                  {isStale(s) ? <StatusPill status="stale" /> : <StatusPill status={s.last_sync?.status} />}{" "}
                  {s.last_sync && <TimeAgo at={s.last_sync.finished_at ?? s.last_sync.started_at} />}
                </td>
                <td className="num actions-inline">
                  <SyncNow source={s} />
                  <button className="quiet" onClick={() => setEditing(s)}>Edit</button>
                </td>
              </tr>
            );
          })}
        </tbody>
      </TableWrap>
      {editing !== null && (
        <SystemForm
          key={editing === "new" ? "new" : editing.id}
          existing={editing === "new" ? null : editing}
          types={connectors.data}
          onDone={() => setEditing(null)}
        />
      )}
    </>
  );
}

function SyncNow({ source }: { source: SystemSummary }) {
  const start = useStartSync(source.slug);
  const running = source.last_sync?.status === "running" || start.isPending;
  return (
    <button className="quiet" disabled={running} onClick={() => start.mutate()}>
      {running ? "Syncing…" : "Sync now"}
    </button>
  );
}

/** Whether a source's connector can run: the binary is present and its required settings are set. */
function Readiness({ system }: { system: SystemSummary }) {
  const baton = batonOf(system);
  const binary = baton.binary ?? system.connector ?? "";
  const check = useConnectorCheck(binary, system.slug, baton.env_prefix ?? null);
  if (!binary || check.isPending || check.isError) return null;
  const c = check.data;
  if (!c.installed) return <span className="pill bad" title={`${binary} was not found on the server`}>Binary missing</span>;
  if (c.missing.length > 0) {
    return (
      <span className="pill warn" title={c.missing.map((k) => c.prefix + k).join(", ")}>
        Missing {c.missing.length === 1 ? "a setting" : `${c.missing.length} settings`}
      </span>
    );
  }
  return <span className="pill ok" title={c.version ? `${binary} ${c.version}` : binary}>Ready</span>;
}

/** Something to copy to the provider: a manifest, a policy, a scope list. */
function Paste({ paste }: { paste: ConnectorPaste }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="paste">
      <div className="actions-inline">
        <span className="label">{paste.label}</span>
        <button
          type="button"
          className="quiet small-button"
          onClick={() => {
            void navigator.clipboard.writeText(paste.text).then(() => {
              setCopied(true);
              setTimeout(() => setCopied(false), 1500);
            });
          }}
        >
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <pre><code>{paste.text}</code></pre>
    </div>
  );
}

function EnvState({ status, required }: { status: SettingStatus | undefined; required: boolean }) {
  if (!status) return <span className="pill">Checking</span>;
  if (status.set) return <span className="pill ok">{status.source === "environment" ? "Set in the environment" : "Set"}</span>;
  return <span className={`pill ${required ? "bad" : ""}`}>{required ? "Missing" : "Not set"}</span>;
}

function SystemForm({ existing, types, onDone }: { existing: SystemSummary | null; types: ConnectorEntry[]; onDone: () => void }) {
  const catalogue = types.map((t) => t.connector);
  const baton = batonOf(existing);
  const initialType = existing ? typeFor(catalogue, baton.binary ?? existing.connector) : (catalogue[0] ?? null);
  const initialSplit = splitArgs(baton.args ?? [], initialType?.settings ?? []);
  const existingConfig = (existing?.config ?? {}) as Record<string, unknown>;

  const [typeSlug, setTypeSlug] = useState<string>(initialType?.slug ?? OTHER);
  const [slug, setSlug] = useState(existing?.slug ?? initialType?.slug ?? "");
  const [name, setName] = useState(existing?.name ?? initialType?.name ?? "");
  const [otherBinary, setOtherBinary] = useState(initialType ? "" : (baton.binary ?? existing?.connector ?? ""));
  const [values, setValues] = useState<Record<string, string>>(initialSplit.values);
  const [flags, setFlags] = useState<Record<string, boolean>>(initialSplit.flags);
  const [rest, setRest] = useState(initialSplit.rest.join("\n"));
  const [toggles, setToggles] = useState<Record<string, boolean>>(() =>
    Object.fromEntries((initialType?.settings ?? []).filter((s) => s.kind === "config").map((s) => [s.key, existingConfig[s.key] !== false])),
  );
  const [envPrefix, setEnvPrefix] = useState(baton.env_prefix ?? "");
  const [identitySource, setIdentitySource] = useState(existing?.identity_source ?? false);
  const [provisioning, setProvisioning] = useState(existing?.provisioning ?? false);
  const [pattern, setPattern] = useState(patternOf(existing));
  const [networkTypes, setNetworkTypes] = useState(networkTypesOf(existing));
  const [interval, setInterval] = useState<number | null>(existing?.sync_interval_secs ?? null);
  const [advanced, setAdvanced] = useState(Boolean(baton.env_prefix) || initialSplit.rest.length > 0);
  const [deleting, setDeleting] = useState(false);
  /// Connector variables typed here: a value sets, null clears, absent keeps.
  const [secretChanges, setSecretChanges] = useState<Record<string, string | null>>({});
  const held = useSystemSettings(existing?.slug ?? null);
  const save = useSaveSystem();
  const saveSecrets = useSaveSystemSettings();

  const type = catalogue.find((t) => t.slug === typeSlug) ?? null;
  // A source registered with a full path keeps it while its type is unchanged.
  const binary = type ? (type.slug === initialType?.slug && baton.binary ? baton.binary : type.binary) : otherBinary.trim();
  const prefix = envPrefix || defaultPrefix(slug);
  const check = useConnectorCheck(binary, slug, envPrefix || null);
  const settings = type?.settings ?? [];
  const envSettings = settings.filter((s) => s.kind === "secret" || s.kind === "env");
  const status = (key: string) => check.data?.settings.find((s) => s.key === key);

  const chooseType = (next: string) => {
    const t = catalogue.find((x) => x.slug === next) ?? null;
    setTypeSlug(next);
    // A new source takes the connector's name until the admin types one.
    if (!existing && (slug === "" || slug === type?.slug)) setSlug(t?.slug ?? "");
    if (!existing && (name === "" || name === type?.name)) setName(t?.name ?? "");
    setValues({});
    setFlags({});
    setToggles(Object.fromEntries((t?.settings ?? []).filter((s) => s.kind === "config").map((s) => [s.key, true])));
    if (t && !t.provisioning) setProvisioning(false);
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const args = [
      ...settings.filter((s) => s.kind === "arg" && (values[s.key] ?? "").trim()).map((s) => `${s.key}=${values[s.key].trim()}`),
      ...settings.filter((s) => s.kind === "flag" && flags[s.key]).map((s) => s.key),
      ...rest.split("\n").map((a) => a.trim()).filter(Boolean),
    ];
    const config: Record<string, unknown> = {
      baton: { binary, args, env_prefix: envPrefix || null },
      ...(pattern.trim() ? { privileged_pattern: pattern.trim() } : {}),
      ...(networkTypes.trim() ? { network_types: networkTypes.split(",").map((t) => t.trim()).filter(Boolean) } : {}),
    };
    for (const s of settings) if (s.kind === "config") config[s.key] = toggles[s.key] ?? true;
    const input: SystemInput = {
      slug,
      name,
      connector: basename(binary),
      config,
      identity_source: identitySource,
      provisioning,
      sync_interval_secs: interval,
    };
    save.mutate(
      { existing: existing !== null, input },
      {
        onSuccess: (row) => {
          const values = Object.fromEntries(Object.entries(secretChanges).filter(([, v]) => v !== ""));
          if (Object.keys(values).length === 0) return onDone();
          saveSecrets.mutate({ slug: row.slug, values }, { onSuccess: onDone });
        },
      },
    );
  };

  const heldValue = (key: string) => held.data?.find((h) => h.key === key);

  return (
    <form className="form panel" onSubmit={submit}>
      <h3>{existing ? `Edit ${existing.name}` : "Add a system"}</h3>
      <label>
        Connector
        <select value={typeSlug} onChange={(e) => chooseType(e.target.value)}>
          {types.map((t) => (
            <option key={t.connector.slug} value={t.connector.slug}>{t.connector.name}{t.installed ? "" : " (not installed)"}</option>
          ))}
          <option value={OTHER}>Another Baton connector</option>
        </select>
        {type && (
          <span className="hint">
            {type.description}
            {type.docs_url && <> <a href={type.docs_url} target="_blank" rel="noreferrer">Connector documentation</a>.</>}
          </span>
        )}
      </label>
      {type && (type.setup.length > 0 || type.pastes.length > 0) && (
        <details className="setup" open={existing === null}>
          <summary>How to set this up at {type.name}</summary>
          {type.setup.length > 0 && <ol>{type.setup.map((step, i) => <li key={i}>{step}</li>)}</ol>}
          {type.pastes.map((p) => <Paste key={p.label} paste={p} />)}
          {type.docs_url && <p className="hint">The connector's own documentation: <a href={type.docs_url} target="_blank" rel="noreferrer">{type.docs_url}</a></p>}
        </details>
      )}
      {type?.notes && <div className="notice small">{type.notes}</div>}
      {!type && (
        <label>
          Connector binary
          <input type="text" value={otherBinary} onChange={(e) => setOtherBinary(e.target.value)} required placeholder="baton-github" />
          <span className="hint">A Baton connector on the server's PATH, or a full path. Define it under Connectors to get a form for its settings.</span>
        </label>
      )}
      <label>
        Slug
        <input type="text" value={slug} onChange={(e) => setSlug(e.target.value)} disabled={existing !== null} required pattern="[a-z0-9_-]+" placeholder={type?.slug ?? "github"} />
      </label>
      <label>
        Name
        <input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder={type?.name ?? "GitHub"} />
      </label>
      {(envSettings.length > 0 || !type) && (
        <div className="settings">
          <span className="label">What the connector needs</span>
          <span className="hint">Stored encrypted under the server's key; a secret is never shown again. Or set the variable in the server's environment, which counts the same.</span>
          {envSettings.map((s) => {
            const st = status(s.key);
            const current = heldValue(s.key);
            const pending = secretChanges[s.key];
            const clearing = pending === null;
            return (
              <div key={s.key} className="env-setting">
                <div style={{ flex: 1 }}>
                  <span>{s.label}{!s.required && <span className="muted"> (optional)</span>}</span>
                  {s.help && <div className="hint">{s.help}</div>}
                  <input
                    type={s.kind === "secret" ? "password" : "text"}
                    autoComplete="off"
                    value={clearing ? "" : (pending ?? (s.kind === "env" ? (current?.value ?? "") : ""))}
                    disabled={clearing}
                    onChange={(e) => setSecretChanges({ ...secretChanges, [s.key]: e.target.value })}
                    placeholder={st?.source === "console" && s.kind === "secret" ? "Leave empty to keep the current one" : st?.source === "environment" ? `Set as ${prefix}${s.key} in the environment` : s.placeholder ?? ""}
                  />
                  <div className="hint small">
                    <code>{prefix}{s.key}</code>
                    {st?.source === "console" && (
                      <> <label className="inline check small"><input type="checkbox" checked={clearing} onChange={(e) => setSecretChanges({ ...secretChanges, [s.key]: e.target.checked ? null : "" })} /> Clear it</label></>
                    )}
                  </div>
                </div>
                <EnvState status={st} required={Boolean(s.required)} />
              </div>
            );
          })}
          {!type && !slug && <span className="hint">Give the source a slug to see which variables are set for it.</span>}
          {!type && slug && check.data && (
            <span className="hint">
              {check.data.present.length > 0
                ? <>Set for it: {check.data.present.map((k, i) => <span key={k}>{i > 0 && ", "}<code>{k}</code></span>)}. Define the connector under Connectors to enter values here.</>
                : <>Nothing is set for it yet. Define the connector under Connectors to enter values here, or set <code>{prefix}BATON_…</code> in the environment.</>}
            </span>
          )}
        </div>
      )}
      {binary && check.data && !check.data.installed && (
        <div className="notice warn small">{binary} was not found on the server. Syncs will fail until it is.</div>
      )}
      {settings.filter((s) => s.kind === "arg").map((s) => (
        <label key={s.key}>
          {s.label}{!s.required && <span className="muted"> (optional)</span>}
          <input type="text" value={values[s.key] ?? ""} onChange={(e) => setValues({ ...values, [s.key]: e.target.value })} placeholder={s.placeholder ?? ""} required={Boolean(s.required)} />
          {s.help && <span className="hint">{s.help}</span>}
        </label>
      ))}
      {settings.filter((s) => s.kind === "flag" || s.kind === "config").map((s) => (
        <label key={s.key} className="check">
          <input
            type="checkbox"
            checked={s.kind === "flag" ? Boolean(flags[s.key]) : (toggles[s.key] ?? true)}
            onChange={(e) => (s.kind === "flag" ? setFlags({ ...flags, [s.key]: e.target.checked }) : setToggles({ ...toggles, [s.key]: e.target.checked }))}
          />
          <span>{s.label}{s.help && <span className="hint block">{s.help}</span>}</span>
        </label>
      ))}
      <label className="check">
        <input type="checkbox" checked={identitySource} onChange={(e) => setIdentitySource(e.target.checked)} />
        <span>People source: accounts here create and maintain people{type && !type.identity_source && <span className="hint block">Unusual for this connector.</span>}</span>
      </label>
      <label className="check">
        <input type="checkbox" checked={provisioning} disabled={type !== null && !type.provisioning} onChange={(e) => setProvisioning(e.target.checked)} />
        <span>
          Whomay may make changes here: grant approved requests and revoke what reviews remove
          {type && !type.provisioning && <span className="hint block">This connector is read-only.</span>}
        </span>
      </label>
      <label>
        Privileged account pattern
        <input type="text" value={pattern} onChange={(e) => setPattern(e.target.value)} placeholder={"\\+[^@\\s]*admin[^@\\s]*(@|$)"} />
        <span className="hint">A regular expression matched against each account's login, email and name. Matching accounts are privileged: they join the person behind the regular account instead of making a person. Empty uses the default, a plus tag containing “admin”.</span>
      </label>
      <label>
        Network resource types
        <input type="text" value={networkTypes} onChange={(e) => setNetworkTypes(e.target.value)} placeholder="knoc, segment" />
        <span className="hint">Resource type slugs of this source whose grants mean "may connect" rather than "may log in": a knoc, a VPN network, a zero-trust segment. Connectors Sol1 writes mark their own; name them here for any other. Comma-separated.</span>
      </label>
      <label>
        Schedule
        <select value={interval ?? ""} onChange={(e) => setInterval(e.target.value ? Number(e.target.value) : null)}>
          {INTERVALS.map(([label, secs]) => <option key={label} value={secs ?? ""}>{label}</option>)}
        </select>
      </label>
      <div>
        <button type="button" className="quiet" onClick={() => setAdvanced((a) => !a)}>{advanced ? "Hide advanced settings" : "Advanced settings"}</button>
      </div>
      {advanced && (
        <>
          <label>
            Extra arguments, one per line
            <textarea value={rest} onChange={(e) => setRest(e.target.value)} rows={2} placeholder="--some-flag=value" />
          </label>
          <label>
            Environment prefix
            <input type="text" value={envPrefix} onChange={(e) => setEnvPrefix(e.target.value)} placeholder={defaultPrefix(slug)} />
            <span className="hint">Variables for this source start with this: <code>{prefix}BATON_X</code> reaches the connector as <code>BATON_X</code>.</span>
          </label>
        </>
      )}
      {save.isError && <div className="notice bad">{save.error.message}</div>}
      {saveSecrets.isError && <div className="notice bad">The source was saved, but not its variables: {saveSecrets.error.message}</div>}
      <div className="actions">
        <button type="submit" disabled={save.isPending || saveSecrets.isPending}>{existing ? "Save changes" : "Add source"}</button>
        <button type="button" className="quiet" onClick={onDone}>Cancel</button>
        {existing && !deleting && (
          <button type="button" className="quiet danger" style={{ marginLeft: "auto" }} onClick={() => setDeleting(true)}>Delete source</button>
        )}
      </div>
      {existing && deleting && <DeleteSystem system={existing} onDone={onDone} onCancel={() => setDeleting(false)} />}
    </form>
  );
}

/** Deleting a source takes everything known through it; the admin types its slug to say so. */
function DeleteSystem({ system, onDone, onCancel }: { system: SystemSummary; onDone: () => void; onCancel: () => void }) {
  const preview = useRemovalPreview(system.slug);
  const remove = useDeleteSystem();
  const [typed, setTyped] = useState("");
  const confirmed = typed.trim() === system.slug;
  const n = (v: number, one: string, many: string) => `${v.toLocaleString()} ${v === 1 ? one : many}`;
  return (
    <div className="danger-zone">
      <h3>Delete {system.name}?</h3>
      {preview.isPending && <Loading what="what this would remove" />}
      {preview.isError && <ErrorNotice error={preview.error} />}
      {preview.data && (
        <p>
          This removes everything whomay knows through it: {n(preview.data.accounts, "account", "accounts")}, {n(preview.data.resources, "resource", "resources")} and {n(preview.data.grants, "grant", "grants")}, with every sync run.
          {(preview.data.review_items > 0 || preview.data.leaver_items > 0 || preview.data.requests > 0 || preview.data.campaigns > 0) && (
            <> It also takes {n(preview.data.review_items, "review item", "review items")}, {n(preview.data.leaver_items, "leaver item", "leaver items")}, {n(preview.data.requests, "request", "requests")} and {n(preview.data.campaigns, "campaign scoped to it", "campaigns scoped to it")}.</>
          )}
          {preview.data.people > 0 && (
            <> It also removes the <b>{n(preview.data.people, "person", "people")}</b> it created, so their accounts elsewhere become accounts with no person, their reporting lines go, and logins linked to them are unlinked.</>
          )}
          {" "}Nothing brings it back except a new sync, which starts from nothing. The deletion is written to the audit log.
        </p>
      )}
      <label>
        <span>Type the system's slug, <code>{system.slug}</code>, to confirm</span>
        <input type="text" value={typed} onChange={(e) => setTyped(e.target.value)} autoComplete="off" placeholder={system.slug} aria-label="Confirmation" />
      </label>
      {remove.isError && <div className="notice bad">{remove.error.message}</div>}
      <div className="actions">
        <button type="button" className="danger" disabled={!confirmed || remove.isPending || preview.isPending} onClick={() => remove.mutate({ slug: system.slug, confirm: typed.trim() }, { onSuccess: onDone })}>
          {remove.isPending ? "Deleting…" : `Delete ${system.name}`}
        </button>
        <button type="button" className="quiet" onClick={onCancel}>Keep it</button>
      </div>
    </div>
  );
}

// ---- connectors ----

function Connectors() {
  const q = useConnectors();
  const [editing, setEditing] = useState<ConnectorEntry | null | "new">(null);
  if (q.isPending) return <Loading what="connectors" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <>
      <p className="lede">
        What whomay can connect to. The built-in connectors ship in the image; define a type for any other Baton connector so sources that use it get a proper form. A type never holds a secret, only the names of the variables that do.
      </p>
      <div className="toolbar">
        <button onClick={() => setEditing("new")}>Define a connector</button>
        <span className="count">{q.data.length} connectors</span>
      </div>
      <TableWrap>
        <thead>
          <tr><th>Connector</th><th>Binary</th><th>Installed</th><th>Needs</th><th>Used by</th><th></th></tr>
        </thead>
        <tbody>
          {q.data.map((e) => {
            const env = e.connector.settings.filter((s) => s.kind === "secret" || s.kind === "env");
            return (
              <tr key={e.connector.slug}>
                <td>
                  {e.connector.name}{e.connector.builtin && <> <span className="pill">Built in</span></>}
                  <div className="muted small">{e.connector.description}</div>
                </td>
                <td><code>{e.connector.binary}</code></td>
                <td>
                  {e.installed
                    ? <span className="pill ok" title={e.path ?? undefined}>{e.version ?? "Found"}</span>
                    : <span className="pill bad">Not found</span>}
                </td>
                <td className="small">
                  {env.length === 0 && <span className="muted">Nothing</span>}
                  {env.map((s) => <div key={s.key}><code>{s.key}</code>{!s.required && <span className="muted"> optional</span>}</div>)}
                </td>
                <td>
                  {e.systems.length === 0 && <span className="muted">—</span>}
                  {e.systems.map((s, i) => <span key={s.slug}>{i > 0 && ", "}<Link to={`/sources/${s.slug}`}>{s.name}</Link></span>)}
                </td>
                <td className="num">{!e.connector.builtin && <button className="quiet" onClick={() => setEditing(e)}>Edit</button>}</td>
              </tr>
            );
          })}
        </tbody>
      </TableWrap>
      {editing !== null && (
        <ConnectorForm
          key={editing === "new" ? "new" : editing.connector.slug}
          existing={editing === "new" ? null : editing.connector}
          onDone={() => setEditing(null)}
        />
      )}
    </>
  );
}

const KINDS: [SettingKind, string][] = [
  ["secret", "Secret in the environment"],
  ["env", "Setting in the environment"],
  ["arg", "Command-line option"],
  ["flag", "Command-line switch"],
  ["config", "Whomay config switch"],
];

function blankSetting(kind: SettingKind): ConnectorSetting {
  return { key: "", label: "", kind, required: false, help: null, placeholder: null };
}

function ConnectorForm({ existing, onDone }: { existing: ConnectorType | null; onDone: () => void }) {
  const [slug, setSlug] = useState(existing?.slug ?? "");
  const [name, setName] = useState(existing?.name ?? "");
  const [binary, setBinary] = useState(existing?.binary ?? "baton-");
  const [description, setDescription] = useState(existing?.description ?? "");
  const [docs, setDocs] = useState(existing?.docs_url ?? "");
  const [notes, setNotes] = useState(existing?.notes ?? "");
  const [identitySource, setIdentitySource] = useState(existing?.identity_source ?? true);
  const [provisioning, setProvisioning] = useState(existing?.provisioning ?? false);
  const [settings, setSettings] = useState<ConnectorSetting[]>(
    existing?.settings ?? [{ ...blankSetting("secret"), key: "BATON_API_KEY", label: "API key", required: true }],
  );
  const [setup, setSetup] = useState((existing?.setup ?? []).join("\n"));
  const [pastes, setPastes] = useState<ConnectorPaste[]>(existing?.pastes ?? []);
  const save = useSaveConnector();
  const remove = useDeleteConnector();
  const id = existing?.id ?? null;
  const update = (i: number, patch: Partial<ConnectorSetting>) => setSettings(settings.map((s, j) => (j === i ? { ...s, ...patch } : s)));

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const input: ConnectorInput = {
      slug,
      name,
      binary,
      description,
      docs_url: docs.trim() || null,
      notes: notes.trim() || null,
      identity_source: identitySource,
      provisioning,
      settings,
      setup: setup.split("\n").map((s) => s.trim()).filter(Boolean),
      pastes: pastes.filter((p) => p.label.trim() && p.text.trim()),
    };
    save.mutate({ id, input }, { onSuccess: onDone });
  };

  return (
    <form className="form panel wide" onSubmit={submit}>
      <h3>{existing ? `Edit ${existing.name}` : "Define a connector"}</h3>
      <label>
        Slug
        <input type="text" value={slug} onChange={(e) => setSlug(e.target.value)} disabled={existing !== null} required pattern="[a-z0-9_-]+" placeholder="github" />
      </label>
      <label>
        Name
        <input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder="GitHub" />
      </label>
      <label>
        Binary
        <input type="text" value={binary} onChange={(e) => setBinary(e.target.value)} required placeholder="baton-github" />
        <span className="hint">On the server's PATH, or a full path. Binaries not in the image are mounted in, or added to an image built on top of whomay's.</span>
      </label>
      <label>
        What it syncs
        <input type="text" value={description} onChange={(e) => setDescription(e.target.value)} placeholder="Organisation members, teams and repository access" />
      </label>
      <label>
        Documentation link
        <input type="url" value={docs} onChange={(e) => setDocs(e.target.value)} placeholder="https://github.com/ConductorOne/baton-github" />
      </label>
      <label className="check">
        <input type="checkbox" checked={identitySource} onChange={(e) => setIdentitySource(e.target.checked)} />
        Can be the source of people
      </label>
      <label className="check">
        <input type="checkbox" checked={provisioning} onChange={(e) => setProvisioning(e.target.checked)} />
        Can grant and revoke
      </label>
      <div className="settings">
        <span className="label">Settings</span>
        <span className="hint">Environment settings are the <code>BATON_UPPER_CASE</code> names the connector reads; options and switches are <code>--flags</code> on its command line.</span>
        {settings.map((s, i) => (
          <div key={i} className="setting-row">
            <input type="text" value={s.key} onChange={(e) => update(i, { key: e.target.value })} aria-label="Key" required placeholder={s.kind === "arg" || s.kind === "flag" ? "--option" : s.kind === "config" ? "key" : "BATON_SOMETHING"} />
            <input type="text" value={s.label} onChange={(e) => update(i, { label: e.target.value })} aria-label="Label" placeholder="Label" />
            <select value={s.kind} onChange={(e) => update(i, { kind: e.target.value as SettingKind })} aria-label="Kind">
              {KINDS.map(([k, l]) => <option key={k} value={k}>{l}</option>)}
            </select>
            <label className="inline check"><input type="checkbox" checked={Boolean(s.required)} onChange={(e) => update(i, { required: e.target.checked })} /> Required</label>
            <button type="button" className="quiet" onClick={() => setSettings(settings.filter((_, j) => j !== i))}>Remove</button>
            <input type="text" className="span" value={s.help ?? ""} onChange={(e) => update(i, { help: e.target.value || null })} aria-label="Help" placeholder="Help for the admin filling it in (optional)" />
          </div>
        ))}
        <div><button type="button" className="quiet" onClick={() => setSettings([...settings, blankSetting("secret")])}>Add a setting</button></div>
      </div>
      <label>
        How to set it up at the provider, one step per line
        <textarea value={setup} onChange={(e) => setSetup(e.target.value)} rows={4} placeholder={"Create an app at the provider\nGrant it read access to users and groups\nCopy its token into the field here"} />
        <span className="hint">Shown to whoever adds a source with this connector.</span>
      </label>
      <div className="settings">
        <span className="label">Things to paste at the provider</span>
        <span className="hint">A manifest, a policy document, a scope list: whatever the provider wants pasted in. Each gets a copy button.</span>
        {pastes.map((p, i) => (
          <div key={i} className="paste-row">
            <input type="text" value={p.label} onChange={(e) => setPastes(pastes.map((x, j) => (j === i ? { ...x, label: e.target.value } : x)))} placeholder="App manifest" aria-label="Label" />
            <textarea value={p.text} onChange={(e) => setPastes(pastes.map((x, j) => (j === i ? { ...x, text: e.target.value } : x)))} rows={6} placeholder="{ ... }" aria-label="Text" />
            <div><button type="button" className="quiet" onClick={() => setPastes(pastes.filter((_, j) => j !== i))}>Remove</button></div>
          </div>
        ))}
        <div><button type="button" className="quiet" onClick={() => setPastes([...pastes, { label: "", text: "" }])}>Add something to paste</button></div>
      </div>
      <label>
        Notes for admins
        <textarea value={notes} onChange={(e) => setNotes(e.target.value)} rows={2} placeholder="Anything to know before relying on it" />
      </label>
      {save.isError && <div className="notice bad">{save.error.message}</div>}
      {remove.isError && <div className="notice bad">{remove.error.message}</div>}
      <div className="actions">
        <button type="submit" disabled={save.isPending}>{existing ? "Save changes" : "Define connector"}</button>
        <button type="button" className="quiet" onClick={onDone}>Cancel</button>
        {id && (
          <button
            type="button"
            className="quiet danger"
            style={{ marginLeft: "auto" }}
            disabled={remove.isPending}
            onClick={() => {
              if (window.confirm(`Remove the ${existing?.name} connector type? Sources using it keep running as a plain Baton connector.`)) remove.mutate(id, { onSuccess: onDone });
            }}
          >
            Remove type
          </button>
        )}
      </div>
    </form>
  );
}

// ---- settings ----

/** Which setting key each form field is, for the "from environment" marks. */
const ENV_KEYS: Record<string, string> = {
  base_url: "base_url",
  mail_host: "mail.host",
  mail_port: "mail.port",
  mail_security: "mail.security",
  mail_username: "mail.username",
  mail_password: "mail.password",
  mail_from: "mail.from",
  oidc_auth_method: "oidc.auth_method",
  oidc_issuer: "oidc.issuer",
  oidc_client_id: "oidc.client_id",
  oidc_client_secret: "oidc.client_secret",
  oidc_name: "oidc.name",
  oidc_auto_create: "oidc.auto_create",
};

function SettingsTab() {
  const q = useSettings();
  if (q.isPending) return <Loading what="settings" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <>
      <SettingsForm key={JSON.stringify(q.data)} current={q.data} />
      <SupportSettings />
    </>
  );
}

// ---- support ----

/** The key field and its button, shared by the intro and the settings. */
function KeyEntry({ onSaved }: { onSaved?: () => void }) {
  const act = useSupportAction();
  const [key, setKey] = useState("");
  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!key.trim()) return;
    act.mutate({ action: "key", key }, { onSuccess: () => { setKey(""); onSaved?.(); } });
  };
  return (
    <form className="key-entry" onSubmit={submit}>
      <input
        value={key}
        onChange={(e) => setKey(e.target.value)}
        placeholder="WHOMAY-…"
        aria-label="Support key"
        spellCheck={false}
        autoComplete="off"
      />
      <button type="submit" disabled={act.isPending || !key.trim()}>Save key</button>
      {act.isError && <span className="notice bad small">{act.error.message}</span>}
    </form>
  );
}

/** Sol1's ask, at the top of Admin until it is answered. */
function SupportIntro() {
  const q = useSupport();
  const act = useSupportAction();
  if (!q.data?.show) return null;
  const s = q.data;
  return (
    <section className="panel support" aria-label="Support whomay">
      <h3>Support whomay</h3>
      <p>
        whomay is free software, built and kept up by Sol1. If it earns its keep here, {s.price} once,
        for this installation, for life, keeps it going. Paying gets you a key; save it below and this box is gone.
      </p>
      <div className="support-row">
        <a className="button" href={s.url} target="_blank" rel="noreferrer">Get a key for {s.price}</a>
        <KeyEntry />
      </div>
      <p className="muted small support-later">
        Not now?{" "}
        <button type="button" className="quiet small-button" disabled={act.isPending} onClick={() => act.mutate({ action: "later" })}>Ask me again in a month</button>
        <button type="button" className="quiet small-button" disabled={act.isPending} onClick={() => act.mutate({ action: "never" })}>Don't ask again</button>
      </p>
    </section>
  );
}

/** One quiet line that stays whatever the answer: help from Sol1, and the way back to paying. */
function SupportLinks() {
  const q = useSupport();
  const act = useSupportAction();
  if (!q.data || q.data.show) return null;
  const s = q.data;
  return (
    <p className="muted small support-links">
      whomay is built and kept up by Sol1.{" "}
      <a href={s.help_url} target="_blank" rel="noreferrer">Get support from Sol1</a>
      {s.status === "supported" ? (
        <>. Thank you for supporting it.</>
      ) : (
        <>
          , or, if whomay earns its keep here,{" "}
          <button type="button" className="linkish" disabled={act.isPending} onClick={() => act.mutate({ action: "ask" })}>pay for it</button>.
        </>
      )}
    </p>
  );
}

function supportLine(s: SupportState): string {
  switch (s.status) {
    case "supported":
      return `Supported. Key ${s.key_id}, issued ${s.issued_on}. Thank you.`;
    case "never":
      return "You chose not to be asked again. A key can still be saved here.";
    case "later":
      return `The ask returns on ${s.snoozed_until ? new Date(s.snoozed_until).toLocaleDateString() : "a later date"}.`;
    default:
      return `Not supported yet. The ask shows at the top of Admin until a key is saved or you choose otherwise.`;
  }
}

/** The same ask, as a setting: see where things stand, enter or remove a key, change the answer. */
function SupportSettings() {
  const q = useSupport();
  const act = useSupportAction();
  if (q.isPending) return null;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const s = q.data;
  return (
    <section className="panel">
      <h3>Support</h3>
      <p className="hint block">
        whomay is free software under the AGPL. Sol1 asks {s.price} once per installation, for life, and gives a
        key in return. The key is checked here, offline; nothing is reported anywhere.
      </p>
      <p>{supportLine(s)}</p>
      {s.key_problem && <p className="notice warn small">The saved key no longer checks out: {s.key_problem}</p>}
      {s.status === "supported" ? (
        <div className="actions-inline">
          <button type="button" className="quiet" disabled={act.isPending} onClick={() => act.mutate({ action: "remove_key" })}>Remove key</button>
        </div>
      ) : (
        <>
          <div className="support-row">
            <a className="button" href={s.url} target="_blank" rel="noreferrer">Get a key for {s.price}</a>
            <KeyEntry />
          </div>
          <div className="actions-inline">
            {s.status !== "ask" && (
              <button type="button" className="quiet" disabled={act.isPending} onClick={() => act.mutate({ action: "ask" })}>Ask again</button>
            )}
            {s.status !== "never" && (
              <button type="button" className="quiet" disabled={act.isPending} onClick={() => act.mutate({ action: "never" })}>Don't ask again</button>
            )}
          </div>
        </>
      )}
    </section>
  );
}

function FromEnv({ current, field }: { current: SettingsView; field: string }) {
  if (!current.from_env.includes(ENV_KEYS[field])) return null;
  return <span className="pill" title="The server's environment sets this; a value saved here replaces it">From the environment</span>;
}

function SecretField({
  label, isSet, value, onChange, clear, onClear, hint, mark,
}: {
  label: string; isSet: boolean; value: string; onChange: (v: string) => void; clear: boolean; onClear: (v: boolean) => void; hint?: string; mark?: React.ReactNode;
}) {
  return (
    <div className="field">
      <span>
        {label} {isSet && !clear ? <span className="pill ok">Set</span> : <span className="pill">Not set</span>} {mark}
      </span>
      <input type="password" autoComplete="new-password" value={value} disabled={clear} onChange={(e) => onChange(e.target.value)} placeholder={isSet ? "Leave empty to keep the current one" : ""} />
      {isSet && (
        <label className="inline check small">
          <input type="checkbox" checked={clear} onChange={(e) => onClear(e.target.checked)} /> Clear it
        </label>
      )}
      {hint && <span className="hint">{hint}</span>}
    </div>
  );
}

function SettingsForm({ current }: { current: SettingsView }) {
  const [baseUrl, setBaseUrl] = useState(current.base_url ?? "");
  const [mailHost, setMailHost] = useState(current.mail_host ?? "");
  const [mailPort, setMailPort] = useState(current.mail_port ? String(current.mail_port) : "");
  const [mailSecurity, setMailSecurity] = useState<MailSecurity>(current.mail_security);
  const [mailUsername, setMailUsername] = useState(current.mail_username ?? "");
  const [mailPassword, setMailPassword] = useState("");
  const [clearMailPassword, setClearMailPassword] = useState(false);
  const [mailFrom, setMailFrom] = useState(current.mail_from ?? "");
  const [issuer, setIssuer] = useState(current.oidc_issuer ?? "");
  const [clientId, setClientId] = useState(current.oidc_client_id ?? "");
  const [clientSecret, setClientSecret] = useState("");
  const [clearClientSecret, setClearClientSecret] = useState(false);
  const [oidcName, setOidcName] = useState(current.oidc_name ?? "");
  const [autoCreate, setAutoCreate] = useState(current.oidc_auto_create);
  const [groupsClaim, setGroupsClaim] = useState(current.oidc_groups_claim);
  const [groupsScope, setGroupsScope] = useState(current.oidc_groups_scope);
  const [requireGroup, setRequireGroup] = useState(current.oidc_require_group);
  const [authMethod, setAuthMethod] = useState<OidcAuthMethod>(current.oidc_auth_method);
  const save = useSaveSettings();
  const testMail = useTestMail();
  const me = useMe();
  const testOidc = useTestOidc();

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const patch: SettingsPatch = {
      base_url: baseUrl.trim() || null,
      mail_host: mailHost.trim() || null,
      mail_port: mailPort.trim() ? Number(mailPort) : null,
      mail_security: mailSecurity,
      mail_username: mailUsername.trim() || null,
      mail_from: mailFrom.trim() || null,
      oidc_issuer: issuer.trim() || null,
      oidc_client_id: clientId.trim() || null,
      oidc_name: oidcName.trim() || null,
      oidc_auto_create: autoCreate,
      oidc_groups_claim: groupsClaim.trim() || null,
      oidc_groups_scope: groupsScope,
      oidc_require_group: requireGroup,
      oidc_auth_method: authMethod,
    };
    if (clearMailPassword) patch.mail_password = null;
    else if (mailPassword) patch.mail_password = mailPassword;
    if (clearClientSecret) patch.oidc_client_secret = null;
    else if (clientSecret) patch.oidc_client_secret = clientSecret;
    save.mutate(patch);
  };

  return (
    <form className="form wide" onSubmit={submit}>
      <p className="lede">
        Where the console lives, how it sends mail, and who signs people in. Secrets are stored encrypted under the server's key and never shown again. Anything the server's environment sets is marked; a value saved here replaces it.
      </p>
      <h2>Console</h2>
      <label>
        <span>Base URL <FromEnv current={current} field="base_url" /></span>
        <input type="url" value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="https://whomay.example.com" />
        <span className="hint">Where people reach the console. Links in email start with it, and the identity provider sends the browser back to it. An https address also marks the session cookie Secure.</span>
      </label>

      <h2>Email</h2>
      <label>
        <span>Mail server <FromEnv current={current} field="mail_host" /></span>
        <input type="text" value={mailHost} onChange={(e) => setMailHost(e.target.value)} placeholder="smtp.example.com" />
        <span className="hint">Empty turns mail off: notifications are recorded under Notifications but not sent.</span>
      </label>
      <div className="row">
        <label>
          <span>Port <FromEnv current={current} field="mail_port" /></span>
          <input type="text" inputMode="numeric" value={mailPort} onChange={(e) => setMailPort(e.target.value.replace(/[^0-9]/g, ""))} placeholder={mailSecurity === "tls" ? "465" : mailSecurity === "start_tls" ? "587" : "25"} />
        </label>
        <label>
          <span>Encryption <FromEnv current={current} field="mail_security" /></span>
          <select value={mailSecurity} onChange={(e) => setMailSecurity(e.target.value as MailSecurity)}>
            <option value="tls">TLS from the start (usually port 465)</option>
            <option value="start_tls">STARTTLS (usually port 587)</option>
            <option value="none">None (a relay on this host)</option>
          </select>
        </label>
      </div>
      <label>
        <span>Username <FromEnv current={current} field="mail_username" /></span>
        <input type="text" autoComplete="off" value={mailUsername} onChange={(e) => setMailUsername(e.target.value)} />
        <span className="hint">Empty when the server takes mail without a login.</span>
      </label>
      <SecretField label="Password" isSet={current.mail_password_set} value={mailPassword} onChange={setMailPassword} clear={clearMailPassword} onClear={setClearMailPassword} mark={<FromEnv current={current} field="mail_password" />} />
      <label>
        <span>From <FromEnv current={current} field="mail_from" /></span>
        <input type="text" value={mailFrom} onChange={(e) => setMailFrom(e.target.value)} placeholder="whomay <whomay@example.com>" />
      </label>
      <div className="actions-inline">
        <button type="button" className="quiet" disabled={!current.mail_configured || testMail.isPending} onClick={() => testMail.mutate()} title={current.mail_configured ? "Sends a test message to your own address with the saved settings" : "Save a mail server and a from address first"}>
          {testMail.isPending ? "Sending…" : "Send me a test message"}
        </button>
        {!current.mail_configured && <span className="muted small">Save settings first: the test uses the saved mail server and From address.</span>}
        {current.mail_configured && me.data && !me.data.email && !me.data.identity_id && (
          <span className="muted small">Your login has no email to send to. Add one under Users.</span>
        )}
        {testMail.isSuccess && <span className="muted small">{testMail.data.detail}</span>}
        {testMail.isError && <span className="attention small">{testMail.error.message}</span>}
      </div>

      <h2>Single sign-on</h2>
      <p className="hint">
        Register whomay at the identity provider as an OpenID Connect app with redirect URI{" "}
        {current.oidc_redirect_url ? <code>{current.oidc_redirect_url}</code> : <>(set the base URL first)</>} and scopes openid, email and profile. Anyone it signs in is matched to a login by subject, then by email; roles stay whomay's.
      </p>
      <label>
        <span>Issuer <FromEnv current={current} field="oidc_issuer" /></span>
        <input type="url" value={issuer} onChange={(e) => setIssuer(e.target.value)} placeholder="https://oauth.id.jumpcloud.com/" />
        <span className="hint">The provider's URL, as it states it; discovery reads <code>.well-known/openid-configuration</code> beneath it. JumpCloud's is <code>https://oauth.id.jumpcloud.com/</code> (its <code>oauth.jumpcloud.com</code> endpoint offers no email or profile).</span>
      </label>
      <label>
        <span>Client id <FromEnv current={current} field="oidc_client_id" /></span>
        <input type="text" autoComplete="off" value={clientId} onChange={(e) => setClientId(e.target.value)} />
      </label>
      <SecretField label="Client secret" isSet={current.oidc_client_secret_set} value={clientSecret} onChange={setClientSecret} clear={clearClientSecret} onClear={setClearClientSecret} mark={<FromEnv current={current} field="oidc_client_secret" />} />
      <label>
        <span>Client authentication <FromEnv current={current} field="oidc_auth_method" /></span>
        <select value={authMethod} onChange={(e) => setAuthMethod(e.target.value as OidcAuthMethod)}>
          <option value="basic">Authorization header (client_secret_basic, the usual default)</option>
          <option value="post">Request body (client_secret_post, JumpCloud's default)</option>
        </select>
        <span className="hint">Must match what the provider's application record says; the provider refuses the other and sign-in fails after the password step.</span>
      </label>
      <label>
        <span>Provider name <FromEnv current={current} field="oidc_name" /></span>
        <input type="text" value={oidcName} onChange={(e) => setOidcName(e.target.value)} placeholder="JumpCloud" />
        <span className="hint">The button says "Sign in with {oidcName.trim() || "single sign-on"}".</span>
      </label>
      <label className="check">
        <input type="checkbox" checked={autoCreate} onChange={(e) => setAutoCreate(e.target.checked)} />
        <span>Make a viewer login for anyone the provider signs in <FromEnv current={current} field="oidc_auto_create" /><span className="hint block">Who may use whomay is then the provider's application assignment, plus the group requirement below. The login is tied to their person when the people source knows the email, else an admin ties it later under Users. Off: only logins that already exist, matched by subject or email.</span></span>
      </label>
      <label>
        Groups claim
        <input type="text" value={groupsClaim} onChange={(e) => setGroupsClaim(e.target.value)} placeholder="groups" />
        <span className="hint">The claim in the ID token that lists the person's groups. Map each name to a whomay group under Groups; membership follows every sign-in.</span>
      </label>
      <label className="check">
        <input type="checkbox" checked={groupsScope} onChange={(e) => setGroupsScope(e.target.checked)} />
        <span>Ask the provider for the groups scope<span className="hint block">JumpCloud and Okta send groups only when asked. Entra puts them in the token on its own and rejects the scope, so turn this off there.</span></span>
      </label>
      <label className="check">
        <input type="checkbox" checked={requireGroup} onChange={(e) => setRequireGroup(e.target.checked)} />
        <span>Only let in people one of the groups maps<span className="hint block">Everyone else is turned away at sign-in, whether or not a login exists for them.</span></span>
      </label>
      <div className="actions-inline">
        <button type="button" className="quiet" disabled={!current.oidc_configured || testOidc.isPending} onClick={() => testOidc.mutate()} title={current.oidc_configured ? "Asks the provider for its configuration with the saved settings" : "Save an issuer, client id, client secret and base URL first"}>
          {testOidc.isPending ? "Checking…" : "Check the provider"}
        </button>
        {testOidc.isSuccess && <span className="muted small">{testOidc.data.detail}</span>}
        {testOidc.isError && <span className="attention small">{testOidc.error.message}</span>}
      </div>

      {save.isError && <div className="notice bad">{save.error.message}</div>}
      {save.isSuccess && <div className="notice">Saved. Mail and sign-in use the new settings from now on.</div>}
      <div className="actions">
        <button type="submit" disabled={save.isPending}>Save settings</button>
      </div>
    </form>
  );
}

// ---- groups ----

const ROLE_LABEL: Record<Role, string> = { admin: "Admin", operator: "Operator", viewer: "Viewer" };
const ROLE_HELP: Record<Role, string> = {
  admin: "configures whomay: settings, sources, connectors, users and groups",
  operator: "runs governance: syncs, reviews, requests, leaver cases, owners, and whatever nobody else is set to decide",
  viewer: "reads everything and acts on what is assigned to them",
};

function RolePill({ role }: { role: Role }) {
  return <span className={`pill ${role === "admin" ? "warn" : role === "operator" ? "ok" : ""}`} title={ROLE_HELP[role]}>{ROLE_LABEL[role]}</span>;
}

function Groups() {
  const q = useGroups();
  const [editing, setEditing] = useState<GroupRow | null | "new">(null);
  const [membersOf, setMembersOf] = useState<GroupRow | null>(null);
  if (q.isPending) return <Loading what="groups" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <>
      <p className="lede">
        A group gives its members a role. An admin {ROLE_HELP.admin}; an operator {ROLE_HELP.operator}; a viewer {ROLE_HELP.viewer}. Name the identity provider's groups that map to each, and every sign-in keeps membership in step.
      </p>
      <div className="toolbar">
        <button onClick={() => setEditing("new")}>Add a group</button>
        <span className="count">{q.data.length} groups</span>
      </div>
      <TableWrap>
        <thead>
          <tr><th>Group</th><th>Gives</th><th>Provider groups</th><th className="num">Members</th><th></th></tr>
        </thead>
        <tbody>
          {q.data.length === 0 && <EmptyRow cols={5}>No groups yet. Add one, name the provider group that maps to it, and sign-in does the rest.</EmptyRow>}
          {q.data.map((g) => (
            <tr key={g.id}>
              <td>{g.name}{g.description && <div className="muted small">{g.description}</div>}</td>
              <td><RolePill role={g.role} /></td>
              <td className="small">
                {g.idp_groups.length === 0
                  ? <span className="muted">None: members are added here</span>
                  : g.idp_groups.map((n, i) => <span key={n}>{i > 0 && " "}<code>{n}</code></span>)}
              </td>
              <td className="num">{g.members}</td>
              <td className="num actions-inline">
                <button className="quiet" onClick={() => setMembersOf(g)}>Members</button>
                <button className="quiet" onClick={() => setEditing(g)}>Edit</button>
              </td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
      {editing !== null && (
        <GroupForm key={editing === "new" ? "new" : editing.id} existing={editing === "new" ? null : editing} onDone={() => setEditing(null)} />
      )}
      {membersOf && <GroupMembers key={membersOf.id} group={membersOf} onDone={() => setMembersOf(null)} />}
    </>
  );
}

function GroupForm({ existing, onDone }: { existing: GroupRow | null; onDone: () => void }) {
  const [name, setName] = useState(existing?.name ?? "");
  const [description, setDescription] = useState(existing?.description ?? "");
  const [role, setRole] = useState<Role>(existing?.role ?? "viewer");
  const [idp, setIdp] = useState((existing?.idp_groups ?? []).join("\n"));
  const save = useSaveGroup();
  const remove = useDeleteGroup();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const input: GroupInput = {
      name,
      description,
      role,
      idp_groups: idp.split("\n").map((s) => s.trim()).filter(Boolean),
    };
    save.mutate({ id: existing?.id ?? null, input }, { onSuccess: onDone });
  };
  return (
    <form className="form panel" onSubmit={submit}>
      <h3>{existing ? `Edit ${existing.name}` : "Add a group"}</h3>
      <label>
        Name
        <input type="text" value={name} onChange={(e) => setName(e.target.value)} required placeholder="Security team" />
      </label>
      <label>
        What it is for
        <input type="text" value={description} onChange={(e) => setDescription(e.target.value)} placeholder="Runs the quarterly reviews" />
      </label>
      <label>
        Gives
        <select value={role} onChange={(e) => setRole(e.target.value as Role)}>
          {(["viewer", "operator", "admin"] as Role[]).map((r) => <option key={r} value={r}>{ROLE_LABEL[r]}: {ROLE_HELP[r]}</option>)}
        </select>
      </label>
      <label>
        Provider groups, one per line
        <textarea value={idp} onChange={(e) => setIdp(e.target.value)} rows={3} placeholder="whomay-operators" />
        <span className="hint">The names (or ids) the identity provider sends in its groups claim. Anyone who signs in with one of them is a member until their next sign-in says otherwise. Case does not matter.</span>
      </label>
      {save.isError && <div className="notice bad">{save.error.message}</div>}
      {remove.isError && <div className="notice bad">{remove.error.message}</div>}
      <div className="actions">
        <button type="submit" disabled={save.isPending}>{existing ? "Save changes" : "Add group"}</button>
        <button type="button" className="quiet" onClick={onDone}>Cancel</button>
        {existing && (
          <button
            type="button"
            className="quiet danger"
            style={{ marginLeft: "auto" }}
            disabled={remove.isPending}
            onClick={() => {
              if (window.confirm(`Remove the group ${existing.name}? Its members keep their own roles.`)) remove.mutate(existing.id, { onSuccess: onDone });
            }}
          >
            Remove group
          </button>
        )}
      </div>
    </form>
  );
}

function GroupMembers({ group, onDone }: { group: GroupRow; onDone: () => void }) {
  const members = useGroupMembers(group.id);
  const users = useUsers();
  const add = useAddGroupMember();
  const remove = useRemoveGroupMember();
  const [picked, setPicked] = useState("");
  const candidates = (users.data ?? []).filter((u) => !members.data?.some((m) => m.user_id === u.id));
  return (
    <div className="panel">
      <h3>Members of {group.name}</h3>
      <p className="muted">Each is {ROLE_LABEL[group.role].toLowerCase()} through this group. One from the identity provider is replaced at their next sign-in by whatever it says then; one added here stays.</p>
      {members.isPending && <Loading what="members" />}
      {members.isError && <ErrorNotice error={members.error} />}
      {members.data && (
        <TableWrap>
          <tbody>
            {members.data.length === 0 && <EmptyRow cols={3}>Nobody yet.</EmptyRow>}
            {members.data.map((m) => (
              <tr key={m.user_id}>
                <td>{m.display_name} <span className="muted">{m.username}</span></td>
                <td>{m.source === "idp" ? <span className="pill">From the identity provider</span> : <span className="pill">Added here</span>}</td>
                <td className="num"><button className="quiet" disabled={remove.isPending} onClick={() => remove.mutate({ id: group.id, user_id: m.user_id })}>Remove</button></td>
              </tr>
            ))}
          </tbody>
        </TableWrap>
      )}
      {(add.isError || remove.isError) && <div className="notice bad">{(add.error ?? remove.error)?.message}</div>}
      <div className="actions-inline" style={{ marginTop: "0.75rem" }}>
        <select value={picked} onChange={(e) => setPicked(e.target.value)}>
          <option value="">Add a user…</option>
          {candidates.map((u) => <option key={u.id} value={u.id}>{u.display_name} ({u.username})</option>)}
        </select>
        <button type="button" disabled={!picked || add.isPending} onClick={() => add.mutate({ id: group.id, user_id: picked }, { onSuccess: () => setPicked("") })}>Add</button>
        <button type="button" className="quiet" onClick={onDone}>Close</button>
      </div>
    </div>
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
          <tr><th>Username</th><th>Name</th><th>Is</th><th>Email</th><th>Role</th><th>Groups</th><th>Status</th><th>Last sign-in</th><th></th></tr>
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
                  value={u.own_role}
                  disabled={u.id === me.id}
                  onChange={(e) => update.mutate({ id: u.id, role: e.target.value as Role })}
                >
                  <option value="admin">Admin</option>
                  <option value="operator">Operator</option>
                  <option value="viewer">Viewer</option>
                </select>
                {u.role !== u.own_role && <div className="muted small">Acts as {ROLE_LABEL[u.role].toLowerCase()}, through a group</div>}
              </td>
              <td className="muted small">{u.groups.length ? u.groups.join(", ") : "—"}</td>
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
      <label>Role<select value={role} onChange={(e) => setRole(e.target.value as Role)}>{(["viewer", "operator", "admin"] as Role[]).map((r) => <option key={r} value={r}>{ROLE_LABEL[r]}: {ROLE_HELP[r]}</option>)}</select></label>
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
