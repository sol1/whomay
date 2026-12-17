import { useMemo, useState, type FormEvent } from "react";
import { Link } from "react-router";
import {
  useCampaigns,
  useCreateCampaign,
  useDecide,
  useMyReviews,
  useSystems,
  type Campaign,
  type ReviewItem,
  type ReviewKind,
  type UserRow,
} from "../api/client";
import { TimeAgo } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

export function ReviewsPage({ user }: { user: UserRow }) {
  const admin = user.role === "admin";
  return (
    <>
      <div className="page-head">
        <div>
          <h1>Reviews</h1>
          <p className="subtitle">
            Should they still? A campaign asks each manager about what their reports hold, or each owner about who holds what they own. Every current grant becomes a question with one answer: keep or remove.
          </p>
        </div>
      </div>
      <Mine user={user} />
      <Campaigns admin={admin} />
    </>
  );
}

/** What this grant is, in words. */
export function describe(i: ReviewItem) {
  const e = i.entitlement;
  const r = e.resource;
  const membership = e.purpose === "assignment";
  return (
    <>
      {membership ? "Member of " : <>{e.display_name} on </>}
      <Link to={`/resources/${r.id}`}>{r.display_name}</Link>
      <span className="muted"> ({r.resource_type} in {i.system.name})</span>
    </>
  );
}

function Mine({ user }: { user: UserRow }) {
  const q = useMyReviews();
  const decide = useDecide();
  if (!user.identity_id) {
    return (
      <section>
        <h2>Your reviews</h2>
        <p className="muted">Your login is not linked to a person yet, so nothing can be assigned to you. An admin can link it under Admin, Users.</p>
      </section>
    );
  }
  if (q.isPending) return <Loading what="your reviews" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const items = q.data;
  const groups = groupItems(items);
  return (
    <section>
      <h2>Your reviews</h2>
      {items.length === 0 ? (
        <p className="muted">Nothing is waiting on you.</p>
      ) : (
        <p>{items.length} {items.length === 1 ? "decision" : "decisions"} waiting on you. Keep what is still needed; remove what is not.</p>
      )}
      {groups.map((g) => (
        <ItemGroup key={g.key} group={g} decide={decide} />
      ))}
      {decide.isError && <div className="notice bad" style={{ marginTop: "0.75rem" }}>{decide.error.message}</div>}
    </section>
  );
}

export type Group = { key: string; title: React.ReactNode; subtitle?: string; items: ReviewItem[] };

/** Items grouped by the person who holds them, orphans by account. */
export function groupItems(items: ReviewItem[]): Group[] {
  const map = new Map<string, Group>();
  for (const i of items) {
    const key = i.holder ? `p:${i.holder.id}` : `a:${i.account_id}`;
    let g = map.get(key);
    if (!g) {
      g = {
        key,
        title: i.holder ? <Link to={`/people/${i.holder.id}`}>{i.holder.display_name}</Link> : <Link to={`/accounts/${i.account_id}`}>{i.account_name}</Link>,
        subtitle: i.holder ? (i.holder.title ?? undefined) : `Account in ${i.system.name}, matched to nobody`,
        items: [],
      };
      map.set(key, g);
    }
    g.items.push(i);
  }
  return [...map.values()];
}

export function ItemGroup({ group, decide, showReviewer = false, revoke }: { group: Group; decide: ReturnType<typeof useDecide>; showReviewer?: boolean; revoke?: (item: ReviewItem) => React.ReactNode }) {
  const pending = group.items.filter((i) => i.decision === "pending");
  return (
    <div className="review-group">
      <div className="review-head">
        <h3>{group.title}</h3>
        {group.subtitle && <span className="muted">{group.subtitle}</span>}
        {pending.length > 1 && (
          <button className="quiet" disabled={decide.isPending} onClick={() => decide.mutate({ ids: pending.map((i) => i.id), decision: "keep" })}>
            Keep all {pending.length}
          </button>
        )}
      </div>
      <TableWrap>
        <tbody>
          {group.items.map((i) => (
            <tr key={i.id} className={i.decision !== "pending" ? "decided" : ""}>
              <td>
                {describe(i)}
                <div className="muted small">
                  Held by <Link to={`/accounts/${i.account_id}`}>{i.account_name}</Link>{i.privileged && <> <span className="pill warn">privileged</span></>} since <TimeAgo at={i.since} />{!i.held && ", no longer held"}
                </div>
              </td>
              {showReviewer && <td className="muted">{i.reviewer ? <Link to={`/people/${i.reviewer.id}`}>{i.reviewer.display_name}</Link> : <span className="attention">Nobody to ask</span>}</td>}
              <td className="num">
                <DecisionCell item={i} decide={decide} />
                {revoke?.(i)}
              </td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
    </div>
  );
}

function DecisionCell({ item, decide }: { item: ReviewItem; decide: ReturnType<typeof useDecide> }) {
  const [note, setNote] = useState<string | null>(null);
  if (item.decision !== "pending") {
    return (
      <span className={`pill ${item.decision === "keep" ? "ok" : "bad"}`} title={item.note ?? undefined}>
        {item.decision === "keep" ? "Keep" : item.held ? "Remove" : "Removed"}
        {item.decided_by && <span className="muted"> by {item.decided_by}</span>}
      </span>
    );
  }
  if (note !== null) {
    return (
      <form
        className="actions-inline"
        onSubmit={(e: FormEvent) => {
          e.preventDefault();
          decide.mutate({ ids: [item.id], decision: "remove", note });
        }}
      >
        <input type="text" value={note} onChange={(e) => setNote(e.target.value)} placeholder="Why (optional)" autoFocus />
        <button type="submit" disabled={decide.isPending}>Remove</button>
        <button type="button" className="quiet" onClick={() => setNote(null)}>Back</button>
      </form>
    );
  }
  return (
    <span className="actions-inline">
      <button className="quiet" disabled={decide.isPending} onClick={() => decide.mutate({ ids: [item.id], decision: "keep" })}>Keep</button>
      <button className="quiet danger" disabled={decide.isPending} onClick={() => setNote("")}>Remove</button>
    </span>
  );
}

function Campaigns({ admin }: { admin: boolean }) {
  const q = useCampaigns();
  const [adding, setAdding] = useState(false);
  if (q.isPending) return <Loading what="campaigns" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  return (
    <section>
      <h2>Campaigns</h2>
      {admin && (
        <div className="toolbar">
          <button onClick={() => setAdding((a) => !a)}>Start a review</button>
          <span className="count">{q.data.length} campaigns</span>
        </div>
      )}
      {adding && <CampaignForm onDone={() => setAdding(false)} />}
      <TableWrap>
        <thead>
          <tr><th>Campaign</th><th>Asks</th><th>Scope</th><th>Progress</th><th>Removals still held</th><th className="when">Due</th><th className="when">Opened</th></tr>
        </thead>
        <tbody>
          {q.data.length === 0 && <EmptyRow cols={7}>No reviews yet.{admin && " Start one to ask managers or owners whether access is still needed."}</EmptyRow>}
          {q.data.map((c) => <CampaignRow key={c.id} c={c} />)}
        </tbody>
      </TableWrap>
    </section>
  );
}

export function progress(c: Campaign): string {
  const done = c.items - c.pending;
  return `${done} of ${c.items} decided`;
}

function CampaignRow({ c }: { c: Campaign }) {
  return (
    <tr>
      <td>
        <Link to={`/reviews/${c.id}`}>{c.name}</Link>
        {c.status === "closed" && <span className="pill" style={{ marginLeft: "0.5rem" }}>Closed</span>}
      </td>
      <td className="muted">{c.kind === "manager" ? "Managers" : "Owners"}{c.privileged_only && <>, <span className="pill warn">privileged only</span></>}</td>
      <td className="muted">{c.system ? <Link to={`/systems/${c.system.slug}`}>{c.system.name}</Link> : "Every system"}</td>
      <td>
        <Progress c={c} />
      </td>
      <td className={`num ${c.still_held ? "attention" : ""}`}>{c.still_held}</td>
      <td className="when">{c.due_at ? <TimeAgo at={c.due_at} /> : <span className="muted">—</span>}</td>
      <td className="when"><TimeAgo at={c.created_at} /></td>
    </tr>
  );
}

export function Progress({ c }: { c: Campaign }) {
  const pct = c.items ? Math.round(((c.items - c.pending) / c.items) * 100) : 0;
  return (
    <div className="progress" title={`${c.keep} keep, ${c.remove} remove, ${c.pending} pending${c.unassigned ? `, ${c.unassigned} with nobody to ask` : ""}`}>
      <div className="bar"><span style={{ width: `${pct}%` }} /></div>
      <span className="muted small">{progress(c)}{c.unassigned ? `, ${c.unassigned} with nobody to ask` : ""}</span>
    </div>
  );
}

function CampaignForm({ onDone }: { onDone: () => void }) {
  const systems = useSystems();
  const create = useCreateCampaign();
  const [kind, setKind] = useState<ReviewKind>("manager");
  const [system, setSystem] = useState("");
  const [privilegedOnly, setPrivilegedOnly] = useState(false);
  const [due, setDue] = useState("");
  const defaultName = useMemo(() => {
    const d = new Date();
    const q = Math.floor(d.getMonth() / 3) + 1;
    return `Q${q} ${d.getFullYear()} ${privilegedOnly ? "privileged access " : ""}${kind === "manager" ? "manager" : "owner"} review`;
  }, [kind, privilegedOnly]);
  const [name, setName] = useState("");
  return (
    <form
      className="form panel"
      onSubmit={(e) => {
        e.preventDefault();
        create.mutate(
          { name: name || defaultName, kind, system: system || null, privileged_only: privilegedOnly, due_at: due ? new Date(due).toISOString() : null },
          { onSuccess: onDone },
        );
      }}
    >
      <h3>Start a review</h3>
      <label>
        Who answers
        <select value={kind} onChange={(e) => setKind(e.target.value as ReviewKind)}>
          <option value="manager">Managers, about what their reports hold</option>
          <option value="owner">Owners, about who holds what they own</option>
        </select>
        <span className="hint">
          {kind === "manager"
            ? "Needs reporting lines. Grants held by people with no manager, and by accounts matched to nobody, go to admins."
            : "Needs owners. Grants on things nobody owns go to admins; an owner's own grants go to their manager."}
        </span>
      </label>
      <label>
        Name
        <input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder={defaultName} />
      </label>
      <label>
        Scope
        <select value={system} onChange={(e) => setSystem(e.target.value)}>
          <option value="">Every system</option>
          {(systems.data ?? []).map((s) => <option key={s.slug} value={s.slug}>{s.name}</option>)}
        </select>
      </label>
      <label className="check">
        <input type="checkbox" checked={privilegedOnly} onChange={(e) => setPrivilegedOnly(e.target.checked)} />
        Privileged accounts only: review what admin alter egos hold, and nothing else
      </label>
      <label>
        Due
        <input type="date" value={due} onChange={(e) => setDue(e.target.value)} />
      </label>
      {create.isError && <div className="notice bad">{create.error.message}</div>}
      <div className="actions">
        <button type="submit" disabled={create.isPending}>Start review</button>
        <button type="button" className="quiet" onClick={onDone}>Cancel</button>
      </div>
    </form>
  );
}
