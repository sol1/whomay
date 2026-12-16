import { Link, useSearchParams } from "react-router";
import { useSearch } from "../api/client";
import { SearchForm } from "../components/SearchForm";
import { EmptyRow, ErrorNotice, Loading, TableWrap } from "../components/Table";

export function SearchPage() {
  const [params] = useSearchParams();
  const q = params.get("q") ?? "";
  const results = useSearch(q);
  return (
    <>
      <div className="page-head">
        <div>
          <h1>Results for “{q}”</h1>
        </div>
      </div>
      <div style={{ maxWidth: "44rem", marginBottom: "1.5rem" }}>
        <SearchForm key={q} initial={q} />
      </div>
      {results.isPending && q && <Loading what="results" />}
      {results.isError && <ErrorNotice error={results.error} />}
      {results.data && (
        <TableWrap>
          <thead>
            <tr><th>Name</th><th>What</th><th>Detail</th><th>System</th></tr>
          </thead>
          <tbody>
            {results.data.length === 0 && (
              <EmptyRow cols={4}>Nothing matches “{q}”. Try part of a name, an email, or a login.</EmptyRow>
            )}
            {results.data.map((h) => (
              <tr key={`${h.kind}-${h.id}`}>
                <td><Link to={h.kind === "account" ? `/accounts/${h.id}` : `/resources/${h.id}`}>{h.display_name}</Link></td>
                <td>{h.kind === "account" ? "Account" : h.detail}</td>
                <td className="muted">{h.kind === "account" ? h.detail : ""}</td>
                <td><Link to={`/systems/${h.system.slug}`}>{h.system.name}</Link></td>
              </tr>
            ))}
          </tbody>
        </TableWrap>
      )}
    </>
  );
}
