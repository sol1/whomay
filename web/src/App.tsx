import { useEffect } from "react";
import { NavLink, Route, Routes, Link, useLocation } from "react-router";
import { useQueryClient } from "@tanstack/react-query";
import { UNAUTHORIZED_EVENT, useAwaiting, useLogout, useMe, useMyLeaverItems, useMyReviews } from "./api/client";
import { SearchForm } from "./components/SearchForm";
import { HomePage } from "./pages/Home";
import { SystemPage } from "./pages/System";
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
import { LeaversPage } from "./pages/Leavers";
import { LeaverCasePage } from "./pages/LeaverCase";

export default function App() {
  const { pathname } = useLocation();
  const me = useMe();
  const logout = useLogout();
  const client = useQueryClient();

  useEffect(() => {
    const onUnauthorized = () => void client.invalidateQueries({ queryKey: ["me"] });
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
            <NavLink to="/" end>Systems</NavLink>
            <NavLink to="/people">People</NavLink>
            <ReviewsLink />
            <RequestsLink />
            <LeaversLink />
            {user.role === "admin" && <NavLink to="/admin">Admin</NavLink>}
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
          <Route path="/" element={<HomePage />} />
          <Route path="/systems/:slug" element={<SystemPage user={user} />} />
          <Route path="/accounts/:id" element={<AccountPage user={user} />} />
          <Route path="/resources/:id" element={<ResourcePage user={user} />} />
          <Route path="/people" element={<PeoplePage user={user} />} />
          <Route path="/people/:id" element={<PersonPage user={user} />} />
          <Route path="/reviews" element={<ReviewsPage user={user} />} />
          <Route path="/reviews/:id" element={<CampaignPage user={user} />} />
          <Route path="/requests" element={<RequestsPage user={user} />} />
          <Route path="/requests/:id" element={<RequestPage user={user} />} />
          <Route path="/leavers" element={<LeaversPage user={user} />} />
          <Route path="/leavers/:id" element={<LeaverCasePage user={user} />} />
          <Route path="/search" element={<SearchPage />} />
          <Route path="/admin" element={<AdminPage user={user} />} />
          <Route path="*" element={<NotFound />} />
        </Routes>
      </main>
    </>
  );
}

function ReviewsLink() {
  const mine = useMyReviews();
  const n = mine.data?.length ?? 0;
  return (
    <NavLink to="/reviews">
      Reviews{n > 0 && <span className="badge" title={`${n} waiting on you`}>{n}</span>}
    </NavLink>
  );
}

function RequestsLink() {
  const awaiting = useAwaiting();
  const n = awaiting.data?.length ?? 0;
  return (
    <NavLink to="/requests">
      Requests{n > 0 && <span className="badge" title={`${n} waiting on you`}>{n}</span>}
    </NavLink>
  );
}

function LeaversLink() {
  const mine = useMyLeaverItems();
  const n = mine.data?.length ?? 0;
  return (
    <NavLink to="/leavers">
      Leavers{n > 0 && <span className="badge" title={`${n} waiting on you`}>{n}</span>}
    </NavLink>
  );
}

function NotFound() {
  return (
    <div className="empty">
      There is nothing at this address. <Link to="/">Back to systems</Link>.
    </div>
  );
}
