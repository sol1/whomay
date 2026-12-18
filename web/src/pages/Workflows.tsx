import { Link, NavLink, Outlet } from "react-router";
import {
  canOperate,
  useAwaiting,
  useCampaigns,
  useLeaverCases,
  useMyLeaverItems,
  useMyReviews,
  useRequests,
  type UserRow,
} from "../api/client";
import { TimeAgo } from "../components/TimeAgo";
import { ErrorNotice, Loading, TableWrap } from "../components/Table";
import { describe } from "./Reviews";
import { what as asked } from "./Requests";
import { what as held } from "./Leavers";

/** How many things each workflow has waiting on the signed-in user. */
export function useWaiting() {
  const reviews = useMyReviews().data?.length ?? 0;
  const requests = useAwaiting().data?.length ?? 0;
  const leavers = useMyLeaverItems().data?.length ?? 0;
  return { reviews, requests, leavers, total: reviews + requests + leavers };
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
            Work that waits on people: reviews to decide, requests to approve, leavers to clear.
          </p>
        </div>
      </div>
      <nav className="tabs" aria-label="Workflows">
        <NavLink to="/workflows" end>Overview</NavLink>
        <NavLink to="/workflows/reviews">Reviews<Badge n={waiting.reviews} /></NavLink>
        <NavLink to="/workflows/requests">Requests<Badge n={waiting.requests} /></NavLink>
        <NavLink to="/workflows/leavers">Leavers<Badge n={waiting.leavers} /></NavLink>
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

function Waiting({ user }: { user: UserRow }) {
  const reviews = useMyReviews();
  const requests = useAwaiting();
  const leavers = useMyLeaverItems();
  if (reviews.isPending || requests.isPending || leavers.isPending) return <Loading what="what is waiting on you" />;
  const error = reviews.error ?? requests.error ?? leavers.error;
  if (error) return <ErrorNotice error={error} />;
  const r = reviews.data ?? [];
  const q = requests.data ?? [];
  const l = leavers.data ?? [];
  const total = r.length + q.length + l.length;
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
            {l.length > 0 && (
              <>
                <tr className="group">
                  <td>
                    <Link to="/workflows/leavers">Leavers</Link>
                    <span className="muted">: {l.length} {l.length === 1 ? "thing" : "things"} still held, remove or keep</span>
                  </td>
                </tr>
                {l.slice(0, SHOWN).map((i) => (
                  <tr className="sub" key={i.id}>
                    <td>
                      {held(i)}
                      <span className="muted">, after <Link to={`/workflows/leavers/${i.case_id}`}>{i.person.display_name}</Link> left</span>
                    </td>
                  </tr>
                ))}
                <More n={l.length - SHOWN} to="/workflows/leavers" />
              </>
            )}
          </tbody>
        </TableWrap>
      )}
    </section>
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

function Catalogue({ admin }: { admin: boolean }) {
  const campaigns = useCampaigns();
  const requests = useRequests(admin);
  const cases = useLeaverCases("open");
  const open = {
    reviews: campaigns.data?.filter((c) => c.status === "open").length,
    requests: requests.data?.filter((r) => r.status === "pending" || r.status === "approved").length,
    leavers: cases.data?.length,
  };
  return (
    <section>
      <h2>How they run</h2>
      <TableWrap>
        <thead>
          <tr><th>Workflow</th><th>Starts when</th><th>Who acts</th><th className="num">Open</th></tr>
        </thead>
        <tbody>
          <tr>
            <td><Link to="/workflows/reviews">Reviews</Link></td>
            <td className="muted">An admin starts a campaign</td>
            <td className="muted">Managers, about what their reports hold; or owners, about who holds what they own</td>
            <td className="num"><Count n={open.reviews} /></td>
          </tr>
          <tr>
            <td><Link to="/workflows/requests">Requests</Link></td>
            <td className="muted">Someone asks for access, for themselves or a report</td>
            <td className="muted">The person's manager and the owners of what is asked for; then whomay grants where it may</td>
            <td className="num"><Count n={open.requests} />{!admin && <span className="muted small"> of yours</span>}</td>
          </tr>
          <tr>
            <td><Link to="/workflows/leavers">Leavers</Link></td>
            <td className="muted">The people source stops listing someone who still holds access</td>
            <td className="muted">Whoever owns what they hold; whomay revokes where it may, and each sync confirms what is gone</td>
            <td className="num"><Count n={open.leavers} /></td>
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
