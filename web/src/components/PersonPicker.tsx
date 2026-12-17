import { useState } from "react";
import { useSearch } from "../api/client";

/**
 * Type a name or email, pick a person. Used wherever something is linked
 * to a person: an account, a manager, a console user, a merge.
 */
export function PersonPicker({
  onPick,
  exclude = [],
  placeholder = "Type a name or email",
  children,
}: {
  onPick: (id: string, name: string) => void;
  exclude?: string[];
  placeholder?: string;
  /** Extra choices shown above the results, e.g. "Nobody". */
  children?: React.ReactNode;
}) {
  const [q, setQ] = useState("");
  const results = useSearch(q);
  const people = (results.data ?? [])
    .filter((h) => h.kind === "person" && !exclude.includes(h.id))
    .slice(0, 8);
  return (
    <div className="panel picker">
      <input type="search" placeholder={placeholder} value={q} onChange={(e) => setQ(e.target.value)} autoFocus />
      <ul className="choices">
        {children}
        {people.map((h) => (
          <li key={h.id}>
            <button type="button" className="quiet" onClick={() => onPick(h.id, h.display_name)}>{h.display_name}</button>{" "}
            <span className="muted">{h.detail}</span>
          </li>
        ))}
        {q && !results.isPending && people.length === 0 && <li className="muted">No person matches.</li>}
      </ul>
    </div>
  );
}
