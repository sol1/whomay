import { useState, type FormEvent } from "react";
import { Link, useNavigate, useSearchParams } from "react-router";
import {
  canOperate,
  useActOnCaseItem,
  useApps,
  useBundleFromPerson,
  useBundles,
  useCasePrompts,
  useCaseProposal,
  useCases,
  useMyCaseItems,
  useOpenCase,
  usePerson,
  useRevokeCaseItem,
  type Case,
  type CaseItem,
  type CaseKind,
  type Proposed,
  type ProposedInput,
  type UserRow,
} from "../api/client";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo, absolute } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";
import { ForApps } from "../components/AppRefs";
import { PersonPicker } from "../components/PersonPicker";

export type KindInfo = {
  kind: CaseKind;
  title: string;
  plural: string;
  /** What the tile promises. */
  verb: string;
  path: string;
  lede: string;
  /** Whether an operator can open one yet. */
  opens: boolean;
};

/** The four lifecycle workflows (ADR-0020), in the order the front page shows them. */
export const KINDS: KindInfo[] = [
  {
    kind: "joiner",
    title: "Joiner",
    plural: "Joiners",
    verb: "Set up a new starter's access before day one",
    path: "/workflows/joiners",
    lede: "Open a case before the start date, for someone the people source lists or for someone it does not yet. Copy what a colleague holds: each entitlement opens a request for its owners, each account waits for the source to show it, each manual app is a step for its owner. The case closes when everything is in place.",
    opens: true,
  },
  {
    kind: "mover",
    title: "Mover",
    plural: "Movers",
    verb: "Change someone's access when they change role",
    path: "/workflows/movers",
    lede: "A mover case is the difference between what someone holds and what the new role needs, copied from a colleague, a bundle or their new peers. Additions go through requests; removals go to the owners, who keep or remove. What both have is left alone.",
    opens: true,
  },
  {
    kind: "leaver",
    title: "Leaver",
    plural: "Leavers",
    verb: "Remove what someone still holds after their last day",
    path: "/workflows/leavers",
    lede: "Open a case when a last day is known, or let the people source dropping someone open one. Every account and grant they hold becomes an item: owners remove what is theirs, whomay revokes where it may, and each sync confirms what is gone.",
    opens: true,
  },
  {
    kind: "suspender",
    title: "Suspender",
    plural: "Suspensions",
    verb: "Pause someone's reach while they are away",
    path: "/workflows/suspensions",
    lede: "A suspension is a checklist for the owners: cut what connects and disable each account at its source, keep the logins, and reverse it when the person is back. Suspended at the source is a prompt, never a leaver.",
    opens: true,
  },
];

export function kindInfo(kind: CaseKind): KindInfo {
  return KINDS.find((k) => k.kind === kind) ?? KINDS[2];
}

export function casePath(c: { id: string }): string {
  return `/workflows/cases/${c.id}`;
}

export function CasesPage({ user, kind }: { user: UserRow; kind: CaseKind }) {
  const info = kindInfo(kind);
  const [showClosed, setShowClosed] = useState(false);
  if (!info.opens) {
    return (
      <>
        <p className="lede">{info.lede}</p>
        <div className="notice" style={{ marginBottom: "1.5rem" }}>
          Opening {info.plural.toLowerCase()} by hand comes in a later release. Until then this page lists the people whomay would point at.
        </div>
        <Prompts kind={kind} />
      </>
    );
  }
  return (
    <>
      <p className="lede">{info.lede}</p>
      {canOperate(user) && (kind === "leaver" ? <OpenLeaver /> : kind === "suspender" ? <OpenSuspender /> : <OpenJoiner kind={kind} />)}
      <Mine user={user} kind={kind} />
      <section>
        <h2>Cases</h2>
        <label className="inline check" style={{ marginBottom: "0.75rem" }}>
          <input type="checkbox" checked={showClosed} onChange={(e) => setShowClosed(e.target.checked)} /> Show closed cases
        </label>
        <Cases kind={kind} status={showClosed ? null : "open"} />
      </section>
    </>
  );
}

const NO_PROMPTS: Record<CaseKind, string> = {
  joiner: "Nobody new has appeared in the people source in the last thirty days.",
  mover: "Whomay does not yet keep title and manager changes as history, so it has nobody to point at. A mover will start from a person and a target.",
  leaver: "Whomay opens leaver cases itself when the people source drops someone who still holds access.",
  suspender: "Nobody is suspended at the source without a case.",
};

function Prompts({ kind }: { kind: CaseKind }) {
  const q = useCasePrompts(kind);
  if (q.isPending) return <Loading what="people" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <section>
      <h2>People this may be about</h2>
      {q.data.length === 0 ? (
        <p className="muted">{NO_PROMPTS[kind]}</p>
      ) : (
        <TableWrap>
          <thead>
            <tr><th>Person</th><th>Why</th><th>Since</th></tr>
          </thead>
          <tbody>
            {q.data.map((p) => (
              <tr key={p.person.id}>
                <td>
                  <Link to={`/people/${p.person.id}`}>{p.person.display_name}</Link>
                  {p.person.title && <div className="muted small">{p.person.title}</div>}
                </td>
                <td className="muted">{p.why}</td>
                <td className="when"><TimeAgo at={p.since} /></td>
              </tr>
            ))}
          </tbody>
        </TableWrap>
      )}
    </section>
  );
}

/** The operator's form: who, their last day, a note, and the manual apps to list. */
function OpenLeaver() {
  const [params, setParams] = useSearchParams();
  const preset = params.get("person") ?? "";
  const presetPerson = usePerson(preset);
  const [open, setOpen] = useState(!!preset);
  const [picked, setPicked] = useState<{ id: string; name: string } | null>(null);
  const [lastDay, setLastDay] = useState("");
  const [note, setNote] = useState("");
  const [manual, setManual] = useState<string[]>([]);
  const apps = useApps();
  const openCase = useOpenCase();
  const navigate = useNavigate();
  const chosen =
    picked ??
    (preset && presetPerson.data
      ? { id: presetPerson.data.person.id, name: presetPerson.data.person.display_name }
      : null);
  const manualApps = (apps.data ?? []).filter((a) => a.backings.length === 0);
  const clearPerson = () => {
    setPicked(null);
    if (preset) {
      params.delete("person");
      setParams(params, { replace: true });
    }
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!chosen) return;
    openCase.mutate(
      { kind: "leaver", identity_id: chosen.id, effective_at: lastDay || null, note: note || null, manual_apps: manual },
      { onSuccess: (c) => void navigate(casePath(c)) },
    );
  };
  if (!open) {
    return (
      <p style={{ marginBottom: "1.5rem" }}>
        <button onClick={() => setOpen(true)}>Open a leaver case</button>
        <span className="muted"> when a last day is known, before the source drops them.</span>
      </p>
    );
  }
  return (
    <section className="panel" style={{ marginTop: 0, marginBottom: "1.5rem" }}>
      <h3>Open a leaver case</h3>
      <form className="form" onSubmit={submit}>
        <div className="field">
          <span className="label">Who is leaving</span>
          {chosen ? (
            <p>
              <b>{chosen.name}</b>{" "}
              <button type="button" className="quiet" onClick={clearPerson}>Change</button>
            </p>
          ) : (
            <PersonPicker onPick={(id, name) => setPicked({ id, name })} />
          )}
        </div>
        <label>
          Last day
          <input type="date" value={lastDay} onChange={(e) => setLastDay(e.target.value)} />
          <span className="hint">Leave it blank if nobody has said. The case opens either way.</span>
        </label>
        <label>
          Note
          <input type="text" value={note} onChange={(e) => setNote(e.target.value)} placeholder="Anything the owners should know" />
        </label>
        {manualApps.length > 0 && (
          <div className="field">
            <span className="label">Steps to do by hand</span>
            <span className="hint block">Apps no source shows. Tick the ones this person holds; each becomes a step for the app's owner to confirm.</span>
            {manualApps.map((a) => (
              <label key={a.id} className="inline check">
                <input
                  type="checkbox"
                  checked={manual.includes(a.id)}
                  onChange={(e) => setManual(e.target.checked ? [...manual, a.id] : manual.filter((id) => id !== a.id))}
                />{" "}
                {a.name}
              </label>
            ))}
          </div>
        )}
        <div className="actions-inline">
          <button type="submit" disabled={!chosen || openCase.isPending}>{openCase.isPending ? "Opening…" : "Open the case"}</button>
          <button type="button" className="quiet" onClick={() => setOpen(false)}>Cancel</button>
          {openCase.isError && <span className="attention small">{openCase.error.message}</span>}
        </div>
      </form>
    </section>
  );
}

type Pick = { id: string; name: string };

/** One line of a proposal: what it is and where it leads. */
function proposed(p: Proposed) {
  if (p.target === "app" && p.app) return <>{p.app.name} <span className="pill">Manual</span></>;
  if (p.target === "account") return <>An account in {p.system?.name}<ForApps apps={p.apps} /></>;
  const e = p.entitlement;
  if (!e) return <span className="muted">something</span>;
  return (
    <>
      {e.purpose === "assignment" ? "Membership of " : <>{e.display_name} on </>}
      {e.resource.display_name}
      {p.system && <span className="muted"> in {p.system.name}</span>}
      <ForApps apps={p.apps} />
    </>
  );
}

function keyOf(p: Proposed): string {
  return `${p.target}:${p.entitlement?.id ?? ""}:${p.system?.slug ?? ""}:${p.app?.slug ?? ""}`;
}

/** The operator's suspension form: who, the first day away, the return. */
function OpenSuspender() {
  const [open, setOpen] = useState(false);
  const [picked, setPicked] = useState<Pick | null>(null);
  const [away, setAway] = useState("");
  const [until, setUntil] = useState("");
  const [note, setNote] = useState("");
  const openCase = useOpenCase();
  const navigate = useNavigate();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!picked) return;
    openCase.mutate(
      { kind: "suspender", identity_id: picked.id, new_person: null, effective_at: away || null, until: until || null, note: note || null, manual_apps: [], template_identity_id: null, bundle_id: null, items: [], manager_approved: false },
      { onSuccess: (c) => void navigate(casePath(c)) },
    );
  };
  if (!open) {
    return (
      <p style={{ marginBottom: "1.5rem" }}>
        <button onClick={() => setOpen(true)}>Open a suspension</button>
        <span className="muted"> for someone going on leave: whomay lists what to cut and what to disable.</span>
      </p>
    );
  }
  return (
    <section className="panel" style={{ marginTop: 0, marginBottom: "1.5rem" }}>
      <h3>Open a suspension</h3>
      <form className="form" onSubmit={submit}>
        <div className="field">
          <span className="label">Who is away</span>
          {picked ? (
            <p><b>{picked.name}</b> <button type="button" className="quiet" onClick={() => setPicked(null)}>Change</button></p>
          ) : (
            <PersonPicker onPick={(id, n) => setPicked({ id, name: n })} />
          )}
        </div>
        <div className="row">
          <label>First day away<input type="date" value={away} onChange={(e) => setAway(e.target.value)} /></label>
          <label>Back on<input type="date" value={until} onChange={(e) => setUntil(e.target.value)} /><span className="hint">Leave it blank if nobody knows.</span></label>
        </div>
        <label>
          Note
          <input type="text" value={note} onChange={(e) => setNote(e.target.value)} placeholder="Anything the owners should know" />
        </label>
        <div className="actions-inline">
          <button type="submit" disabled={!picked || openCase.isPending}>{openCase.isPending ? "Opening…" : "Open the suspension"}</button>
          <button type="button" className="quiet" onClick={() => setOpen(false)}>Cancel</button>
          {openCase.isError && <span className="attention small">{openCase.error.message}</span>}
        </div>
      </form>
    </section>
  );
}

const CHANGE_LABEL: Record<string, string> = { add: "To add", remove: "To remove, or keep", keep: "Already held" };

/** The operator's joiner or mover form: who, their date, what to start from, and the manager's word. */
function OpenJoiner({ kind }: { kind: CaseKind }) {
  const moving = kind === "mover";
  const [open, setOpen] = useState(false);
  const [mode, setMode] = useState<"listed" | "new">("listed");
  const [picked, setPicked] = useState<Pick | null>(null);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [manager, setManager] = useState<Pick | null>(null);
  const [start, setStart] = useState("");
  const [note, setNote] = useState("");
  const [from, setFrom] = useState<"person" | "bundle" | "peers">("person");
  const [template, setTemplate] = useState<Pick | null>(null);
  const [bundleId, setBundleId] = useState("");
  const [dropped, setDropped] = useState<Set<string>>(new Set());
  const [managerApproved, setManagerApproved] = useState(true);
  const [saving, setSaving] = useState<string | null>(null);
  const bundles = useBundles();
  const saveBundle = useBundleFromPerson();
  const peersOf = mode === "listed" ? (picked ? { peers: picked.id } : null) : (manager ? { under: manager.id } : null);
  const proposal = useCaseProposal(
    from === "person" ? (template ? { template: template.id } : null)
      : from === "bundle" ? (bundleId ? { bundle: bundleId } : null)
        : peersOf,
    moving && picked ? picked.id : null,
  );
  const openCase = useOpenCase();
  const navigate = useNavigate();
  const chosenBundle = bundles.data?.find((b) => b.id === bundleId);
  const source = from === "person" ? template
    : from === "bundle" ? (chosenBundle ? { id: bundleId, name: chosenBundle.name } : null)
      : (peersOf ? { id: "peers", name: mode === "listed" ? "Their peers" : `${manager?.name}'s reports` } : null);
  const chosenPerson = mode === "listed" ? picked : null;
  const ready = mode === "listed" ? !!picked : name.trim() !== "" && email.includes("@");
  const items: ProposedInput[] = (proposal.data ?? [])
    .filter((p) => p.change !== "keep" && !dropped.has(keyOf(p)))
    .map((p) => ({
      target: p.target,
      kind: p.change === "remove" ? "remove" : "add",
      entitlement_id: p.entitlement?.id ?? null,
      system_id: p.system_id ?? null,
      app_id: p.app_id ?? null,
      grant_id: p.grant_id ?? null,
      account_id: p.account_id ?? null,
    }));
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!ready) return;
    openCase.mutate(
      {
        kind,
        identity_id: chosenPerson?.id ?? null,
        new_person: mode === "new" ? { display_name: name.trim(), email: email.trim(), manager_id: manager?.id ?? null } : null,
        effective_at: start || null,
        until: null,
        note: note || null,
        manual_apps: [],
        template_identity_id: from === "person" ? (template?.id ?? null) : null,
        bundle_id: from === "bundle" ? (bundleId || null) : null,
        items,
        manager_approved: managerApproved,
      },
      { onSuccess: (c) => void navigate(casePath(c)) },
    );
  };
  if (!open) {
    return (
      <p style={{ marginBottom: "1.5rem" }}>
        <button onClick={() => setOpen(true)}>{moving ? "Open a mover case" : "Open a joiner case"}</button>
        <span className="muted">{moving ? " when someone changes role: whomay works out the difference." : " before the start date, from a copy of a colleague."}</span>
      </p>
    );
  }
  return (
    <section className="panel" style={{ marginTop: 0, marginBottom: "1.5rem" }}>
      <h3>{moving ? "Open a mover case" : "Open a joiner case"}</h3>
      <form className="form wide" onSubmit={submit}>
        <div className="field">
          <span className="label">{moving ? "Who is moving" : "Who is joining"}</span>
          {!moving && (
            <div className="actions-inline" style={{ marginBottom: "0.5rem" }}>
              <label className="inline"><input type="radio" checked={mode === "listed"} onChange={() => setMode("listed")} /> Already in the people source</label>
              <label className="inline"><input type="radio" checked={mode === "new"} onChange={() => setMode("new")} /> Not in any source yet</label>
            </div>
          )}
          {mode === "listed" && (picked ? (
            <p><b>{picked.name}</b> <button type="button" className="quiet" onClick={() => setPicked(null)}>Change</button></p>
          ) : (
            <PersonPicker onPick={(id, n) => setPicked({ id, name: n })} />
          ))}
          {mode === "new" && (
            <div className="row">
              <label>Name<input type="text" value={name} onChange={(e) => setName(e.target.value)} required /></label>
              <label>Email<input type="email" value={email} onChange={(e) => setEmail(e.target.value)} required /></label>
              <div className="field">
                <span className="label">Manager</span>
                {manager ? (
                  <p><b>{manager.name}</b> <button type="button" className="quiet" onClick={() => setManager(null)}>Change</button></p>
                ) : (
                  <PersonPicker onPick={(id, n) => setManager({ id, name: n })} placeholder="Who they report to" />
                )}
              </div>
              <span className="hint block">Whomay makes the person now and links their accounts by email as the sources show them.</span>
            </div>
          )}
        </div>
        <label>
          {moving ? "From" : "Start date"}
          <input type="date" value={start} onChange={(e) => setStart(e.target.value)} />
        </label>
        <label>
          Note
          <input type="text" value={note} onChange={(e) => setNote(e.target.value)} placeholder="The role, or anything the owners should know" />
        </label>
        <div className="field">
          <span className="label">{moving ? "The new role, as" : "Start from"}</span>
          <div className="actions-inline" style={{ marginBottom: "0.5rem" }}>
            <label className="inline"><input type="radio" checked={from === "person"} onChange={() => { setFrom("person"); setDropped(new Set()); }} /> A colleague's access</label>
            <label className="inline"><input type="radio" checked={from === "bundle"} onChange={() => { setFrom("bundle"); setDropped(new Set()); }} /> A bundle</label>
            <label className="inline"><input type="radio" checked={from === "peers"} onChange={() => { setFrom("peers"); setDropped(new Set()); }} /> What their peers hold</label>
          </div>
          {from === "peers" && !peersOf && (
            <p className="muted">{mode === "listed" ? "Pick the person first; their peers are the others who report to their manager." : "Pick the manager first; the peers are everyone who reports to them."}</p>
          )}
          {from === "person" && (template ? (
            <p>
              <b>{template.name}</b> <button type="button" className="quiet" onClick={() => { setTemplate(null); setDropped(new Set()); }}>Change</button>
              {" "}
              {saving === null
                ? <button type="button" className="quiet" onClick={() => setSaving(`${template.name}'s access`)}>Save as a bundle</button>
                : (
                  <span className="actions-inline">
                    <input type="text" value={saving} onChange={(e) => setSaving(e.target.value)} placeholder="Bundle name" />
                    <button type="button" disabled={!saving.trim() || saveBundle.isPending} onClick={() => saveBundle.mutate({ identity_id: template.id, name: saving.trim() }, { onSuccess: () => setSaving(null) })}>Save</button>
                    <button type="button" className="quiet" onClick={() => setSaving(null)}>Back</button>
                    {saveBundle.isError && <span className="attention small">{saveBundle.error.message}</span>}
                  </span>
                )}
              {saveBundle.data && saving === null && <span className="muted small"> Saved as <Link to={`/bundles/${saveBundle.data.slug}`}>{saveBundle.data.name}</Link>.</span>}
            </p>
          ) : (
            <PersonPicker onPick={(id, n) => setTemplate({ id, name: n })} placeholder="A colleague in the same role" exclude={picked ? [picked.id] : []} />
          ))}
          {from === "bundle" && (
            <select value={bundleId} onChange={(e) => { setBundleId(e.target.value); setDropped(new Set()); }}>
              <option value="">Choose a bundle</option>
              {(bundles.data ?? []).map((b) => (
                <option key={b.id} value={b.id}>{b.name}{b.title_match ? ` (for ${b.title_match})` : ""}, {b.items.length} {b.items.length === 1 ? "line" : "lines"}</option>
              ))}
            </select>
          )}
          {from === "bundle" && bundles.data && bundles.data.length === 0 && (
            <p className="muted">No bundles yet. <Link to="/bundles">Make one</Link>, or save a colleague's access as one here.</p>
          )}
          {source && proposal.isPending && <Loading what="what it holds" />}
          {source && proposal.data && proposal.data.length === 0 && (
            <p className="muted">{from === "person" ? `${source.name} holds nothing that leads to an app. Define apps over what they hold, or copy someone else.` : from === "bundle" ? `${source.name} has no line the sources currently show.` : "No peers hold anything that leads to an app, or the person has no manager in whomay. Copy a colleague or use a bundle instead."}</p>
          )}
          {source && proposal.data && proposal.data.length > 0 && (
            <>
              <span className="hint block">{moving ? "Untick what should not change. Additions open requests for their owners; removals go to the owners, who keep or remove." : "Untick what this person does not need. Each entitlement opens a request for its owners; an account waits for the source to show it; a manual app is a step for its owner."}</span>
              <ul className="choices">
                {proposal.data.map((p, idx, all) => {
                  const k = keyOf(p);
                  const heading = moving && p.change && (idx === 0 || all[idx - 1].change !== p.change) ? CHANGE_LABEL[p.change] : null;
                  return (
                    <li key={k}>
                      {heading && <div className="label" style={{ marginTop: idx ? "0.6rem" : 0 }}>{heading}</div>}
                      {p.change === "keep" ? (
                        <span className="muted">{proposed(p)}</span>
                      ) : (
                        <label className="inline check">
                          <input type="checkbox" checked={!dropped.has(k)} onChange={(e) => { const next = new Set(dropped); if (e.target.checked) next.delete(k); else next.add(k); setDropped(next); }} />{" "}
                          {proposed(p)}
                          {from === "peers" && <span className="muted small"> {p.why}</span>}
                        </label>
                      )}
                    </li>
                  );
                })}
              </ul>
            </>
          )}
        </div>
        <label className="inline check">
          <input type="checkbox" checked={managerApproved} onChange={(e) => setManagerApproved(e.target.checked)} /> The manager has approved this access; record it once on every request.
        </label>
        <div className="actions-inline">
          <button type="submit" disabled={!ready || openCase.isPending}>{openCase.isPending ? "Opening…" : "Open the case"}</button>
          <button type="button" className="quiet" onClick={() => setOpen(false)}>Cancel</button>
          {openCase.isError && <span className="attention small">{openCase.error.message}</span>}
        </div>
      </form>
    </section>
  );
}

/** What an item is: a manual step, the account itself, or what the account holds. */
export function what(i: CaseItem) {
  if (i.kind === "disable" && i.target === "account") {
    return (
      <>
        Disable the account <Link to={`/accounts/${i.account_id}`}>{i.account_name}</Link>
        {i.system && <span className="muted"> in {i.system.name}</span>}
        <ForApps apps={i.apps} />
      </>
    );
  }
  if (i.kind === "check" && i.target === "account") {
    return (
      <>
        Re-enable the account <Link to={`/accounts/${i.account_id}`}>{i.account_name}</Link>
        {i.system && <span className="muted"> in {i.system.name}</span>}
        <ForApps apps={i.apps} />
      </>
    );
  }
  if (i.kind === "check" && i.target === "grant" && i.entitlement) {
    const e = i.entitlement;
    return (
      <>
        Cut {e.purpose === "assignment" ? "the membership of " : <>{e.display_name} on </>}
        <Link to={`/resources/${e.resource.id}`}>{e.resource.display_name}</Link>
        {i.system && <span className="muted"> in {i.system.name}</span>}
        <ForApps apps={i.apps} />
      </>
    );
  }
  if (i.target === "app" && i.app) {
    return (
      <>
        {i.app.name} <span className="pill" title="No source shows this; a person confirms it">Manual</span>
      </>
    );
  }
  if (i.target === "account" && !i.account_id) {
    return (
      <>
        An account in {i.system?.name ?? "a source"}
        <ForApps apps={i.apps} />
      </>
    );
  }
  if (i.target === "account") {
    return (
      <>
        The account <Link to={`/accounts/${i.account_id}`}>{i.account_name}</Link>
        {i.account_classification === "privileged" && <> <span className="pill warn">Privileged</span></>}
        {i.account_classification === "service" && <> <span className="pill">Service</span></>}
        {i.system && <span className="muted"> in {i.system.name}</span>}
        <ForApps apps={i.apps} />
      </>
    );
  }
  const e = i.entitlement;
  if (!e) return <span className="muted">a grant</span>;
  return (
    <>
      {e.purpose === "assignment" ? "Membership of " : <>{e.display_name} on </>}
      <Link to={`/resources/${e.resource.id}`}>{e.resource.display_name}</Link>
      {i.system && <span className="muted"> in {i.system.name}</span>}
      <ForApps apps={i.apps} />
    </>
  );
}

/** Where an item stands: gone or done, kept, waiting on a sync, or open. */
export function ItemState({ i }: { i: CaseItem }) {
  if (i.cleared) {
    return (
      <>
        <StatusPill status={i.target === "app" ? "done" : "cleared"} />
        {i.cleared_at && <span className="muted small" title={absolute(i.cleared_at)}> <TimeAgo at={i.cleared_at} /></span>}
        {i.target === "app" && i.acted_by && <span className="muted small"> by {i.acted_by}</span>}
        {i.target === "app" && i.note && <span className="muted small"> “{i.note}”</span>}
        {i.target !== "app" && i.action === "kept" && <span className="muted small"> (was to be kept)</span>}
      </>
    );
  }
  if (i.action === "kept") {
    return (
      <>
        <StatusPill status="kept" />
        {i.note && <span className="muted small"> “{i.note}”</span>}
        {i.acted_by && <span className="muted small"> by {i.acted_by}</span>}
      </>
    );
  }
  if (i.action === "revoked" || i.action === "manual") {
    return (
      <>
        <StatusPill status="waiting" />
        <span className="muted small"> {i.action === "revoked" ? "revoke sent" : i.kind === "add" ? "done by hand" : "removed by hand"}{i.acted_by && <> by {i.acted_by}</>} <TimeAgo at={i.acted_at} /></span>
      </>
    );
  }
  if (i.kind === "add" && i.request_id) {
    return (
      <>
        <StatusPill status={i.request_status === "pending" ? "pending" : i.request_status === "approved" ? "approved" : i.request_status === "denied" ? "denied" : "open"} />
        <span className="muted small"> <Link to={`/workflows/requests/${i.request_id}`}>the request</Link>{i.request_status === "approved" && ", to be granted"}</span>
      </>
    );
  }
  return (
    <>
      <StatusPill status="open" />
      {i.error && <span className="attention small"> last revoke failed: {i.error}</span>}
    </>
  );
}

/** Buttons for one open item: revoke through the connector, done by hand, keep. */
export function ItemActions({ i, admin, mine }: { i: CaseItem; admin: boolean; mine: boolean }) {
  const act = useActOnCaseItem();
  const revoke = useRevokeCaseItem();
  const [keeping, setKeeping] = useState<string | null>(null);
  if (i.cleared || i.action) return null;
  if (!admin && !mine) return null;
  const busy = act.isPending || revoke.isPending;
  const manualStep = i.target === "app";
  const adding = i.kind === "add";
  const step = i.kind === "check" || i.kind === "disable";
  const doneLabel = manualStep
    ? "Done"
    : adding
      ? (i.target === "account" ? "Account created" : "Granted by hand")
      : i.kind === "disable"
        ? "Disabled"
        : i.kind === "check" && i.target === "account"
          ? "Re-enabled"
          : i.kind === "check"
            ? "Cut"
            : "Removed by hand";
  const keepLabel = manualStep || adding || step ? "Not needed" : "Keep";
  if (keeping !== null) {
    return (
      <form className="actions-inline" onSubmit={(e) => { e.preventDefault(); act.mutate({ id: i.id, action: "kept", note: keeping }, { onSuccess: () => setKeeping(null) }); }}>
        <input type="text" value={keeping} onChange={(e) => setKeeping(e.target.value)} placeholder={manualStep || adding ? "Why it is not needed" : "Why it stays"} autoFocus required />
        <button type="submit" disabled={busy}>{manualStep || adding ? "Not needed" : "Keep it"}</button>
        <button type="button" className="quiet" onClick={() => setKeeping(null)}>Back</button>
      </form>
    );
  }
  return (
    <span className="actions-inline">
      {admin && i.provisionable && i.kind === "remove" && (
        <button disabled={busy} onClick={() => revoke.mutate(i.id)}>{revoke.isPending ? "Revoking…" : "Revoke now"}</button>
      )}
      <button className="quiet" disabled={busy} onClick={() => act.mutate({ id: i.id, action: "manual" })}>{doneLabel}</button>
      <button className="quiet" disabled={busy} onClick={() => setKeeping("")}>{keepLabel}</button>
      {(act.isError || revoke.isError) && <span className="attention small">{(act.error ?? revoke.error)?.message}</span>}
    </span>
  );
}

/** How a case's person stands: leaving or gone, joining, away, moving. */
export function leaving(c: Case) {
  if (c.kind === "joiner") {
    return c.effective_at ? <>starts on {c.effective_at}</> : <>is joining</>;
  }
  if (c.kind === "suspender") {
    return c.effective_at ? <>is away from {c.effective_at}{c.until && <> until {c.until}</>}</> : <>is away</>;
  }
  if (c.kind === "mover") return <>is changing role</>;
  if (c.left_at) return <>left the people source <span title={absolute(c.left_at)}><TimeAgo at={c.left_at} /></span></>;
  if (c.effective_at) return <>leaves on {c.effective_at}</>;
  return <>is leaving</>;
}

function Mine({ user, kind }: { user: UserRow; kind: CaseKind }) {
  const q = useMyCaseItems();
  const admin = canOperate(user);
  const items = (q.data ?? []).filter((i) => i.case_kind === kind);
  if (q.isPending || q.isError || items.length === 0) return null;
  const byCase = new Map<string, CaseItem[]>();
  for (const i of items) {
    const list = byCase.get(i.case_id) ?? [];
    list.push(i);
    byCase.set(i.case_id, list);
  }
  return (
    <section>
      <h2>Waiting on you</h2>
      <p className="muted" style={{ marginBottom: "0.75rem" }}>
        {kind === "joiner"
          ? <>Things you answer for that a new starter is to get{admin && ", and things nobody owns"}. Set them up at the source and say so here, or mark them not needed.</>
          : kind === "suspender"
            ? <>Steps on a suspension's checklist that you answer for{admin && ", and ones nobody owns"}. Do each at the source and record it here.</>
            : kind === "mover"
              ? <>Things you answer for that a move adds or takes away{admin && ", and things nobody owns"}. Set up or remove them at the source and say so here, or keep them on purpose.</>
              : <>Things you answer for that a leaver holds{admin && ", and things nobody owns"}. Remove them in the source and say so here, or keep them on purpose with a reason.</>}
      </p>
      <TableWrap>
        <tbody>
          {[...byCase.entries()].map(([caseId, group]) => (
            <GroupRows key={caseId} caseId={caseId} items={group} admin={admin} me={user.identity_id ?? null} />
          ))}
        </tbody>
      </TableWrap>
    </section>
  );
}

function GroupRows({ caseId, items, admin, me }: { caseId: string; items: CaseItem[]; admin: boolean; me: string | null }) {
  const p = items[0].person;
  return (
    <>
      <tr className="group">
        <td colSpan={3}>
          <Link to={`/people/${p.id}`}>{p.display_name}</Link> {items[0].case_kind === "joiner" ? "is joining" : items[0].case_kind === "suspender" ? "is away" : items[0].case_kind === "mover" ? "is changing role" : "is leaving"}; <Link to={casePath({ id: caseId })}>the case</Link> lists everything.
        </td>
      </tr>
      {items.map((i) => (
        <tr key={i.id}>
          <td>{what(i)}<div className="muted small">{i.target === "app" ? "listed" : "held"} since <TimeAgo at={i.since} /></div></td>
          <td>{i.assignee ? <span className="muted small">{i.assignee.display_name}</span> : <span className="muted small">Nobody owns this</span>}</td>
          <td className="num actions-col"><ItemActions i={i} admin={admin} mine={!!i.assignee && i.assignee.id === me} /></td>
        </tr>
      ))}
    </>
  );
}

export function CaseProgress({ c }: { c: Case }) {
  const done = c.cleared + c.kept;
  const pct = c.items ? Math.round((done / c.items) * 100) : 0;
  const parts = [
    `${c.cleared} gone`,
    c.kept ? `${c.kept} kept` : "",
    c.waiting ? `${c.waiting} waiting for a sync` : "",
    c.open ? `${c.open} open` : "",
  ].filter(Boolean);
  return (
    <div className="progress" title={parts.join(", ")}>
      <div className="bar"><span style={{ width: `${pct}%` }} /></div>
      <span className="muted small">{done} of {c.items} settled: {parts.join(", ")}</span>
    </div>
  );
}

function Cases({ kind, status }: { kind: CaseKind; status: "open" | null }) {
  const q = useCases(kind, status);
  if (q.isPending) return <Loading what="cases" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <TableWrap>
      <thead>
        <tr>
          <th>Person</th>
          <th>{kind === "joiner" ? "Starts" : kind === "suspender" ? "Away from" : "Last day"}</th>
          <th>{kind === "joiner" ? "Copy of" : kind === "leaver" ? "Left" : "Until"}</th>
          <th>{kind === "joiner" ? "To get in" : "Still in"}</th>
          <th style={{ width: "26%" }}>Progress</th>
          <th>Status</th>
        </tr>
      </thead>
      <tbody>
        {q.data.length === 0 && (
          <EmptyRow cols={6}>
            {status === "open" ? `No open ${kindInfo(kind).title.toLowerCase()} cases.` : `No ${kindInfo(kind).title.toLowerCase()} cases yet.`}
          </EmptyRow>
        )}
        {q.data.map((c) => (
          <tr key={c.id}>
            <td>
              <Link to={casePath(c)}>{c.person.display_name}</Link>
              {c.person.title && <div className="muted small">{c.person.title}</div>}
            </td>
            <td className="when">{c.effective_at ?? <span className="muted">—</span>}</td>
            <td className="when">
              {kind === "joiner"
                ? (c.template ? <Link to={`/people/${c.template.id}`}>{c.template.display_name}</Link> : c.bundle ? <Link to={`/bundles/${c.bundle.slug}`}>{c.bundle.name}</Link> : <span className="muted">—</span>)
                : kind === "leaver"
                  ? (c.left_at ? <TimeAgo at={c.left_at} /> : <span className="muted">not yet</span>)
                  : (c.until ?? <span className="muted">—</span>)}
            </td>
            <td className="muted">{c.systems.length ? c.systems.join(", ") : "—"}</td>
            <td><CaseProgress c={c} /></td>
            <td>
              <StatusPill status={c.status} />
              <div className="muted small">opened <TimeAgo at={c.opened_at} /> by {c.opened_by ?? "whomay"}</div>
              {c.status === "closed" && c.close_note && <div className="muted small">{c.close_note}{c.closed_by && <> ({c.closed_by})</>}</div>}
            </td>
          </tr>
        ))}
      </tbody>
    </TableWrap>
  );
}
