# Baton connector protocol

whomay drives ConductorOne's open source Baton connectors (Apache-2.0, 160
repos) over their gRPC service instead of rewriting them (ADR-0004).

The `.proto` files here are copied unchanged from
`github.com/ConductorOne/baton-sdk` at the tag in `BATON_SDK_TAG` (commit in
`BATON_SDK_COMMIT`), with the SDK's `LICENSE.baton-sdk` and
`NOTICE.baton-sdk`. `validate/validate.proto` is Envoy's protoc-gen-validate
as vendored by the SDK, with its licence alongside. `build.rs` compiles them
with `protox` (no `protoc` needed) and `tonic-prost-build` when the `baton`
feature is on (it is on by default).

To move to a newer SDK: update the two marker files, copy the directories
listed in `build.rs` again, rebuild, and run the `baton_demo` integration
test against a matching `baton-demo` release.

The host in `src/baton/` spawns the binary the way the SDK's own wrapper
does (`_connector-service` subcommand, base64 `ServerConfig` on stdin, the
listener as file descriptor 3, Ed25519 mTLS) and pages `ListResourceTypes`,
`ListResources`, `ListEntitlements` and `ListGrants` into observations.

whomay never parses `.c1z` files. Since baton-sdk PR #874 (May 2026) they
are Pebble checkpoints, which only Go can read; an offline import, if ever
needed, shells out to `baton -o json`.
