import { Link } from "react-router";
import type { EntitlementBrief } from "../api/client";

/**
 * How a principal comes to hold something: directly, through a chain of
 * memberships, or both. One line per path, shortest first. Each hop is a
 * membership entitlement; clicking one goes to the group or role that
 * carries it.
 */
export function PathChain({
  paths,
  hopLink,
}: {
  paths: EntitlementBrief[][];
  hopLink?: (hop: EntitlementBrief) => string | undefined;
}) {
  if (paths.length === 0) return null;
  return (
    <span className="paths">
      {paths.map((via, i) =>
        via.length === 0 ? (
          <span className="path" key="direct"><span className="direct">Direct</span></span>
        ) : (
          <span className="path" key={via.map((h) => h.id).join(">") || i}>
            <span className="origin" aria-hidden="true" />
            {via.map((hop) => {
              const to = hopLink?.(hop);
              return (
                <span className="hop" key={hop.id}>
                  {to ? <Link to={to}>{hop.display_name}</Link> : <span className="stop">{hop.display_name}</span>}
                </span>
              );
            })}
          </span>
        ),
      )}
    </span>
  );
}
