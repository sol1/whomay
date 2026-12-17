import { useMemo, useState } from "react";
import { Link } from "react-router";
import type { OrgNode } from "../api/client";
import { StatusPill } from "./StatusPill";

type TreeNode = { node: OrgNode; children: TreeNode[] };

/** Builds the forest from manager links. Lines cannot loop, so this ends. */
export function buildTree(nodes: OrgNode[]): { roots: TreeNode[]; byId: Map<string, TreeNode> } {
  const byId = new Map<string, TreeNode>();
  for (const node of nodes) byId.set(node.id, { node, children: [] });
  const roots: TreeNode[] = [];
  for (const t of byId.values()) {
    const parent = t.node.manager_id ? byId.get(t.node.manager_id) : undefined;
    if (parent) parent.children.push(t);
    else roots.push(t);
  }
  const byName = (a: TreeNode, b: TreeNode) => a.node.display_name.localeCompare(b.node.display_name);
  const sort = (list: TreeNode[]) => {
    list.sort((a, b) => b.children.length - a.children.length || byName(a, b));
    for (const t of list) sort(t.children);
  };
  sort(roots);
  return { roots, byId };
}

function countBelow(t: TreeNode): number {
  return t.children.reduce((n, c) => n + 1 + countBelow(c), 0);
}

/**
 * The org chart as an indented tree: managers with their reports nested
 * under them. People with reports open by default; a branch can be
 * folded. People with nobody above or below are listed separately as the
 * ones still to place.
 */
export function OrgChart({ nodes, admin }: { nodes: OrgNode[]; admin: boolean }) {
  const active = useMemo(() => nodes.filter((n) => n.status !== "deprovisioned"), [nodes]);
  const { roots } = useMemo(() => buildTree(active), [active]);
  const trees = roots.filter((r) => r.children.length > 0);
  const loose = roots.filter((r) => r.children.length === 0);
  const leaversWithReports = useMemo(() => {
    const activeIds = new Set(active.map((n) => n.id));
    return nodes.filter((n) => n.status === "deprovisioned" && nodes.some((m) => m.manager_id === n.id && activeIds.has(m.id)));
  }, [nodes, active]);

  if (nodes.length === 0) return <div className="empty">No people yet.</div>;
  return (
    <>
      {trees.length === 0 && (
        <div className="notice" style={{ marginBottom: "1rem" }}>
          Nobody reports to anyone yet. Set the manager field in the people source and sync, or set managers here{admin ? " from each person's page" : ""}.
        </div>
      )}
      {trees.map((t) => (
        <ul className="org-tree" key={t.node.id}>
          <Branch tree={t} depth={0} />
        </ul>
      ))}
      {leaversWithReports.length > 0 && (
        <section>
          <h2>Reports to someone who has left</h2>
          <p>These people have left, but others still report to them. Move the reports to a current manager.</p>
          <ul className="org-tree">
            {leaversWithReports.map((n) => (
              <li key={n.id} className="org-node">
                <Link to={`/people/${n.id}`}>{n.display_name}</Link> <StatusPill status={n.status} />
                <span className="muted"> {nodes.filter((m) => m.manager_id === n.id).length} still report here</span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {loose.length > 0 && (
        <section>
          <h2>Not placed yet</h2>
          <p>Nobody above them and nobody below. Usually the manager field is empty in the people source{admin ? "; it can also be set on the person's page" : ""}.</p>
          <ul className="org-loose">
            {loose.map((t) => (
              <li key={t.node.id}>
                <Link to={`/people/${t.node.id}`}>{t.node.display_name}</Link>
                {t.node.title && <span className="muted"> {t.node.title}</span>}
                {t.node.department && <span className="muted">, {t.node.department}</span>}
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}

function Branch({ tree, depth }: { tree: TreeNode; depth: number }) {
  const [open, setOpen] = useState(depth < 3);
  const below = countBelow(tree);
  const n = tree.node;
  return (
    <li className="org-node">
      <div className="org-row">
        {tree.children.length > 0 ? (
          <button type="button" className="fold" aria-expanded={open} onClick={() => setOpen((o) => !o)} aria-label={open ? "Fold" : "Unfold"}>
            {open ? "–" : "+"}
          </button>
        ) : (
          <span className="fold leaf" aria-hidden="true" />
        )}
        <Link to={`/people/${n.id}`}>{n.display_name}</Link>
        {n.title && <span className="muted">{n.title}</span>}
        {n.department && <span className="dept">{n.department}</span>}
        {n.status !== "active" && <StatusPill status={n.status} />}
        {n.manager_source === "manual" && <span className="muted" title="Set in whomay, not by the people source">set by hand</span>}
        {tree.children.length > 0 && (
          <span className="muted reports-count">
            {tree.children.length} {tree.children.length === 1 ? "report" : "reports"}{below > tree.children.length ? `, ${below} in all` : ""}
          </span>
        )}
      </div>
      {open && tree.children.length > 0 && (
        <ul>
          {tree.children.map((c) => <Branch key={c.node.id} tree={c} depth={depth + 1} />)}
        </ul>
      )}
    </li>
  );
}
