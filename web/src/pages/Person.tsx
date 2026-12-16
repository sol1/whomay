import { Link, useParams } from "react-router";
import { usePerson } from "../api/client";
import { StatusPill } from "../components/StatusPill";
import { TimeAgo } from "../components/TimeAgo";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

export function PersonPage() {
  const { id = "" } = useParams();
  const q = usePerson(id);
  if (q.isPending) return <Loading what="person" />;
  if (q.isError) return <ErrorNotice error={q.error} />;
  const { person, accounts } = q.data;
  const elsewhere = accounts.filter((a) => a.system.slug !== person.source_system?.slug);
  return (
    <>
      <div className="page-head">
        <div>
          <div className="crumbs"><Link to="/people">People</Link><span>{person.display_name}</span></div>
          <h1>{person.display_name}</h1>
          <p className="subtitle">
            <StatusPill status={person.status} />{" "}
            {person.primary_email && <b>{person.primary_email}</b>}
            {person.source_system
              ? <> From <Link to={`/systems/${person.source_system.slug}`}>{person.source_system.name}</Link>, known since <TimeAgo at={person.since} />.</>
              : <> Not from an identity source.</>}
          </p>
          {person.status === "deprovisioned" && elsewhere.length > 0 && (
            <div className="notice bad" style={{ marginTop: "0.75rem" }}>
              This person has left but still holds {elsewhere.length} {elsewhere.length === 1 ? "account" : "accounts"} elsewhere.
            </div>
          )}
        </div>
      </div>

      <h2>Accounts</h2>
      <p>Every account matched to this person. Open one to see what it may do.</p>
      <TableWrap>
        <thead>
          <tr><th>System</th><th>Account</th><th>Identifier</th><th className="num">Grants</th><th className="when">Since</th></tr>
        </thead>
        <tbody>
          {accounts.length === 0 && <EmptyRow cols={5}>No current accounts.</EmptyRow>}
          {accounts.map((a) => (
            <tr key={a.id}>
              <td><Link to={`/systems/${a.system.slug}`}>{a.system.name}</Link></td>
              <td><Link to={`/accounts/${a.id}`}>{a.display_name}</Link></td>
              <td className="muted">{a.external_id}</td>
              <td className="num">{a.grants}</td>
              <td className="when"><TimeAgo at={a.since} /></td>
            </tr>
          ))}
        </tbody>
      </TableWrap>
    </>
  );
}
