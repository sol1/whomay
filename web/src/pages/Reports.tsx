import { Link, useParams } from "react-router";
import { useOverview, useReport, useReports } from "../api/client";
import { TimeAgo, absolute } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

export function ReportsPage() {
  const reports = useReports();
  const overview = useOverview();
  return (
    <>
      <div className="page-head">
        <div>
          <h1>Reports</h1>
          <p className="subtitle">Tables of the current state, each with an as-of stamp. A CSV download is written to the audit log.</p>
        </div>
      </div>
      {overview.data && (
        <dl className="numbers" style={{ marginTop: 0 }}>
          <div><dt>Apps</dt><dd><Link to="/apps">{overview.data.apps.toLocaleString()}</Link></dd></div>
          <div><dt>People</dt><dd><Link to="/people">{overview.data.people.toLocaleString()}</Link></dd></div>
          <div><dt>Accounts</dt><dd>{overview.data.accounts.toLocaleString()}</dd></div>
          <div><dt>Grants</dt><dd>{overview.data.grants.toLocaleString()}</dd></div>
          <div className={overview.data.orphans ? "attention" : ""}><dt>Accounts with no person</dt><dd><Link to="/reports/orphans">{overview.data.orphans.toLocaleString()}</Link></dd></div>
          <div className={overview.data.open_leaver_cases ? "attention" : ""}><dt>Leavers still holding access</dt><dd><Link to="/workflows/leavers">{overview.data.open_leaver_cases.toLocaleString()}</Link></dd></div>
          <div><dt>Privileged accounts</dt><dd><Link to="/reports/privileged">{overview.data.privileged_accounts.toLocaleString()}</Link></dd></div>
          <div className={overview.data.unowned_resources ? "attention" : ""}><dt>Resources with holders but no owner</dt><dd>{overview.data.unowned_resources.toLocaleString()}</dd></div>
          <div className={overview.data.stale_systems ? "attention" : ""}><dt>Sources overdue for a sync</dt><dd><Link to="/reports/sources">{overview.data.stale_systems.toLocaleString()}</Link></dd></div>
        </dl>
      )}
      <section>
        <h2>Reports</h2>
        {reports.isPending && <Loading what="reports" />}
        {reports.isError && <ErrorNotice error={reports.error} />}
        {reports.data && (
          <div className="report-list">
            {reports.data.map((r) => (
              <Link key={r.name} to={`/reports/${r.name}`} className="report">
                <b>{r.title}</b>
                <span>{r.description}</span>
              </Link>
            ))}
          </div>
        )}
      </section>
    </>
  );
}

export function ReportPage() {
  const { name = "" } = useParams();
  const q = useReport(name);
  if (q.isPending) return <Loading what="the report" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const r = q.data;
  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs"><Link to="/reports">Reports</Link><span>{r.title}</span></div>
          <h1>{r.title}</h1>
          <p className="subtitle">
            {r.rows.length.toLocaleString()} {r.rows.length === 1 ? "row" : "rows"} as of <span title={absolute(r.as_of)}><TimeAgo at={r.as_of} /></span>.
          </p>
        </div>
        <a className="button" href={`/api/v1/reports/${encodeURIComponent(name)}?format=csv`} download>Download CSV</a>
      </div>
      <TableWrap className="report">
        <thead>
          <tr>{r.columns.map((c) => <th key={c}>{c}</th>)}</tr>
        </thead>
        <tbody>
          {r.rows.length === 0 && <EmptyRow cols={r.columns.length}>Nothing to report.</EmptyRow>}
          {r.rows.map((row, i) => (
            <tr key={i}>
              {row.map((v, j) => <td key={j}>{v ?? <span className="muted">—</span>}</td>)}
            </tr>
          ))}
        </tbody>
      </TableWrap>
    </>
  );
}
