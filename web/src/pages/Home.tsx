import { Link } from "react-router";
import { isStale, useOverview, useStartSync, useSystems, type SystemSummary } from "../api/client";
import { SearchForm } from "../components/SearchForm";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

export function HomePage() {
  const systems = useSystems();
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
          <div><dt>People</dt><dd><Link to="/people">{overview.data.people.toLocaleString()}</Link></dd></div>
          <div><dt>Accounts</dt><dd>{overview.data.accounts.toLocaleString()}</dd></div>
          <div><dt>Grants</dt><dd>{overview.data.grants.toLocaleString()}</dd></div>
          <div className={overview.data.orphans ? "attention" : ""}><dt>Accounts with no person</dt><dd><Link to="/people?tab=orphans">{overview.data.orphans.toLocaleString()}</Link></dd></div>
          <div className={overview.data.leavers_with_access ? "attention" : ""}><dt>Leavers still holding access</dt><dd><Link to="/people?tab=leavers">{overview.data.leavers_with_access.toLocaleString()}</Link></dd></div>
          <div><dt>Privileged accounts</dt><dd>{overview.data.privileged_accounts.toLocaleString()}</dd></div>
          <div className={overview.data.unowned_resources ? "attention" : ""}><dt>Resources with holders but no owner</dt><dd>{overview.data.unowned_resources.toLocaleString()}</dd></div>
          <div className={overview.data.stale_systems ? "attention" : ""}><dt>Systems overdue for a sync</dt><dd>{overview.data.stale_systems.toLocaleString()}</dd></div>
        </dl>
      )}

      <h2>Systems</h2>
      {systems.isPending && <Loading what="systems" />}
      {systems.isError && <ErrorNotice error={systems.error} />}
      {systems.data && (
        <TableWrap>
          <thead>
            <tr>
              <th>System</th>
              <th>Connector</th>
              <th className="num">Accounts</th>
              <th className="num">Grants</th>
              <th>Schedule</th>
              <th>Last sync</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {systems.data.length === 0 && (
              <EmptyRow cols={7}>
                Nothing is connected yet. <Link to="/admin">Register a system</Link>, or from the command line:
                <pre><code>whomay-server sync --system jumpcloud --name JumpCloud --connector baton-jumpcloud</code></pre>
              </EmptyRow>
            )}
            {systems.data.map((s) => <SystemRow key={s.id} system={s} />)}
          </tbody>
        </TableWrap>
      )}
    </>
  );
}

export function schedule(secs: number | null | undefined): string {
  if (!secs) return "Manual";
  if (secs % 86400 === 0) return `Every ${secs / 86400 === 1 ? "day" : `${secs / 86400} days`}`;
  if (secs % 3600 === 0) return `Every ${secs / 3600 === 1 ? "hour" : `${secs / 3600} hours`}`;
  return `Every ${Math.round(secs / 60)} min`;
}

function SystemRow({ system }: { system: SystemSummary }) {
  const start = useStartSync(system.slug);
  const running = system.last_sync?.status === "running" || start.isPending;
  return (
    <tr>
      <td>
        <Link to={`/systems/${system.slug}`}>{system.name}</Link>
        {system.identity_source && <> <span className="pill" title="Accounts here create people">People source</span></>}
      </td>
      <td className="muted">{system.connector ?? "—"}</td>
      <td className="num">{system.accounts.toLocaleString()}</td>
      <td className="num">{system.grants.toLocaleString()}</td>
      <td className="muted">{schedule(system.sync_interval_secs)}</td>
      <td>
        {isStale(system) ? <StatusPill status="stale" /> : <StatusPill status={system.last_sync?.status} />}{" "}
        {system.last_sync && <TimeAgo at={system.last_sync.finished_at ?? system.last_sync.started_at} />}
      </td>
      <td className="num">
        <button className="quiet" disabled={running} onClick={() => start.mutate()}>
          {running ? "Syncing…" : "Sync now"}
        </button>
      </td>
    </tr>
  );
}
