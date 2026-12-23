import { Link, NavLink, Outlet } from "react-router";
import {
  canOperate,
  useAwaiting,
  useCampaigns,
  useCases,
  useMyCaseItems,
  useMyReviews,
  useRequests,
  type CaseItem,
  type CaseKind,
  type UserRow,
} from "../api/client";
import { TimeAgo } from "../components/TimeAgo";
import { ErrorNotice, Loading, TableWrap } from "../components/Table";
import { describe } from "./Reviews";
import { what as asked } from "./Requests";
import { KINDS, casePath, kindInfo, what as held } from "./Cases";

/** How many things each workflow has waiting on the signed-in user. */
export function useWaiting() {
  const reviews = useMyReviews().data?.length ?? 0;
  const requests = useAwaiting().data?.length ?? 0;
  const items = useMyCaseItems().data ?? [];
  const cases: Record<CaseKind, number> = { joiner: 0, mover: 0, leaver: 0, suspender: 0 };
  for (const i of items) cases[i.case_kind] += 1;
  return { reviews, requests, cases, total: reviews + requests + items.length };
}

export function Badge({ n }: { n: number }) {
  if (n === 0) return null;
  return <span className="badge" title={`${n} waiting on you`}>{n}</span>;
}

/** The section head and tabs; the chosen workflow renders beneath. */
export function WorkflowsLayout() {
  const waiting = useWaiting();
  return (
    <>
      <div className="page-head">
        <div>
          <h1>Workflows</h1>
          <p className="subtitle">
            Work that waits on people: joiners to set up, leavers to clear, reviews to decide, requests to approve.
          </p>
        </div>
      </div>
      <nav className="tabs" aria-label="Workflows">
        <NavLink to="/workflows" end>Overview</NavLink>
        {KINDS.map((k) => (
          <NavLink key={k.kind} to={k.path}>{k.plural}<Badge n={waiting.cases[k.kind]} /></NavLink>
        ))}
        <NavLink to="/workflows/reviews">Reviews<Badge n={waiting.reviews} /></NavLink>
        <NavLink to="/workflows/requests">Requests<Badge n={waiting.requests} /></NavLink>
      </nav>
      <Outlet />
    </>
  );
}

export function WorkflowsOverview({ user }: { user: UserRow }) {
  return (
    <>
      <Waiting user={user} />
      <Catalogue admin={canOperate(user)} />
    </>
  );
}

/** How many items of one workflow the overview lists before folding the rest. */
const SHOWN = 6;

/** Everything waiting on the signed-in user, pooled across the workflows. */
export function Waiting({ user }: { user: UserRow }) {
  const reviews = useMyReviews();
  const requests = useAwaiting();
  const items = useMyCaseItems();
  if (reviews.isPending || requests.isPending || items.isPending) return <Loading what="what is waiting on you" />;
  const error = reviews.error ?? requests.error ?? items.error;
  if (error) return <ErrorNotice error={error} />;
  const r = reviews.data ?? [];
  const q = requests.data ?? [];
  const byKind = new Map<CaseKind, CaseItem[]>();
  for (const i of items.data ?? []) {
    const list = byKind.get(i.case_kind) ?? [];
    list.push(i);
    byKind.set(i.case_kind, list);
  }
  const total = r.length + q.length + (items.data?.length ?? 0);
  return (
    <section>
      <h2>Waiting on you</h2>
      {total === 0 ? (
        <p className="muted">
          Nothing is waiting on you.
          {!user.identity_id && " Your login is not linked to a person yet, so nothing can be assigned to you; an admin can link it under Admin, Users."}
        </p>
      ) : (
        <TableWrap>
          <tbody>
            {[...byKind.entries()].map(([kind, list]) => {
              const info = kindInfo(kind);
              return (
                <CaseGroup key={kind} kind={kind} title={info.plural} to={info.path} items={list} />
              );
            })}
            {r.length > 0 && (
              <>
                <tr className="group">
                  <td>
                    <Link to="/workflows/reviews">Reviews</Link>
                    <span className="muted">: {r.length} {r.length === 1 ? "decision" : "decisions"}, keep or remove</span>
                  </td>
                </tr>
                {r.slice(0, SHOWN).map((i) => (
                  <tr className="sub" key={i.id}>
                    <td>
                      {describe(i)}
                      <span className="muted">, held by {i.holder ? i.holder.display_name : i.account_name}</span>
                    </td>
                  </tr>
                ))}
                <More n={r.length - SHOWN} to="/workflows/reviews" />
              </>
            )}
            {q.length > 0 && (
              <>
                <tr className="group">
                  <td>
                    <Link to="/workflows/requests">Requests</Link>
                    <span className="muted">: {q.length} {q.length === 1 ? "approval" : "approvals"}</span>
                  </td>
                </tr>
                {q.slice(0, SHOWN).map((x) => (
                  <tr className="sub" key={x.id}>
                    <td>
                      <Link to={`/workflows/requests/${x.id}`}>{x.person.display_name}</Link> asks for {asked(x)}
                      <span className="muted">, <TimeAgo at={x.created_at} /></span>
                    </td>
                  </tr>
                ))}
                <More n={q.length - SHOWN} to="/workflows/requests" />
              </>
            )}
          </tbody>
        </TableWrap>
      )}
    </section>
  );
}

const GROUP_SUMMARY: Record<CaseKind, [string, string, string]> = {
  joiner: ["thing to set up", "things to set up", "joins"],
  mover: ["thing to change", "things to change", "changes role"],
  leaver: ["thing still held, remove or keep", "things still held, remove or keep", "leaves"],
  suspender: ["step on the checklist", "steps on the checklist", "is away"],
};

function CaseGroup({ kind, title, to, items }: { kind: CaseKind; title: string; to: string; items: CaseItem[] }) {
  const [one, many, verb] = GROUP_SUMMARY[kind];
  return (
    <>
      <tr className="group">
        <td>
          <Link to={to}>{title}</Link>
          <span className="muted">: {items.length} {items.length === 1 ? one : many}</span>
        </td>
      </tr>
      {items.slice(0, SHOWN).map((i) => (
        <tr className="sub" key={i.id}>
          <td>
            {held(i)}
            <span className="muted">, as <Link to={casePath({ id: i.case_id })}>{i.person.display_name}</Link> {verb}</span>
          </td>
        </tr>
      ))}
      <More n={items.length - SHOWN} to={to} />
    </>
  );
}

function More({ n, to }: { n: number; to: string }) {
  if (n <= 0) return null;
  return (
    <tr className="sub">
      <td><Link to={to} className="muted">and {n} more</Link></td>
    </tr>
  );
}

const STARTS: Record<CaseKind, [string, string]> = {
  joiner: ["An operator opens one before the start date, from a copy of a colleague, a bundle or the new starter's peers", "The owners approve each request, the manager once for the case; whomay grants where it may, and each sync confirms"],
  mover: ["An operator opens one with the new role as a colleague, a bundle or the new peers", "Owners keep or remove what the new role lacks; additions go through requests"],
  leaver: ["An operator opens one with the last day, or the people source stops listing someone who still holds access", "Whoever owns what they hold; whomay revokes where it may, and each sync confirms what is gone"],
  suspender: ["An operator opens one with the first day away and the return", "The owners of what connects and of each account, as a checklist; logins stay. Back at work reverses it"],
};

function Catalogue({ admin }: { admin: boolean }) {
  const campaigns = useCampaigns();
  const requests = useRequests(admin);
  const cases = useCases(null, "open");
  const open = {
    reviews: campaigns.data?.filter((c) => c.status === "open").length,
    requests: requests.data?.filter((r) => r.status === "pending" || r.status === "approved").length,
  };
  const openCases = (kind: CaseKind) => cases.data?.filter((c) => c.kind === kind).length;
  return (
    <section>
      <h2>How they run</h2>
      <TableWrap>
        <thead>
          <tr><th>Workflow</th><th>Starts when</th><th>Who acts</th><th className="num">Open</th></tr>
        </thead>
        <tbody>
          {KINDS.map((k) => (
            <tr key={k.kind}>
              <td><Link to={k.path}>{k.plural}</Link></td>
              <td className="muted">{STARTS[k.kind][0]}</td>
              <td className="muted">{STARTS[k.kind][1]}</td>
              <td className="num"><Count n={openCases(k.kind)} /></td>
            </tr>
          ))}
          <tr>
            <td><Link to="/workflows/reviews">Reviews</Link></td>
            <td className="muted">An operator starts a campaign</td>
            <td className="muted">Managers, about what their reports hold; or owners, about who holds what they own</td>
            <td className="num"><Count n={open.reviews} /></td>
          </tr>
          <tr>
            <td><Link to="/workflows/requests">Requests</Link></td>
            <td className="muted">Someone asks for access, for themselves or a report</td>
            <td className="muted">The person's manager and the owners of what is asked for; then whomay grants where it may</td>
            <td className="num"><Count n={open.requests} />{!admin && <span className="muted small"> of yours</span>}</td>
          </tr>
        </tbody>
      </TableWrap>
    </section>
  );
}

function Count({ n }: { n: number | undefined }) {
  if (n === undefined) return <span className="muted">…</span>;
  return <>{n.toLocaleString()}</>;
}
