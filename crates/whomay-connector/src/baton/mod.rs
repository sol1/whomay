//! Host for ConductorOne Baton connectors.
//!
//! A Baton connector is a Go binary built on `baton-sdk`. whomay runs it in
//! the SDK's service mode and drives its gRPC services the way the SDK's own
//! syncer does (`pkg/sync` in `baton-sdk`): list resource types, list the
//! resources of each type (recursing into child resource types where a
//! resource asks), and for every resource list its entitlements and grants.
//! The protos are vendored under `proto/` at the tag named in
//! `proto/BATON_SDK_TAG`.

pub mod convert;
pub mod process;
pub mod proto;
pub mod session;
pub mod tls;

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use prost::Name;
use prost_types::Any;
use tonic::transport::{Certificate, Channel, ClientTlsConfig, Endpoint, Identity};

use crate::{
    Capability, Connector, Descriptor, EntitlementRef, Error, GrantRef, Observation, ObservedGrant,
    ResourceRef, Sink, SyncSummary,
};
use proto::c1::connector::v2;
use proto::c1::connector::v2::connector_service_client::ConnectorServiceClient;
use proto::c1::connector::v2::entitlements_service_client::EntitlementsServiceClient;
use proto::c1::connector::v2::grant_manager_service_client::GrantManagerServiceClient;
use proto::c1::connector::v2::grants_service_client::GrantsServiceClient;
use proto::c1::connector::v2::resource_types_service_client::ResourceTypesServiceClient;
use proto::c1::connector::v2::resources_service_client::ResourcesServiceClient;

const MAX_MESSAGE_BYTES: usize = 64 << 20;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// A Baton connector binary and how to run it. Configuration reaches the
/// binary through its environment (`BATON_*` variables) and arguments,
/// exactly as when it is run by hand.
#[derive(Debug, Clone)]
pub struct BatonConnector {
    pub slug: String,
    pub name: String,
    pub binary: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl BatonConnector {
    pub fn new(slug: impl Into<String>, binary: impl Into<PathBuf>) -> Self {
        let slug = slug.into();
        Self {
            name: slug.clone(),
            slug,
            binary: binary.into(),
            args: Vec::new(),
            env: Vec::new(),
        }
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// Spawns the binary and connects to it. The session ends when the
    /// returned value is shut down or dropped.
    pub async fn connect(&self) -> Result<Session, Error> {
        let credentials = tls::generate()?;
        let session_store = session::SessionServer::start(&credentials).await?;
        let mut process = process::spawn(
            &self.binary,
            &self.args,
            &self.env,
            &credentials,
            session_store.port,
        )
        .await?;
        let tls = ClientTlsConfig::new()
            .ca_certificate(Certificate::from_pem(&credentials.ca_cert_pem))
            .identity(Identity::from_pem(
                &credentials.client.cert_pem,
                &credentials.client.key_pem,
            ))
            .domain_name("127.0.0.1");
        let endpoint = Endpoint::from_shared(format!("https://127.0.0.1:{}", process.port))
            .map_err(|e| Error::Protocol(e.to_string()))?
            .tls_config(tls)
            .map_err(|e| Error::Protocol(format!("tls config: {e}")))?
            .connect_timeout(Duration::from_secs(5));

        let started = Instant::now();
        let channel = loop {
            match endpoint.connect().await {
                Ok(channel) => break channel,
                Err(error) if started.elapsed() < CONNECT_TIMEOUT => {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    if let Ok(Some(status)) = process.try_wait() {
                        let tail = process.output_tail();
                        session_store.stop().await;
                        return Err(Error::Process(format!(
                            "connector exited before accepting connections ({status}): {}",
                            tail.trim()
                        )));
                    }
                    tracing::debug!(%error, "connector not accepting yet; retrying");
                }
                Err(error) => {
                    let tail = process.output_tail();
                    process.shutdown().await;
                    session_store.stop().await;
                    return Err(Error::Process(format!(
                        "connector did not come up within {CONNECT_TIMEOUT:?}: {error}; last output: {}",
                        tail.trim()
                    )));
                }
            }
        };
        tracing::debug!(port = process.port, elapsed = ?started.elapsed(), "connected to connector");
        Ok(Session {
            process,
            session_store,
            channel,
        })
    }
}

/// A running connector, the session store we serve to it, and a channel.
#[derive(Debug)]
pub struct Session {
    process: process::ConnectorProcess,
    session_store: session::SessionServer,
    channel: Channel,
}

impl Session {
    pub fn connector(&self) -> ConnectorServiceClient<Channel> {
        ConnectorServiceClient::new(self.channel.clone())
            .max_decoding_message_size(MAX_MESSAGE_BYTES)
    }

    pub fn resource_types(&self) -> ResourceTypesServiceClient<Channel> {
        ResourceTypesServiceClient::new(self.channel.clone())
            .max_decoding_message_size(MAX_MESSAGE_BYTES)
    }

    pub fn resources(&self) -> ResourcesServiceClient<Channel> {
        ResourcesServiceClient::new(self.channel.clone())
            .max_decoding_message_size(MAX_MESSAGE_BYTES)
    }

    pub fn entitlements(&self) -> EntitlementsServiceClient<Channel> {
        EntitlementsServiceClient::new(self.channel.clone())
            .max_decoding_message_size(MAX_MESSAGE_BYTES)
    }

    pub fn grants(&self) -> GrantsServiceClient<Channel> {
        GrantsServiceClient::new(self.channel.clone()).max_decoding_message_size(MAX_MESSAGE_BYTES)
    }

    pub fn grant_manager(&self) -> GrantManagerServiceClient<Channel> {
        GrantManagerServiceClient::new(self.channel.clone())
    }

    /// Asks the connector to grant `entitlement` to `principal` (a user).
    /// The connector must have been started with provisioning enabled
    /// (`BATON_PROVISIONING=true`), or it refuses. Returns the grants the
    /// connector reports as created, when it reports any.
    pub async fn grant(
        &self,
        entitlement: &EntitlementRef,
        principal: &ResourceRef,
    ) -> Result<Vec<ObservedGrant>, Error> {
        let request = v2::GrantManagerServiceGrantRequest {
            entitlement: Some(proto_entitlement(entitlement)),
            principal: Some(proto_resource(principal)),
            annotations: vec![],
        };
        let response = self
            .grant_manager()
            .grant(request)
            .await
            .map_err(|s| provisioning_error("grant", s))?
            .into_inner();
        Ok(response.grants.iter().filter_map(convert::grant).collect())
    }

    /// Asks the connector to take a grant away.
    pub async fn revoke(&self, grant: &GrantRef) -> Result<(), Error> {
        let request = v2::GrantManagerServiceRevokeRequest {
            grant: Some(v2::Grant {
                entitlement: Some(proto_entitlement(&grant.entitlement)),
                principal: Some(proto_resource(&grant.principal)),
                id: grant.external_id.clone(),
                sources: None,
                annotations: vec![],
            }),
            annotations: vec![],
        };
        self.grant_manager()
            .revoke(request)
            .await
            .map_err(|s| provisioning_error("revoke", s))?;
        Ok(())
    }

    /// Asks the connector to check its configuration and credentials.
    pub async fn validate(&self) -> Result<v2::ConnectorServiceValidateResponse, Error> {
        Ok(self
            .connector()
            .validate(v2::ConnectorServiceValidateRequest {})
            .await
            .map_err(status_error)?
            .into_inner())
    }

    pub async fn metadata(&self) -> Result<Option<v2::ConnectorMetadata>, Error> {
        Ok(self
            .connector()
            .get_metadata(v2::ConnectorServiceGetMetadataRequest {})
            .await
            .map_err(status_error)?
            .into_inner()
            .metadata)
    }

    pub async fn shutdown(self) {
        self.process.shutdown().await;
        let cached = self.session_store.store.len();
        if cached > 0 {
            tracing::debug!(entries = cached, "session store held entries at shutdown");
        }
        self.session_store.stop().await;
    }

    /// Drives a full sync into `sink`.
    pub async fn sync(&self, sink: &mut dyn Sink) -> Result<SyncSummary, Error> {
        // Baton validates sync ids as 27 alphanumerics (a KSUID); a v7 UUID's
        // hex keeps the time ordering and fits the rule once trimmed.
        let sync_id = uuid::Uuid::now_v7().simple().to_string()[..27].to_string();
        let mut summary = SyncSummary::default();
        let mut emit = |sink: &mut dyn Sink, o: Observation| -> Result<(), Error> {
            summary.record(&o);
            sink.observe(o)
        };

        let validation = self.validate().await?;
        tracing::info!(sdk_version = %validation.sdk_version, "connector validated");

        // Resource types.
        let types = self.list_resource_types(&sync_id).await?;
        let mut type_scoped_entitlements = HashSet::new();
        let mut type_scoped_grants = HashSet::new();
        let mut user_types = HashSet::new();
        for rt in &types {
            let observed = convert::resource_type(rt);
            if observed.is_user() {
                user_types.insert(rt.id.clone());
            }
            if convert::has::<v2::TypeScopedEntitlements>(&rt.annotations) {
                type_scoped_entitlements.insert(rt.id.clone());
            }
            if convert::has::<v2::TypeScopedGrants>(&rt.annotations) {
                type_scoped_grants.insert(rt.id.clone());
            }
            emit(sink, Observation::ResourceType(observed))?;
        }
        tracing::info!(count = types.len(), "resource types listed");

        // Resources, breadth-first through child resource types, then each
        // resource's entitlements and grants.
        let mut queue: VecDeque<(String, Option<v2::ResourceId>)> =
            types.iter().map(|t| (t.id.clone(), None)).collect();
        let mut scheduled: HashSet<(String, String, String)> = HashSet::new();
        let mut seen: HashSet<(String, String)> = HashSet::new();
        while let Some((type_id, parent)) = queue.pop_front() {
            let resources = self
                .list_resources(&sync_id, &type_id, parent.clone())
                .await?;
            for r in resources {
                let Some(id) = r.id.clone() else { continue };
                if !seen.insert((id.resource_type.clone(), id.resource.clone())) {
                    continue;
                }
                let is_user = user_types.contains(&id.resource_type);
                let Some(observed) = convert::resource(&r, is_user) else {
                    continue;
                };
                emit(sink, Observation::Resource(observed))?;

                for child in convert::child_resource_types(&r) {
                    let key = (child.clone(), id.resource_type.clone(), id.resource.clone());
                    if scheduled.insert(key) {
                        queue.push_back((child, Some(id.clone())));
                    }
                }

                let (skip_entitlements, skip_grants) = convert::skips(&r);
                if !skip_entitlements && !type_scoped_entitlements.contains(&id.resource_type) {
                    for e in self.list_entitlements(&sync_id, r.clone(), vec![]).await? {
                        if let Some(o) = convert::entitlement(&e) {
                            emit(sink, Observation::Entitlement(o))?;
                        }
                    }
                }
                if !skip_grants && !type_scoped_grants.contains(&id.resource_type) {
                    for g in self.list_grants(&sync_id, r.clone(), vec![]).await? {
                        if let Some(o) = convert::grant(&g) {
                            emit(sink, Observation::Grant(o))?;
                        }
                    }
                }
            }
        }

        // Entitlements and grants that a resource type lists once for the
        // whole type rather than per resource.
        for type_id in &type_scoped_entitlements {
            let marker = any_of(&v2::TypeScopedEntitlements {})?;
            for e in self
                .list_entitlements(&sync_id, type_stub(type_id), vec![marker])
                .await?
            {
                if let Some(o) = convert::entitlement(&e) {
                    emit(sink, Observation::Entitlement(o))?;
                }
            }
        }
        for type_id in &type_scoped_grants {
            let marker = any_of(&v2::TypeScopedGrants {})?;
            for g in self
                .list_grants(&sync_id, type_stub(type_id), vec![marker])
                .await?
            {
                if let Some(o) = convert::grant(&g) {
                    emit(sink, Observation::Grant(o))?;
                }
            }
        }

        tracing::info!(?summary, "sync complete");
        Ok(summary)
    }

    async fn list_resource_types(&self, sync_id: &str) -> Result<Vec<v2::ResourceType>, Error> {
        let client = self.resource_types();
        drain(|token| {
            let mut client = client.clone();
            let sync_id = sync_id.to_string();
            async move {
                let resp = client
                    .list_resource_types(v2::ResourceTypesServiceListResourceTypesRequest {
                        page_token: token,
                        active_sync_id: sync_id,
                        ..Default::default()
                    })
                    .await
                    .map_err(status_error)?
                    .into_inner();
                Ok((resp.list, resp.next_page_token, resp.annotations))
            }
        })
        .await
    }

    async fn list_resources(
        &self,
        sync_id: &str,
        type_id: &str,
        parent: Option<v2::ResourceId>,
    ) -> Result<Vec<v2::Resource>, Error> {
        let client = self.resources();
        drain(|token| {
            let mut client = client.clone();
            let req = v2::ResourcesServiceListResourcesRequest {
                resource_type_id: type_id.to_string(),
                parent_resource_id: parent.clone(),
                page_token: token,
                active_sync_id: sync_id.to_string(),
                ..Default::default()
            };
            async move {
                let resp = client
                    .list_resources(req)
                    .await
                    .map_err(status_error)?
                    .into_inner();
                Ok((resp.list, resp.next_page_token, resp.annotations))
            }
        })
        .await
    }

    async fn list_entitlements(
        &self,
        sync_id: &str,
        resource: v2::Resource,
        annotations: Vec<Any>,
    ) -> Result<Vec<v2::Entitlement>, Error> {
        let client = self.entitlements();
        drain(|token| {
            let mut client = client.clone();
            let req = v2::EntitlementsServiceListEntitlementsRequest {
                resource: Some(resource.clone()),
                page_token: token,
                active_sync_id: sync_id.to_string(),
                annotations: annotations.clone(),
                ..Default::default()
            };
            async move {
                let resp = client
                    .list_entitlements(req)
                    .await
                    .map_err(status_error)?
                    .into_inner();
                Ok((resp.list, resp.next_page_token, resp.annotations))
            }
        })
        .await
    }

    async fn list_grants(
        &self,
        sync_id: &str,
        resource: v2::Resource,
        annotations: Vec<Any>,
    ) -> Result<Vec<v2::Grant>, Error> {
        let client = self.grants();
        drain(|token| {
            let mut client = client.clone();
            let req = v2::GrantsServiceListGrantsRequest {
                resource: Some(resource.clone()),
                page_token: token,
                active_sync_id: sync_id.to_string(),
                annotations: annotations.clone(),
                ..Default::default()
            };
            async move {
                let resp = client
                    .list_grants(req)
                    .await
                    .map_err(status_error)?
                    .into_inner();
                Ok((resp.list, resp.next_page_token, resp.annotations))
            }
        })
        .await
    }
}

/// The stub the SDK sends for type-scoped listings: a resource whose id is
/// the type id itself.
fn type_stub(type_id: &str) -> v2::Resource {
    v2::Resource {
        id: Some(v2::ResourceId {
            resource_type: type_id.to_string(),
            resource: type_id.to_string(),
            baton_resource: false,
        }),
        ..Default::default()
    }
}

fn any_of<M: Name>(message: &M) -> Result<Any, Error> {
    Any::from_msg(message).map_err(|e| Error::Protocol(format!("encode annotation: {e}")))
}

/// Follows `next_page_token` until the connector stops handing one out, and
/// also any tokens it enqueues through an `EnqueuePageTokens` annotation.
async fn drain<T, F, Fut>(mut call: F) -> Result<Vec<T>, Error>
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = Result<(Vec<T>, String, Vec<Any>), Error>>,
{
    let mut out = Vec::new();
    let mut pending = VecDeque::from([String::new()]);
    let mut used: HashSet<String> = HashSet::new();
    while let Some(token) = pending.pop_front() {
        if !used.insert(token.clone()) {
            continue;
        }
        let (items, next, annotations) = call(token).await?;
        out.extend(items);
        if !next.is_empty() {
            pending.push_back(next);
        }
        for enqueued in convert::decode_all::<v2::EnqueuePageTokens>(&annotations) {
            pending.extend(enqueued.page_tokens.into_iter().filter(|t| !t.is_empty()));
        }
    }
    Ok(out)
}

fn status_error(status: tonic::Status) -> Error {
    Error::Target(format!("{:?}: {}", status.code(), status.message()))
}

fn proto_resource(r: &ResourceRef) -> v2::Resource {
    v2::Resource {
        id: Some(v2::ResourceId {
            resource_type: r.resource_type.clone(),
            resource: r.external_id.clone(),
            baton_resource: false,
        }),
        ..Default::default()
    }
}

fn proto_entitlement(e: &EntitlementRef) -> v2::Entitlement {
    v2::Entitlement {
        resource: Some(proto_resource(&e.resource)),
        id: e.external_id.clone(),
        slug: e.slug.clone(),
        display_name: e.slug.clone(),
        ..Default::default()
    }
}

fn provisioning_error(what: &str, status: tonic::Status) -> Error {
    match status.code() {
        // The connector was not started with provisioning on, or does not
        // implement it for this resource type.
        tonic::Code::Unimplemented | tonic::Code::PermissionDenied => Error::Target(format!(
            "{what}: the connector does not allow it ({}): {}",
            status.code(),
            status.message()
        )),
        _ => Error::Target(format!(
            "{what} failed ({}): {}",
            status.code(),
            status.message()
        )),
    }
}

impl BatonConnector {
    /// Whether this connector was configured to provision.
    pub fn provisioning_enabled(&self) -> bool {
        self.env
            .iter()
            .any(|(k, v)| k == "BATON_PROVISIONING" && matches!(v.as_str(), "true" | "1"))
    }

    /// Starts the connector, grants, and stops it.
    pub async fn grant(
        &self,
        entitlement: &EntitlementRef,
        principal: &ResourceRef,
    ) -> Result<Vec<ObservedGrant>, Error> {
        let session = self.connect().await?;
        let result = session.grant(entitlement, principal).await;
        session.shutdown().await;
        result
    }

    /// Starts the connector, revokes, and stops it.
    pub async fn revoke(&self, grant: &GrantRef) -> Result<(), Error> {
        let session = self.connect().await?;
        let result = session.revoke(grant).await;
        session.shutdown().await;
        result
    }
}

impl Connector for BatonConnector {
    fn descriptor(&self) -> Descriptor {
        let mut capabilities = vec![Capability::Sync];
        if self.provisioning_enabled() {
            capabilities.push(Capability::Provision);
        }
        Descriptor {
            slug: self.slug.clone(),
            name: self.name.clone(),
            capabilities,
        }
    }

    async fn sync(&self, sink: &mut dyn Sink) -> Result<SyncSummary, Error> {
        let session = self.connect().await?;
        let result = session.sync(sink).await;
        session.shutdown().await;
        result
    }
}
