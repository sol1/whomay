import { Link } from "react-router";
import { useOverview } from "../api/client";
import { AppsTable } from "./Apps";
import { SearchForm } from "../components/SearchForm";

export function HomePage() {
  const overview = useOverview();
  return (
    <>
      <section className="hero">
        <h1>Who may do what?</h1>
        <SearchForm large autoFocus />
        <p>Search a person, an account, a group, an app, or an identifier such as an email.</p>
      </section>

      {overview.data && (
        <dl className="numbers">
          <div><dt>Apps</dt><dd><Link to="/apps">{overview.data.apps.toLocaleString()}</Link></dd></div>
          <div><dt>People</dt><dd><Link to="/people">{overview.data.people.toLocaleString()}</Link></dd></div>
          <div><dt>Accounts</dt><dd>{overview.data.accounts.toLocaleString()}</dd></div>
          <div><dt>Grants</dt><dd>{overview.data.grants.toLocaleString()}</dd></div>
          <div className={overview.data.orphans ? "attention" : ""}><dt>Accounts with no person</dt><dd><Link to="/people?tab=orphans">{overview.data.orphans.toLocaleString()}</Link></dd></div>
          <div className={overview.data.open_leaver_cases ? "attention" : ""}><dt>Leavers still holding access</dt><dd><Link to="/workflows/leavers">{overview.data.open_leaver_cases.toLocaleString()}</Link></dd></div>
          <div><dt>Privileged accounts</dt><dd>{overview.data.privileged_accounts.toLocaleString()}</dd></div>
          <div className={overview.data.unowned_resources ? "attention" : ""}><dt>Resources with holders but no owner</dt><dd>{overview.data.unowned_resources.toLocaleString()}</dd></div>
          <div className={overview.data.stale_systems ? "attention" : ""}><dt>Sources overdue for a sync</dt><dd><Link to="/admin?tab=sources">{overview.data.stale_systems.toLocaleString()}</Link></dd></div>
        </dl>
      )}

      <AppsTable />
    </>
  );
}

export function schedule(secs: number | null | undefined): string {
  if (!secs) return "Manual";
  if (secs % 86400 === 0) return `Every ${secs / 86400 === 1 ? "day" : `${secs / 86400} days`}`;
  if (secs % 3600 === 0) return `Every ${secs / 3600 === 1 ? "hour" : `${secs / 3600} hours`}`;
  return `Every ${Math.round(secs / 60)} min`;
}
