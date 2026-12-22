import type { ReactNode } from "react";

export type IconName =
  | "workflows"
  | "apps"
  | "people"
  | "reports"
  | "admin"
  | "joiner"
  | "mover"
  | "leaver"
  | "suspender";

/** One stroke family, drawn on a 24-unit grid; colour comes from the text. */
const SHAPES: Record<IconName, ReactNode> = {
  workflows: (
    <>
      <path d="M9.5 6h11M9.5 12h11M9.5 18h11" />
      <path d="M3.5 6.3l1.3 1.3L7.3 5" />
      <path d="M3.5 12.3l1.3 1.3L7.3 11" />
      <path d="M3.5 18.3l1.3 1.3L7.3 17" />
    </>
  ),
  apps: (
    <>
      <rect x="3.5" y="3.5" width="7" height="7" rx="1.5" />
      <rect x="13.5" y="3.5" width="7" height="7" rx="1.5" />
      <rect x="3.5" y="13.5" width="7" height="7" rx="1.5" />
      <rect x="13.5" y="13.5" width="7" height="7" rx="1.5" />
    </>
  ),
  people: (
    <>
      <circle cx="9" cy="8" r="3.25" />
      <path d="M3.5 19.5c0-3.2 2.5-5.5 5.5-5.5s5.5 2.3 5.5 5.5" />
      <circle cx="17" cy="9" r="2.5" />
      <path d="M16.5 14.5c2.4.4 4 2.3 4 5" />
    </>
  ),
  reports: (
    <>
      <rect x="3.5" y="4" width="17" height="16" rx="1.5" />
      <path d="M3.5 9.5h17M9.5 9.5V20M3.5 14.75h17" />
    </>
  ),
  admin: (
    <>
      <path d="M4 7h3M11 7h9M4 12h9M17 12h3M4 17h2M10 17h10" />
      <circle cx="9" cy="7" r="2" />
      <circle cx="15" cy="12" r="2" />
      <circle cx="8" cy="17" r="2" />
    </>
  ),
  joiner: (
    <>
      <circle cx="10" cy="8" r="3.25" />
      <path d="M3.5 19.5c0-3.4 2.9-5.5 6.5-5.5 1.3 0 2.5.3 3.5.8" />
      <path d="M18 13.5v7M14.5 17h7" />
    </>
  ),
  mover: (
    <>
      <path d="M4 8h14.5M15.5 5l3 3-3 3" />
      <path d="M20 16H5.5M8.5 13l-3 3 3 3" />
    </>
  ),
  leaver: (
    <>
      <circle cx="10" cy="8" r="3.25" />
      <path d="M3.5 19.5c0-3.4 2.9-5.5 6.5-5.5 1.3 0 2.5.3 3.5.8" />
      <path d="M14.5 17h6.5M18.5 14.5l2.5 2.5-2.5 2.5" />
    </>
  ),
  suspender: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M10 9v6M14 9v6" />
    </>
  ),
};

export function Icon({ name, size = 20 }: { name: IconName; size?: number }) {
  return (
    <svg
      className="icon"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.75"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {SHAPES[name]}
    </svg>
  );
}
