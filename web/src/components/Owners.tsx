import { useState } from "react";
import { Link } from "react-router";
import { useChangeOwner, useOwners, type OwnerRow, type OwnerSubject } from "../api/client";
import { PersonPicker } from "./PersonPicker";

const LEVEL: Record<string, string> = {
  system: "default for the whole source",
  resource: "on this resource",
  entitlement: "on this entitlement",
  app: "on this app",
};

function how(o: OwnerRow, kind: OwnerSubject): string {
  if (o.source === "connector") return "the source says so";
  if (o.level !== kind) return LEVEL[o.level] ?? o.level;
  return "set in whomay";
}

/**
 * Who answers for a source, a resource or an app, with where each owner comes from,
 * and the controls to change the ones set in whomay. Owners decide
 * approvals and reviews for what they own.
 */
export function Owners({ kind, id, admin }: { kind: OwnerSubject; id: string; admin: boolean }) {
  const q = useOwners(kind, id);
  const change = useChangeOwner(kind, id);
  const [picking, setPicking] = useState(false);
  if (q.isPending || q.isError) return null;
  const { direct, resolved } = q.data;
  const label = kind === "system" ? "Default owner" : "Owner";
  return (
    <div className="owners">
      <p>
        {resolved.length === 0 ? (
          <>
            <b>{label}:</b> <span className="attention">nobody</span>
            {kind !== "system" && kind !== "app" && <span className="muted">, and the source has no default owner</span>}.
          </>
        ) : (
          <>
            <b>{resolved.length === 1 ? label : `${label}s`}:</b>{" "}
            {resolved.map((o, i) => (
              <span key={`${o.person.id}-${o.source}-${o.level}`}>
                {i > 0 && ", "}
                <Link to={`/people/${o.person.id}`}>{o.person.display_name}</Link>
                <span className="muted"> ({how(o, kind)})</span>
              </span>
            ))}
            .
          </>
        )}
      </p>
      {admin && (
        <div className="actions-inline">
          <button className="quiet" onClick={() => setPicking((p) => !p)}>{resolved.length ? "Add an owner" : `Set ${label.toLowerCase()}`}</button>
          {direct
            .filter((o) => o.source === "manual")
            .map((o) => (
              <button key={o.person.id} className="quiet" onClick={() => change.mutate({ identity_id: o.person.id, remove: true })}>
                Remove {o.person.display_name}
              </button>
            ))}
        </div>
      )}
      {picking && (
        <PersonPicker exclude={direct.map((o) => o.person.id)} onPick={(pid) => { change.mutate({ identity_id: pid }); setPicking(false); }} />
      )}
      {change.isError && <div className="notice bad" style={{ marginTop: "0.5rem" }}>{change.error.message}</div>}
    </div>
  );
}
