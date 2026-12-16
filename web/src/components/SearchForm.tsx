import { useState, type FormEvent } from "react";
import { useNavigate } from "react-router";

export function SearchForm({
  initial = "",
  large = false,
  autoFocus = false,
}: {
  initial?: string;
  large?: boolean;
  autoFocus?: boolean;
}) {
  const [q, setQ] = useState(initial);
  const navigate = useNavigate();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const trimmed = q.trim();
    if (trimmed) void navigate(`/search?q=${encodeURIComponent(trimmed)}`);
  };
  return (
    <form role="search" onSubmit={submit}>
      <input
        type="search"
        value={q}
        onChange={(e) => setQ(e.target.value)}
        placeholder={large ? "A person, group, app or identifier" : "Search"}
        aria-label="Search accounts and resources"
        autoFocus={autoFocus}
      />
      <button type="submit">Search</button>
    </form>
  );
}
