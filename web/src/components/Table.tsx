import type { ReactNode } from "react";

export function TableWrap({ children, className }: { children: ReactNode; className?: string }) {
  return <div className="table-wrap"><table className={className}>{children}</table></div>;
}

export function EmptyRow({ cols, children }: { cols: number; children: ReactNode }) {
  return <tr className="empty"><td colSpan={cols}>{children}</td></tr>;
}

export function Loading({ what }: { what: string }) {
  return <div className="loading">Loading {what}…</div>;
}

export function ErrorNotice({ error }: { error: unknown }) {
  const message = error instanceof Error ? error.message : String(error);
  return <div className="notice bad">Could not load this: {message}</div>;
}
