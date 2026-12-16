import { Link } from "react-router";
import { useStartSync, useSystems, type SystemSummary } from "../api/client";
import { SearchForm } from "../components/SearchForm";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

export function HomePage() {
  const systems = useSystems();
  return (
    <>
      <section className="hero">
        <h1>Who may do what?</h1>
        <SearchForm large autoFocus />
        <p>Search a person, an account, a group, an app, or an identifier such as an email.</p>
      </section>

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
              <th>Last sync</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {systems.data.length === 0 && (
              <EmptyRow cols={6}>
                Nothing is connected yet. Register a system from the command line, then it appears here:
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

function SystemRow({ system }: { system: SystemSummary }) {
  const start = useStartSync(system.slug);
  const running = system.last_sync?.status === "running" || start.isPending;
  return (
    <tr>
      <td><Link to={`/systems/${system.slug}`}>{system.name}</Link></td>
      <td className="muted">{system.connector ?? "—"}</td>
      <td className="num">{system.accounts.toLocaleString()}</td>
      <td className="num">{system.grants.toLocaleString()}</td>
      <td>
        <StatusPill status={system.last_sync?.status} />{" "}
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
