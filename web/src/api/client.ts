import createClient from "openapi-fetch";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { components, paths } from "./schema";

export type Schemas = components["schemas"];
export type SystemSummary = Schemas["SystemSummary"];
export type SystemInput = Schemas["SystemInput"];
export type SyncRunRow = Schemas["SyncRunRow"];
export type AccountRow = Schemas["AccountRow"];
export type AccountWithSystem = Schemas["AccountWithSystem"];
export type GrantRow = Schemas["GrantRow"];
export type ResourceRow = Schemas["ResourceRow"];
export type AccountAccess = Schemas["AccountAccess"];
export type ResourceDetail = Schemas["ResourceDetail"];
export type SearchHit = Schemas["SearchHit"];
export type EntitlementBrief = Schemas["EntitlementBrief"];
export type PersonRow = Schemas["PersonRow"];
export type PersonRef = Schemas["PersonRef"];
export type PersonDetail = Schemas["PersonDetail"];
export type OrgNode = Schemas["OrgNode"];
export type LineSource = Schemas["LineSource"];
export type Duplicate = Schemas["Duplicate"];
export type OwnerRow = Schemas["OwnerRow"];
export type OwnerSubject = Schemas["OwnerSubject"];
export type Owned = Schemas["Owned"];
export type Campaign = Schemas["Campaign"];
export type ReviewItem = Schemas["ReviewItem"];
export type ReviewKind = Schemas["ReviewKind"];
export type Decision = Schemas["Decision"];
export type AccessRequest = Schemas["Request"];
export type RequestPreview = Schemas["RequestPreview"];
export type RequestStatus = Schemas["RequestStatus"];
export type Case = Schemas["Case"];
export type CaseItem = Schemas["CaseItem"];
export type CaseKind = Schemas["CaseKind"];
export type ItemAction = Schemas["ItemAction"];
export type CasePrompt = Schemas["Prompt"];
export type KindSummary = Schemas["KindSummary"];
export type OpenCase = Schemas["OpenCase"];
export type Proposed = Schemas["Proposed"];
export type Bundle = Schemas["Bundle"];
export type BundleItem = Schemas["BundleItem"];
export type BundleInput = Schemas["BundleInput"];
export type BundleItemInput = Schemas["BundleItemInput"];
export type AppChoices = Schemas["AppChoices"];
export type ProposedInput = Schemas["ProposedInput"];
export type ReportDef = Schemas["ReportDef"];
export type Report = Schemas["Report"];
export type UserRow = Schemas["UserRow"];
export type AuthInfo = Schemas["AuthInfo"];
export type Notification = Schemas["Notification"];
export type Role = Schemas["Role"];
export type Overview = Schemas["Overview"];
export type AppRow = Schemas["AppRow"];
export type AppInput = Schemas["AppInput"];
export type AppDetail = Schemas["AppDetail"];
export type BackingRow = Schemas["BackingRow"];
export type BackingInput = Schemas["BackingInput"];
export type BackingKind = Schemas["BackingKind"];
export type Holder = Schemas["Holder"];
export type Suggestion = Schemas["Suggestion"];
export type AppHeld = Schemas["AppHeld"];
export type Layer = Schemas["Layer"];
export type AppRef = Schemas["AppRef"];
export type NetworkReach = Schemas["NetworkReach"];

export const api = createClient<paths>({ baseUrl: "/" });

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
  ) {
    super(message);
  }
}

/** Fired when any request comes back 401, so the app can show the login page. */
export const UNAUTHORIZED_EVENT = "whomay:unauthorized";

async function unwrap<T>(
  call: Promise<{ data?: T; error?: unknown; response: Response }>,
): Promise<T> {
  const { data, error, response } = await call;
  // The session query's own 401 is the signal the app gates on, and a
  // failed login or logout is not a lost session: none of those fires the
  // event, or the app would refetch the session while it is still fetching.
  if (response.status === 401 && !/\/api\/v1\/auth\/(me|login|logout)$/.test(new URL(response.url, window.location.href).pathname)) {
    window.dispatchEvent(new Event(UNAUTHORIZED_EVENT));
  }
  if (error !== undefined || (data === undefined && response.status !== 204)) {
    const message =
      typeof error === "object" && error && "error" in error
        ? String((error as { error: unknown }).error)
        : `request failed (${response.status})`;
    throw new ApiError(response.status, message);
  }
  return data as T;
}

// ---- session ----

export function useMe() {
  return useQuery({
    queryKey: ["me"],
    queryFn: () => unwrap(api.GET("/api/v1/auth/me")),
    retry: false,
    staleTime: 60_000,
  });
}

export function useAuthConfig() {
  return useQuery({
    queryKey: ["auth", "config"],
    queryFn: () => unwrap(api.GET("/api/v1/auth/config")),
    staleTime: 300_000,
  });
}

export function useNotifications(limit = 50) {
  return useQuery({
    queryKey: ["notifications", limit],
    queryFn: () => unwrap(api.GET("/api/v1/notifications", { params: { query: { limit } } })),
  });
}

export function useLogin() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { username: string; password: string }) =>
      unwrap(api.POST("/api/v1/auth/login", { body })),
    onSuccess: () => client.invalidateQueries(),
  });
}

export function useLogout() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => unwrap(api.POST("/api/v1/auth/logout")),
    // Refetch the session first, so the app shows the login page, then
    // drop everything else: the next person to sign in starts clean.
    onSettled: async () => {
      await client.invalidateQueries({ queryKey: ["me"] });
      client.removeQueries({ predicate: (q) => q.queryKey[0] !== "me" });
    },
  });
}

export function useChangePassword() {
  return useMutation({
    mutationFn: (body: { current_password: string; new_password: string }) =>
      unwrap(api.PUT("/api/v1/auth/password", { body })),
  });
}

// ---- overview, systems ----

export function useOverview() {
  return useQuery({
    queryKey: ["overview"],
    queryFn: () => unwrap(api.GET("/api/v1/overview")),
  });
}

export function useSystems() {
  return useQuery({
    queryKey: ["systems"],
    queryFn: () => unwrap(api.GET("/api/v1/sources")),
  });
}

export function useSaveSystem() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ existing, input }: { existing: boolean; input: SystemInput }) =>
      existing
        ? unwrap(api.PUT("/api/v1/sources/{slug}", { params: { path: { slug: input.slug } }, body: input }))
        : unwrap(api.POST("/api/v1/sources", { body: input })),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["systems"] });
      void client.invalidateQueries({ queryKey: ["overview"] });
    },
  });
}

export function useSyncRuns(slug: string) {
  return useQuery({
    queryKey: ["systems", slug, "syncs"],
    queryFn: () =>
      unwrap(api.GET("/api/v1/sources/{slug}/syncs", { params: { path: { slug } } })),
    refetchInterval: (q) =>
      q.state.data?.some((r) => r.status === "running") ? 2000 : false,
  });
}

export function useAccounts(slug: string) {
  return useQuery({
    queryKey: ["systems", slug, "accounts"],
    queryFn: () =>
      unwrap(api.GET("/api/v1/sources/{slug}/accounts", { params: { path: { slug } } })),
  });
}

export function useResources(slug: string, type: string | null) {
  return useQuery({
    queryKey: ["systems", slug, "resources", type],
    queryFn: () =>
      unwrap(
        api.GET("/api/v1/sources/{slug}/resources", {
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
        api.GET("/api/v1/sources/{slug}/grants", {
          params: { path: { slug }, query: { limit } },
        }),
      ),
  });
}

export function useStartSync(slug: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () =>
      unwrap(api.POST("/api/v1/sources/{slug}/sync", { params: { path: { slug } } })),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: ["systems"] });
    },
  });
}

// ---- apps ----

export function useApps() {
  return useQuery({
    queryKey: ["apps"],
    queryFn: () => unwrap(api.GET("/api/v1/apps")),
  });
}

export function useAppSuggestions() {
  return useQuery({
    queryKey: ["apps", "suggestions"],
    queryFn: () => unwrap(api.GET("/api/v1/apps/suggestions")),
  });
}

export function useApp(slug: string) {
  return useQuery({
    queryKey: ["apps", slug],
    queryFn: () => unwrap(api.GET("/api/v1/apps/{slug}", { params: { path: { slug } } })),
  });
}

function forgetApps(client: ReturnType<typeof useQueryClient>) {
  void client.invalidateQueries({ queryKey: ["apps"] });
  void client.invalidateQueries({ queryKey: ["overview"] });
  void client.invalidateQueries({ queryKey: ["people"] });
}

export function useSaveApp() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ slug, input }: { slug: string | null; input: AppInput }) =>
      slug
        ? unwrap(api.PUT("/api/v1/apps/{slug}", { params: { path: { slug } }, body: input }))
        : unwrap(api.POST("/api/v1/apps", { body: input })),
    onSuccess: () => forgetApps(client),
  });
}

export function useDeleteApp() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (slug: string) => unwrap(api.DELETE("/api/v1/apps/{slug}", { params: { path: { slug } } })),
    onSuccess: () => forgetApps(client),
  });
}

export function useAddBacking(slug: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (input: BackingInput) =>
      unwrap(api.POST("/api/v1/apps/{slug}/backings", { params: { path: { slug } }, body: input })),
    onSuccess: () => forgetApps(client),
  });
}

export function useRemoveBacking(slug: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) =>
      unwrap(api.DELETE("/api/v1/apps/{slug}/backings/{id}", { params: { path: { slug, id } } })),
    onSuccess: () => forgetApps(client),
  });
}

/** Makes an app out of a suggestion: the app, then its one backing. */
export function useAcceptSuggestion() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: async (s: Suggestion) => {
      const app = await unwrap(api.POST("/api/v1/apps", { body: { name: s.display_name, description: "", instructions: "" } }));
      await unwrap(
        api.POST("/api/v1/apps/{slug}/backings", {
          params: { path: { slug: app.slug } },
          body: { kind: s.kind, source: s.source.slug, resource_external_id: s.resource_external_id ?? null, entitlement_external_id: null },
        }),
      );
      return app;
    },
    onSuccess: () => forgetApps(client),
  });
}

// ---- accounts, resources, search ----

export function useAccountAccess(id: string) {
  return useQuery({
    queryKey: ["accounts", id, "access"],
    queryFn: () =>
      unwrap(api.GET("/api/v1/accounts/{id}/access", { params: { path: { id } } })),
  });
}

export function useLinkIdentity(accountId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { identity_id: string | null; automatic?: boolean }) =>
      unwrap(
        api.PUT("/api/v1/accounts/{id}/identity", {
          params: { path: { id: accountId } },
          body: { identity_id: body.identity_id, automatic: body.automatic ?? false },
        }),
      ),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["accounts", accountId] });
      void client.invalidateQueries({ queryKey: ["people"] });
      void client.invalidateQueries({ queryKey: ["orphans"] });
      void client.invalidateQueries({ queryKey: ["overview"] });
    },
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

// ---- people ----

export function usePeople(status: string | null, department: string | null = null) {
  return useQuery({
    queryKey: ["people", status, department],
    queryFn: () =>
      unwrap(
        api.GET("/api/v1/people", {
          params: { query: { ...(status ? { status } : {}), ...(department ? { department } : {}) } },
        }),
      ),
  });
}

export function usePerson(id: string) {
  return useQuery({
    queryKey: ["people", "detail", id],
    queryFn: () => unwrap(api.GET("/api/v1/people/{id}", { params: { path: { id } } })),
    enabled: id !== "",
  });
}

export function useOrgChart() {
  return useQuery({
    queryKey: ["org-chart"],
    queryFn: () => unwrap(api.GET("/api/v1/org-chart")),
  });
}

export function useDuplicates() {
  return useQuery({
    queryKey: ["people", "duplicates"],
    queryFn: () => unwrap(api.GET("/api/v1/people/duplicates")),
  });
}

function invalidatePeople(client: ReturnType<typeof useQueryClient>) {
  void client.invalidateQueries({ queryKey: ["people"] });
  void client.invalidateQueries({ queryKey: ["org-chart"] });
  void client.invalidateQueries({ queryKey: ["overview"] });
}

export function useSetManager(personId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { manager_id: string | null; mode: LineSource }) =>
      unwrap(api.PUT("/api/v1/people/{id}/manager", { params: { path: { id: personId } }, body })),
    onSuccess: () => invalidatePeople(client),
  });
}

export function useMergePeople() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ duplicate, into }: { duplicate: string; into: string }) =>
      unwrap(api.POST("/api/v1/people/{id}/merge", { params: { path: { id: duplicate } }, body: { into } })),
    onSuccess: () => {
      invalidatePeople(client);
      void client.invalidateQueries({ queryKey: ["accounts"] });
      void client.invalidateQueries({ queryKey: ["users"] });
    },
  });
}

export function useSetUserIdentity() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, identity_id }: { id: string; identity_id: string | null }) =>
      unwrap(api.PUT("/api/v1/users/{id}/identity", { params: { path: { id } }, body: { identity_id } })),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["users"] });
      void client.invalidateQueries({ queryKey: ["me"] });
    },
  });
}

export function useOrphans() {
  return useQuery({
    queryKey: ["orphans"],
    queryFn: () => unwrap(api.GET("/api/v1/accounts/orphans")),
  });
}

// ---- owners ----

export function useOwners(kind: OwnerSubject, id: string) {
  return useQuery({
    queryKey: ["owners", kind, id],
    queryFn: () => unwrap(api.GET("/api/v1/owners", { params: { query: { kind, id } } })),
    enabled: id !== "",
  });
}

export function useChangeOwner(kind: OwnerSubject, id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ identity_id, remove = false }: { identity_id: string; remove?: boolean }) =>
      remove
        ? unwrap(api.DELETE("/api/v1/owners", { body: { kind, id, identity_id } }))
        : unwrap(api.PUT("/api/v1/owners", { body: { kind, id, identity_id } })),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["owners"] });
      void client.invalidateQueries({ queryKey: ["resources", id] });
      void client.invalidateQueries({ queryKey: ["people"] });
      void client.invalidateQueries({ queryKey: ["overview"] });
    },
  });
}

// ---- reviews ----

export function useCampaigns() {
  return useQuery({
    queryKey: ["reviews"],
    queryFn: () => unwrap(api.GET("/api/v1/reviews")),
  });
}

export function useCampaign(id: string, reviewer: string | null, pending: boolean) {
  return useQuery({
    queryKey: ["reviews", id, reviewer, pending],
    queryFn: () =>
      unwrap(
        api.GET("/api/v1/reviews/{id}", {
          params: { path: { id }, query: { ...(reviewer ? { reviewer } : {}), pending } },
        }),
      ),
  });
}

export function useMyReviews() {
  return useQuery({
    queryKey: ["reviews", "mine"],
    queryFn: () => unwrap(api.GET("/api/v1/reviews/mine")),
    staleTime: 30_000,
  });
}

export function useCreateCampaign() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { name: string; kind: ReviewKind; system?: string | null; privileged_only?: boolean; due_at?: string | null }) =>
      unwrap(api.POST("/api/v1/reviews", { body })),
    onSuccess: () => client.invalidateQueries({ queryKey: ["reviews"] }),
  });
}

export function useCloseCampaign() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => unwrap(api.POST("/api/v1/reviews/{id}/close", { params: { path: { id } } })),
    onSuccess: () => client.invalidateQueries({ queryKey: ["reviews"] }),
  });
}

export function useDecide() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { ids: string[]; decision: Decision; note?: string | null }) =>
      unwrap(api.POST("/api/v1/reviews/decide", { body })),
    onSuccess: () => client.invalidateQueries({ queryKey: ["reviews"] }),
  });
}

export function useRevokeItem() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => unwrap(api.POST("/api/v1/reviews/items/{id}/revoke", { params: { path: { id } } })),
    onSuccess: () => client.invalidateQueries({ queryKey: ["reviews"] }),
  });
}

// ---- requests ----

export function useRequests(all: boolean) {
  return useQuery({
    queryKey: ["requests", all],
    queryFn: () => unwrap(api.GET("/api/v1/requests", { params: { query: { all } } })),
  });
}

export function useAwaiting() {
  return useQuery({
    queryKey: ["requests", "awaiting"],
    queryFn: () => unwrap(api.GET("/api/v1/requests/awaiting")),
    staleTime: 30_000,
  });
}

export function useRequest(id: string) {
  return useQuery({
    queryKey: ["requests", "detail", id],
    queryFn: () => unwrap(api.GET("/api/v1/requests/{id}", { params: { path: { id } } })),
  });
}

export function useRequestPreview(identity_id: string | null, entitlement_id: string | null) {
  return useQuery({
    queryKey: ["requests", "preview", identity_id, entitlement_id],
    queryFn: () =>
      unwrap(
        api.GET("/api/v1/requests/preview", {
          params: { query: { identity_id: identity_id ?? "", entitlement_id: entitlement_id ?? "" } },
        }),
      ),
    enabled: !!identity_id && !!entitlement_id,
  });
}

function invalidateRequests(client: ReturnType<typeof useQueryClient>) {
  void client.invalidateQueries({ queryKey: ["requests"] });
}

export function useCreateRequest() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { identity_id?: string | null; account_id?: string | null; entitlement_id: string; justification: string }) =>
      unwrap(api.POST("/api/v1/requests", { body })),
    onSuccess: () => invalidateRequests(client),
  });
}

export function useApproveRequest(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { approve: boolean; note?: string | null }) =>
      unwrap(api.POST("/api/v1/requests/{id}/approve", { params: { path: { id } }, body })),
    onSuccess: () => invalidateRequests(client),
  });
}

export function useFulfilRequest(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (manual: boolean) =>
      unwrap(api.POST("/api/v1/requests/{id}/fulfil", { params: { path: { id } }, body: { manual } })),
    onSuccess: () => invalidateRequests(client),
  });
}

export function useCancelRequest(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => unwrap(api.POST("/api/v1/requests/{id}/cancel", { params: { path: { id } } })),
    onSuccess: () => invalidateRequests(client),
  });
}

export function useClassifyAccount(accountId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (classification: string | null) =>
      unwrap(api.PUT("/api/v1/accounts/{id}/classification", { params: { path: { id: accountId } }, body: { classification } })),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["accounts", accountId] });
      void client.invalidateQueries({ queryKey: ["people"] });
      void client.invalidateQueries({ queryKey: ["overview"] });
    },
  });
}

// ---- users (admin) ----

export function useUsers() {
  return useQuery({
    queryKey: ["users"],
    queryFn: () => unwrap(api.GET("/api/v1/users")),
  });
}

export function useCreateUser() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { username: string; display_name: string; password: string; role: Role }) =>
      unwrap(api.POST("/api/v1/users", { body })),
    onSuccess: () => client.invalidateQueries({ queryKey: ["users"] }),
  });
}

export function useUpdateUser() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({
      id,
      ...body
    }: {
      id: string;
      display_name?: string;
      role?: Role;
      password?: string;
      disabled?: boolean;
      email?: string;
    }) => unwrap(api.PUT("/api/v1/users/{id}", { params: { path: { id } }, body })),
    onSuccess: () => client.invalidateQueries({ queryKey: ["users"] }),
  });
}

/** Whether a scheduled system has gone too long without a successful sync. */
export function isStale(s: SystemSummary): boolean {
  if (!s.sync_interval_secs) return false;
  if (!s.last_success_at) return true;
  return Date.now() - new Date(s.last_success_at).getTime() > 2 * s.sync_interval_secs * 1000;
}

// ---- lifecycle cases (ADR-0020) ----

export function useCases(kind: CaseKind | null, status: "open" | "closed" | null) {
  return useQuery({
    queryKey: ["cases", kind, status],
    queryFn: () =>
      unwrap(api.GET("/api/v1/cases", { params: { query: { ...(kind ? { kind } : {}), ...(status ? { status } : {}) } } })),
  });
}

export function useCase(id: string) {
  return useQuery({
    queryKey: ["cases", "detail", id],
    queryFn: () => unwrap(api.GET("/api/v1/cases/{id}", { params: { path: { id } } })),
    enabled: !!id,
  });
}

export function useMyCaseItems() {
  return useQuery({
    queryKey: ["cases", "mine"],
    queryFn: () => unwrap(api.GET("/api/v1/cases/mine")),
  });
}

export function useCaseSummary() {
  return useQuery({
    queryKey: ["cases", "summary"],
    queryFn: () => unwrap(api.GET("/api/v1/cases/summary")),
  });
}

export function useCasePrompts(kind: CaseKind) {
  return useQuery({
    queryKey: ["cases", "prompts", kind],
    queryFn: () => unwrap(api.GET("/api/v1/cases/prompts", { params: { query: { kind } } })),
  });
}

export type ProposalSource =
  | { template: string }
  | { bundle: string }
  | { peers: string }
  | { under: string };

export function useCaseProposal(source: ProposalSource | null, person: string | null = null) {
  return useQuery({
    queryKey: ["cases", "proposal", source, person],
    queryFn: () =>
      unwrap(api.GET("/api/v1/cases/proposal", { params: { query: { ...(source ?? {}), ...(person ? { person } : {}) } } })),
    enabled: !!source,
  });
}

export function useReinstate(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => unwrap(api.POST("/api/v1/cases/{id}/reinstate", { params: { path: { id } } })),
    onSuccess: () => invalidateCases(client),
  });
}

export function useSuspensionToLeaver(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => unwrap(api.POST("/api/v1/cases/{id}/leaver", { params: { path: { id } } })),
    onSuccess: () => invalidateCases(client),
  });
}

// ---- bundles ----

export function useBundles() {
  return useQuery({
    queryKey: ["bundles"],
    queryFn: () => unwrap(api.GET("/api/v1/bundles")),
  });
}

export function useBundle(slug: string) {
  return useQuery({
    queryKey: ["bundles", slug],
    queryFn: () => unwrap(api.GET("/api/v1/bundles/{slug}", { params: { path: { slug } } })),
    enabled: !!slug,
  });
}

function invalidateBundles(client: ReturnType<typeof useQueryClient>) {
  void client.invalidateQueries({ queryKey: ["bundles"] });
  void client.invalidateQueries({ queryKey: ["cases", "proposal"] });
}

export function useSaveBundle() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ slug, input }: { slug: string | null; input: BundleInput }) =>
      slug
        ? unwrap(api.PUT("/api/v1/bundles/{slug}", { params: { path: { slug } }, body: input }))
        : unwrap(api.POST("/api/v1/bundles", { body: input })),
    onSuccess: () => invalidateBundles(client),
  });
}

export function useBundleFromPerson() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { identity_id: string; name: string; description?: string; title_match?: string | null }) =>
      unwrap(api.POST("/api/v1/bundles/from-person", { body })),
    onSuccess: () => invalidateBundles(client),
  });
}

export function useDeleteBundle() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (slug: string) => unwrap(api.DELETE("/api/v1/bundles/{slug}", { params: { path: { slug } } })),
    onSuccess: () => invalidateBundles(client),
  });
}

export function useAddBundleItem(slug: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: BundleItemInput) => unwrap(api.POST("/api/v1/bundles/{slug}/items", { params: { path: { slug } }, body })),
    onSuccess: () => invalidateBundles(client),
  });
}

export function useRemoveBundleItem(slug: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => unwrap(api.DELETE("/api/v1/bundles/{slug}/items/{id}", { params: { path: { slug, id } } })),
    onSuccess: () => invalidateBundles(client),
  });
}

export function useAppChoices(slug: string | null) {
  return useQuery({
    queryKey: ["apps", slug, "choices"],
    queryFn: () => unwrap(api.GET("/api/v1/apps/{slug}/choices", { params: { path: { slug: slug ?? "" } } })),
    enabled: !!slug,
  });
}

function invalidateCases(client: ReturnType<typeof useQueryClient>) {
  void client.invalidateQueries({ queryKey: ["cases"] });
  void client.invalidateQueries({ queryKey: ["people"] });
  void client.invalidateQueries({ queryKey: ["requests"] });
  void client.invalidateQueries({ queryKey: ["apps"] });
}

export function useOpenCase() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: OpenCase) => unwrap(api.POST("/api/v1/cases", { body })),
    onSuccess: () => invalidateCases(client),
  });
}

export function useActOnCaseItem() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, action, note }: { id: string; action: ItemAction; note?: string }) =>
      unwrap(api.POST("/api/v1/cases/items/{id}/act", { params: { path: { id } }, body: { action, note } })),
    onSuccess: () => invalidateCases(client),
  });
}

export function useRevokeCaseItem() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => unwrap(api.POST("/api/v1/cases/items/{id}/revoke", { params: { path: { id } } })),
    onSettled: () => invalidateCases(client),
  });
}

export function useRevokeCase(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => unwrap(api.POST("/api/v1/cases/{id}/revoke-all", { params: { path: { id } } })),
    onSettled: () => invalidateCases(client),
  });
}

export function useCloseCase(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (note: string | null) =>
      unwrap(api.POST("/api/v1/cases/{id}/close", { params: { path: { id } }, body: { note } })),
    onSuccess: () => invalidateCases(client),
  });
}

// ---- reports ----

export function useReports(enabled = true) {
  return useQuery({
    queryKey: ["reports"],
    queryFn: () => unwrap(api.GET("/api/v1/reports")),
    enabled,
  });
}

export function useReport(name: string) {
  return useQuery({
    queryKey: ["reports", name],
    queryFn: () => unwrap(api.GET("/api/v1/reports/{name}", { params: { path: { name }, query: {} } })),
    enabled: !!name,
  });
}

export type ConnectorType = Schemas["ConnectorType"];
export type ConnectorSetting = Schemas["ConnectorSetting"];
export type ConnectorPaste = Schemas["ConnectorPaste"];
export type SettingKind = Schemas["SettingKind"];
export type SettingStatus = Schemas["SettingStatus"];
export type ConnectorEntry = Schemas["ConnectorEntry"];
export type ConnectorCheck = Schemas["ConnectorCheck"];
export type ConnectorInput = Schemas["ConnectorInput"];

export function useConnectors() {
  return useQuery({
    queryKey: ["connectors"],
    queryFn: () => unwrap(api.GET("/api/v1/connectors")),
    staleTime: 60_000,
  });
}

/** Whether a binary is present and which of its environment settings are set, names only. */
export function useConnectorCheck(binary: string, slug: string, prefix: string | null) {
  return useQuery({
    queryKey: ["connectors", "check", binary, slug, prefix ?? ""],
    queryFn: () =>
      unwrap(api.GET("/api/v1/connectors/check", { params: { query: { binary, slug, prefix: prefix ?? undefined } } })),
    enabled: binary.trim().length > 0,
    staleTime: 15_000,
  });
}

export function useSaveConnector() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, input }: { id: string | null; input: ConnectorInput }) =>
      id
        ? unwrap(api.PUT("/api/v1/connectors/{id}", { params: { path: { id } }, body: input }))
        : unwrap(api.POST("/api/v1/connectors", { body: input })),
    onSuccess: () => void client.invalidateQueries({ queryKey: ["connectors"] }),
  });
}

export function useDeleteConnector() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => unwrap(api.DELETE("/api/v1/connectors/{id}", { params: { path: { id } } })),
    onSuccess: () => void client.invalidateQueries({ queryKey: ["connectors"] }),
  });
}

// ---- settings ----

export type SettingsView = Schemas["SettingsView"];
export type SettingsPatch = Schemas["SettingsPatch"];
export type SupportState = Schemas["SupportState"];
export type SupportAction = Schemas["SupportAction"];
export type MailSecurity = Schemas["MailSecurity"];
export type OidcAuthMethod = Schemas["OidcAuthMethod"];
export type SystemSetting = Schemas["SystemSetting"];
export type TestResult = Schemas["TestResult"];

/** The first admin, while no user exists. */
export function useSetup() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { username: string; display_name: string; password: string }) =>
      unwrap(api.POST("/api/v1/auth/setup", { body })),
    onSuccess: () => client.invalidateQueries(),
  });
}

export function useSettings() {
  return useQuery({
    queryKey: ["settings"],
    queryFn: () => unwrap(api.GET("/api/v1/settings")),
  });
}

export function useSaveSettings() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: SettingsPatch) => unwrap(api.PUT("/api/v1/settings", { body })),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["settings"] });
      void client.invalidateQueries({ queryKey: ["auth", "config"] });
    },
  });
}

/** Where this installation stands with Sol1's ask for support. */
export function useSupport() {
  return useQuery({
    queryKey: ["support"],
    queryFn: () => unwrap(api.GET("/api/v1/support")),
  });
}

export function useSupportAction() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: SupportAction) => unwrap(api.PUT("/api/v1/support", { body })),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["support"] });
    },
  });
}

export function useTestMail() {
  return useMutation({ mutationFn: () => unwrap(api.POST("/api/v1/settings/mail/test")) });
}

export function useTestOidc() {
  return useMutation({ mutationFn: () => unwrap(api.POST("/api/v1/settings/oidc/test")) });
}

/** The connector variables the console holds for a system; secret values withheld. */
export function useSystemSettings(slug: string | null) {
  return useQuery({
    queryKey: ["systems", slug ?? "", "settings"],
    queryFn: () => unwrap(api.GET("/api/v1/sources/{slug}/settings", { params: { path: { slug: slug ?? "" } } })),
    enabled: slug !== null,
  });
}

export function useSaveSystemSettings() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ slug, values }: { slug: string; values: Record<string, string | null> }) =>
      unwrap(api.PUT("/api/v1/sources/{slug}/settings", { params: { path: { slug } }, body: values })),
    onSuccess: (_data, { slug }) => {
      void client.invalidateQueries({ queryKey: ["systems", slug, "settings"] });
      void client.invalidateQueries({ queryKey: ["connectors"] });
    },
  });
}

// ---- roles and groups ----

export type GroupRow = Schemas["GroupRow"];
export type GroupInput = Schemas["GroupInput"];
export type GroupMember = Schemas["GroupMember"];

/** Configures whomay. */
export const isAdmin = (u: UserRow) => u.role === "admin";
/** Runs governance: admins and operators. */
export const canOperate = (u: UserRow) => u.role === "admin" || u.role === "operator";

export function useGroups() {
  return useQuery({
    queryKey: ["groups"],
    queryFn: () => unwrap(api.GET("/api/v1/groups")),
  });
}

export function useSaveGroup() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, input }: { id: string | null; input: GroupInput }) =>
      id
        ? unwrap(api.PUT("/api/v1/groups/{id}", { params: { path: { id } }, body: input }))
        : unwrap(api.POST("/api/v1/groups", { body: input })),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["groups"] });
      void client.invalidateQueries({ queryKey: ["users"] });
    },
  });
}

export function useDeleteGroup() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => unwrap(api.DELETE("/api/v1/groups/{id}", { params: { path: { id } } })),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["groups"] });
      void client.invalidateQueries({ queryKey: ["users"] });
      void client.invalidateQueries({ queryKey: ["me"] });
    },
  });
}

export function useGroupMembers(id: string) {
  return useQuery({
    queryKey: ["groups", id, "members"],
    queryFn: () => unwrap(api.GET("/api/v1/groups/{id}/members", { params: { path: { id } } })),
  });
}

export function useAddGroupMember() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, user_id }: { id: string; user_id: string }) =>
      unwrap(api.PUT("/api/v1/groups/{id}/members/{user_id}", { params: { path: { id, user_id } } })),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["groups"] });
      void client.invalidateQueries({ queryKey: ["users"] });
      void client.invalidateQueries({ queryKey: ["me"] });
    },
  });
}

export function useRemoveGroupMember() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, user_id }: { id: string; user_id: string }) =>
      unwrap(api.DELETE("/api/v1/groups/{id}/members/{user_id}", { params: { path: { id, user_id } } })),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["groups"] });
      void client.invalidateQueries({ queryKey: ["users"] });
      void client.invalidateQueries({ queryKey: ["me"] });
    },
  });
}

// ---- removing a system ----

export type Removal = Schemas["Removal"];

/** What deleting a system would take with it. */
export function useRemovalPreview(slug: string) {
  return useQuery({
    queryKey: ["systems", slug, "removal"],
    queryFn: () => unwrap(api.GET("/api/v1/sources/{slug}/removal", { params: { path: { slug } } })),
  });
}

export function useDeleteSystem() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ slug, confirm }: { slug: string; confirm: string }) =>
      unwrap(api.DELETE("/api/v1/sources/{slug}", { params: { path: { slug } }, body: { confirm } })),
    onSuccess: () => void client.invalidateQueries(),
  });
}
