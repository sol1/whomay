import { useEffect } from "react";
import { Link, Navigate, NavLink, Route, Routes, useLocation } from "react-router";
import { useQueryClient } from "@tanstack/react-query";
import { canOperate, isAdmin, UNAUTHORIZED_EVENT, useLogout, useMe } from "./api/client";
import { SearchForm } from "./components/SearchForm";
import { Icon } from "./components/Icon";
import { HomePage } from "./pages/Home";
import { SystemPage } from "./pages/System";
import { AppsPage } from "./pages/Apps";
import { AppPage } from "./pages/AppPage";
import { AccountPage } from "./pages/Account";
import { ResourcePage } from "./pages/Resource";
import { SearchPage } from "./pages/Search";
import { LoginPage } from "./pages/Login";
import { PeoplePage } from "./pages/People";
import { PersonPage } from "./pages/Person";
import { AdminPage } from "./pages/Admin";
import { ReviewsPage } from "./pages/Reviews";
import { CampaignPage } from "./pages/Campaign";
import { RequestsPage } from "./pages/Requests";
import { RequestPage } from "./pages/Request";
import { CasesPage } from "./pages/Cases";
import { CasePage } from "./pages/CasePage";
import { ReportPage, ReportsPage } from "./pages/Reports";
import { BundlePage, BundlesPage } from "./pages/Bundles";
import { Badge, WorkflowsLayout, WorkflowsOverview, useWaiting } from "./pages/Workflows";

export default function App() {
  const { pathname } = useLocation();
  const me = useMe();
  const logout = useLogout();
  const client = useQueryClient();

  useEffect(() => {
    const onUnauthorized = () => void client.invalidateQueries({ queryKey: ["me"] }, { cancelRefetch: false });
    window.addEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
    return () => window.removeEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
  }, [client]);

  if (me.isPending) return <main><div className="loading">Loading…</div></main>;
  if (me.isError) {
    return (
      <>
        <header className="topbar"><div className="topbar-inner"><span className="wordmark">whomay</span></div></header>
        <main><LoginPage /></main>
      </>
    );
  }
  const user = me.data;

  return (
    <>
      <header className="topbar">
        <div className="topbar-inner">
          <Link to="/" className="wordmark">whomay</Link>
          <nav>
            <WorkflowsLink />
            <NavLink to="/apps"><Icon name="apps" />Apps</NavLink>
            <NavLink to="/people"><Icon name="people" />People</NavLink>
            {canOperate(user) && <NavLink to="/reports"><Icon name="reports" />Reports</NavLink>}
            {isAdmin(user) && <NavLink to="/admin"><Icon name="admin" />Admin</NavLink>}
          </nav>
          {pathname !== "/" && <SearchForm key={pathname} />}
          <div className="whoami">
            <Link to="/admin?tab=account" title="Your account">{user.username}</Link>
            <button className="quiet" onClick={() => logout.mutate()}>Sign out</button>
          </div>
        </div>
      </header>
      <main>
        <Routes>
          <Route path="/" element={<HomePage user={user} />} />
          <Route path="/apps" element={<AppsPage user={user} />} />
          <Route path="/apps/:slug" element={<AppPage user={user} />} />
          <Route path="/bundles" element={<BundlesPage user={user} />} />
          <Route path="/bundles/:slug" element={<BundlePage user={user} />} />
          <Route path="/sources/:slug" element={<SystemPage user={user} />} />
          {/* Sources were systems until ADR-0018; links in people's hands still say so. */}
          <Route path="/systems/*" element={<MovedToSources />} />
          <Route path="/accounts/:id" element={<AccountPage user={user} />} />
          <Route path="/resources/:id" element={<ResourcePage user={user} />} />
          <Route path="/people" element={<PeoplePage user={user} />} />
          <Route path="/people/:id" element={<PersonPage user={user} />} />
          <Route path="/workflows" element={<WorkflowsLayout />}>
            <Route index element={<WorkflowsOverview user={user} />} />
            <Route path="reviews" element={<ReviewsPage user={user} />} />
            <Route path="requests" element={<RequestsPage user={user} />} />
            <Route path="joiners" element={<CasesPage user={user} kind="joiner" />} />
            <Route path="movers" element={<CasesPage user={user} kind="mover" />} />
            <Route path="leavers" element={<CasesPage user={user} kind="leaver" />} />
            <Route path="suspensions" element={<CasesPage user={user} kind="suspender" />} />
          </Route>
          <Route path="/workflows/reviews/:id" element={<CampaignPage user={user} />} />
          <Route path="/workflows/requests/:id" element={<RequestPage user={user} />} />
          <Route path="/workflows/cases/:id" element={<CasePage user={user} />} />
          {/* Leaver cases had their own address before ADR-0020; links in mail still use it. */}
          <Route path="/workflows/leavers/:id" element={<CasePage user={user} />} />
          <Route path="/reports" element={<ReportsPage />} />
          <Route path="/reports/:name" element={<ReportPage />} />
          {/* Where the workflows lived before they had a section of their own; links in old mail still point here. */}
          <Route path="/reviews/*" element={<Moved />} />
          <Route path="/requests/*" element={<Moved />} />
          <Route path="/leavers/*" element={<Moved />} />
          <Route path="/search" element={<SearchPage />} />
          <Route path="/admin" element={<AdminPage user={user} />} />
          <Route path="*" element={<NotFound />} />
        </Routes>
      </main>
    </>
  );
}

function WorkflowsLink() {
  const waiting = useWaiting();
  return (
    <NavLink to="/workflows">
      <Icon name="workflows" />Workflows<Badge n={waiting.total} />
    </NavLink>
  );
}

/** Sends an old /systems address to /sources, query string and all. */
function MovedToSources() {
  const { pathname, search } = useLocation();
  return <Navigate replace to={`${pathname.replace(/^\/systems/, "/sources")}${search}`} />;
}

/** Sends an old workflow address to its place under /workflows, query string and all. */
function Moved() {
  const { pathname, search } = useLocation();
  return <Navigate replace to={`/workflows${pathname}${search}`} />;
}

function NotFound() {
  return (
    <div className="empty">
      There is nothing at this address. <Link to="/">Back to the start</Link>.
    </div>
  );
}
