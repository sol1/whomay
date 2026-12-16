import createClient from "openapi-fetch";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { components, paths } from "./schema";

export type Schemas = components["schemas"];
export type SystemSummary = Schemas["SystemSummary"];
export type SyncRunRow = Schemas["SyncRunRow"];
export type AccountRow = Schemas["AccountRow"];
export type GrantRow = Schemas["GrantRow"];
export type ResourceRow = Schemas["ResourceRow"];
export type AccountAccess = Schemas["AccountAccess"];
export type ResourceDetail = Schemas["ResourceDetail"];
export type SearchHit = Schemas["SearchHit"];
export type EntitlementBrief = Schemas["EntitlementBrief"];

export const api = createClient<paths>({ baseUrl: "/" });

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
  ) {
    super(message);
  }
}

async function unwrap<T>(
  call: Promise<{ data?: T; error?: unknown; response: Response }>,
): Promise<T> {
  const { data, error, response } = await call;
  if (error !== undefined || data === undefined) {
    const message =
      typeof error === "object" && error && "error" in error
        ? String((error as { error: unknown }).error)
        : `request failed (${response.status})`;
    throw new ApiError(response.status, message);
  }
  return data;
}

export function useSystems() {
  return useQuery({
    queryKey: ["systems"],
    queryFn: () => unwrap(api.GET("/api/v1/systems")),
  });
}

export function useSyncRuns(slug: string) {
  return useQuery({
    queryKey: ["systems", slug, "syncs"],
    queryFn: () =>
      unwrap(api.GET("/api/v1/systems/{slug}/syncs", { params: { path: { slug } } })),
    refetchInterval: (q) =>
      q.state.data?.some((r) => r.status === "running") ? 2000 : false,
  });
}

export function useAccounts(slug: string) {
  return useQuery({
    queryKey: ["systems", slug, "accounts"],
    queryFn: () =>
      unwrap(api.GET("/api/v1/systems/{slug}/accounts", { params: { path: { slug } } })),
  });
}

export function useResources(slug: string, type: string | null) {
  return useQuery({
    queryKey: ["systems", slug, "resources", type],
    queryFn: () =>
      unwrap(
        api.GET("/api/v1/systems/{slug}/resources", {
          params: { path: { slug }, query: type ? { type } : {} },
        }),
      ),
  });
}

export function useGrants(slug: string, limit = 500) {
  return useQuery({
    queryKey: ["systems", slug, "grants", limit],
    queryFn: () =>
      unwrap(
        api.GET("/api/v1/systems/{slug}/grants", {
          params: { path: { slug }, query: { limit } },
        }),
      ),
  });
}

export function useAccountAccess(id: string) {
  return useQuery({
    queryKey: ["accounts", id, "access"],
    queryFn: () =>
      unwrap(api.GET("/api/v1/accounts/{id}/access", { params: { path: { id } } })),
  });
}

export function useResource(id: string) {
  return useQuery({
    queryKey: ["resources", id],
    queryFn: () => unwrap(api.GET("/api/v1/resources/{id}", { params: { path: { id } } })),
  });
}

export function useSearch(q: string) {
  return useQuery({
    queryKey: ["search", q],
    queryFn: () => unwrap(api.GET("/api/v1/search", { params: { query: { q } } })),
    enabled: q.trim().length > 0,
  });
}

/** Starts a sync and refreshes everything that shows sync state. */
export function useStartSync(slug: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () =>
      unwrap(api.POST("/api/v1/systems/{slug}/sync", { params: { path: { slug } } })),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: ["systems"] });
    },
  });
}
