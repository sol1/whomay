import { Link } from "react-router";
import type { AppRef } from "../api/client";
import { LayerPill } from "../pages/AppPage";

/**
 * The apps a workflow item leads to, as a trailing clause: ", for VPN
 * Connect". Nothing when no app is defined over the grant or account.
 */
export function ForApps({ apps }: { apps: AppRef[] }) {
  if (apps.length === 0) return null;
  return (
    <>
      <span className="muted">, for </span>
      {apps.map((a, n) => (
        <span key={`${a.slug}:${a.layer}`}>
          {n > 0 && <span className="muted">, </span>}
          <Link to={`/apps/${a.slug}`}>{a.name}</Link> <LayerPill layers={[a.layer]} />
        </span>
      ))}
    </>
  );
}
