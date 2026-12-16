import { useEffect, useRef } from "react";
import cytoscape, { type ElementDefinition } from "cytoscape";
import type { AccountAccess } from "../api/client";

const INK = "#1c2321";
const MAY = "#1f7a6e";
const MAY_SOFT = "#e3f1ee";
const LINE = "#c3c9c4";

/**
 * The account at the root, the memberships it passes through, and the
 * entitlements it ends up holding. Direct grants are edges from the account
 * straight to the entitlement.
 */
export function AccessGraph({ access }: { access: AccountAccess }) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const container = ref.current;
    if (!container) return;
    const elements = buildElements(access);
    const cy = cytoscape({
      container,
      elements,
      userZoomingEnabled: true,
      boxSelectionEnabled: false,
      style: [
        {
          selector: "node",
          style: {
            label: "data(label)",
            "font-family": "Public Sans Variable, Public Sans, system-ui, sans-serif",
            "font-size": 11,
            "text-wrap": "wrap",
            "text-max-width": "140px",
            "text-valign": "center",
            "text-halign": "center",
            shape: "round-rectangle",
            width: "label",
            height: "label",
            padding: "8px",
            "background-color": "#ffffff",
            "border-width": 1.5,
            "border-color": LINE,
            color: INK,
          },
        },
        {
          selector: "node.account",
          style: { "background-color": INK, "border-color": INK, color: "#ffffff", "font-weight": 600 },
        },
        {
          selector: "node.membership",
          style: { "background-color": MAY_SOFT, "border-color": MAY, color: MAY },
        },
        {
          selector: "edge",
          style: {
            width: 1.5,
            "line-color": LINE,
            "target-arrow-color": LINE,
            "target-arrow-shape": "triangle",
            "arrow-scale": 0.8,
            "curve-style": "bezier",
          },
        },
        { selector: "edge.via", style: { "line-color": MAY, "target-arrow-color": MAY } },
      ],
      layout: {
        name: "concentric",
        concentric: (node) => (node.hasClass("account") ? 3 : node.hasClass("membership") ? 2 : 1),
        levelWidth: () => 1,
        minNodeSpacing: 24,
        padding: 24,
        avoidOverlap: true,
      },
    });
    return () => cy.destroy();
  }, [access]);

  return (
    <>
      <div className="graph-panel" ref={ref} role="img" aria-label="Access graph" />
      <div className="graph-legend">
        <span><i style={{ background: INK }} />Account</span>
        <span><i style={{ background: MAY_SOFT, border: `1.5px solid ${MAY}` }} />Membership</span>
        <span><i style={{ background: "#fff", border: `1.5px solid ${LINE}` }} />Entitlement</span>
      </div>
    </>
  );
}

function buildElements(access: AccountAccess): ElementDefinition[] {
  const nodes = new Map<string, ElementDefinition>();
  const edges = new Map<string, ElementDefinition>();
  const accountId = `a:${access.account.id}`;
  nodes.set(accountId, {
    data: { id: accountId, label: access.account.display_name },
    classes: "account",
  });
  for (const e of access.effective) {
    const target = `e:${e.entitlement.id}`;
    nodes.set(target, {
      data: {
        id: target,
        label: `${e.entitlement.display_name}\n${e.entitlement.resource.display_name}`,
      },
    });
    for (const via of e.paths) {
      let from = accountId;
      for (const hop of via) {
        const id = `m:${hop.id}`;
        nodes.set(id, { data: { id, label: hop.display_name }, classes: "membership" });
        edges.set(`${from}>${id}`, { data: { source: from, target: id }, classes: "via" });
        from = id;
      }
      edges.set(`${from}>${target}`, {
        data: { source: from, target },
        classes: via.length ? "via" : "",
      });
    }
  }
  return [...nodes.values(), ...edges.values()];
}
