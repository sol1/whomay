import { Link } from "react-router";
import type { EntitlementBrief } from "../api/client";

/**
 * How a principal comes to hold something: directly, or through a chain of
 * memberships. Each hop is a membership entitlement; clicking one goes to
 * the group or role that carries it.
 */
export function PathChain({
  via,
  hopLink,
}: {
  via: EntitlementBrief[];
  hopLink?: (hop: EntitlementBrief) => string | undefined;
}) {
  if (via.length === 0) return <span className="path"><span className="direct">Direct</span></span>;
  return (
    <span className="path">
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
  );
}
