import { NavLink, Route, Routes, Link, useLocation } from "react-router";
import { SearchForm } from "./components/SearchForm";
import { HomePage } from "./pages/Home";
import { SystemPage } from "./pages/System";
import { AccountPage } from "./pages/Account";
import { ResourcePage } from "./pages/Resource";
import { SearchPage } from "./pages/Search";

export default function App() {
  const { pathname } = useLocation();
  return (
    <>
      <header className="topbar">
        <div className="topbar-inner">
          <Link to="/" className="wordmark">whomay</Link>
          <nav>
            <NavLink to="/" end>Systems</NavLink>
          </nav>
          {pathname !== "/" && <SearchForm key={pathname} />}
        </div>
      </header>
      <main>
        <Routes>
          <Route path="/" element={<HomePage />} />
          <Route path="/systems/:slug" element={<SystemPage />} />
          <Route path="/accounts/:id" element={<AccountPage />} />
          <Route path="/resources/:id" element={<ResourcePage />} />
          <Route path="/search" element={<SearchPage />} />
          <Route path="*" element={<NotFound />} />
        </Routes>
      </main>
    </>
  );
}

function NotFound() {
  return (
    <div className="empty">
      There is nothing at this address. <Link to="/">Back to systems</Link>.
    </div>
  );
}
