import { Link } from "react-router";
import { canOperate, useCaseSummary, useReports, type CaseKind, type KindSummary, type UserRow } from "../api/client";
import { SearchForm } from "../components/SearchForm";
import { Icon, type IconName } from "../components/Icon";
import { Waiting } from "./Workflows";
import { KINDS } from "./Cases";

export function HomePage({ user }: { user: UserRow }) {
  const operator = canOperate(user);
  const summary = useCaseSummary();
  const reports = useReports(operator);
  const of = (kind: CaseKind): KindSummary | undefined => summary.data?.find((k) => k.kind === kind);
  return (
    <>
      <section className="hero">
        <h1>Who may do what?</h1>
        <SearchForm large autoFocus />
        <p>Search a person, an account, a group, an app, or an identifier such as an email.</p>
      </section>

      <nav className="tiles" aria-label="Workflows">
        {KINDS.map((k) => (
          <Tile key={k.kind} icon={k.kind} title={k.title} verb={k.verb} to={k.path}>
            <KindCount s={of(k.kind)} kind={k.kind} />
          </Tile>
        ))}
        {operator && (
          <Tile icon="reports" title="Reports" verb="Who holds what, and what changed, as a table or a CSV" to="/reports">
            {reports.data ? <span className="tile-count quiet">{reports.data.length} reports</span> : <span className="tile-count quiet">…</span>}
          </Tile>
        )}
      </nav>

      <Waiting user={user} />
    </>
  );
}

function Tile({ icon, title, verb, to, children }: { icon: IconName; title: string; verb: string; to: string; children: React.ReactNode }) {
  return (
    <Link to={to} className="tile">
      <span className="tile-icon"><Icon name={icon} size={28} /></span>
      <span className="tile-title">{title}</span>
      <span className="tile-verb">{verb}</span>
      {children}
    </Link>
  );
}

/** What a workflow's tile says: open cases first, else whomay's prompts. */
function KindCount({ s, kind }: { s: KindSummary | undefined; kind: CaseKind }) {
  if (!s) return <span className="tile-count quiet">…</span>;
  if (s.open > 0) return <span className="tile-count">{s.open} open {s.open === 1 ? "case" : "cases"}</span>;
  if (s.prompts > 0) {
    const what = kind === "joiner" ? "new in the people source" : kind === "suspender" ? "suspended at the source" : "to look at";
    return <span className="tile-count">{s.prompts} {what}</span>;
  }
  return <span className="tile-count quiet">Nothing waiting</span>;
}

export function schedule(secs: number | null | undefined): string {
  if (!secs) return "Manual";
  if (secs % 86400 === 0) return `Every ${secs / 86400 === 1 ? "day" : `${secs / 86400} days`}`;
  if (secs % 3600 === 0) return `Every ${secs / 3600 === 1 ? "hour" : `${secs / 3600} hours`}`;
  return `Every ${Math.round(secs / 60)} min`;
}
