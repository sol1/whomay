//! The Baton session store: a key-value cache the SDK's parent process
//! serves to a connector during a sync, over gRPC with the session's mTLS
//! material. Connectors use it to remember lookups between calls (the
//! JumpCloud connector caches users by id for grant listing), and a
//! connector that opted in fails hard if the host does not provide one.
//!
//! Semantics follow `pkg/session` in `baton-sdk`: entries live under a
//! `(sync_id, prefix)` namespace, `Clear` without a prefix drops everything
//! for the sync, and `GetAll` has no real paging.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};

use tokio::sync::oneshot;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::transport::{Certificate, Identity, Server, ServerTlsConfig};
use tonic::{Request, Response, Status};

use super::proto::c1::connectorapi::baton::v1;
use super::proto::c1::connectorapi::baton::v1::baton_session_service_server::{
    BatonSessionService, BatonSessionServiceServer,
};
use super::tls::SessionCredentials;
use crate::Error;

type Namespace = (String, String);
type Entries = HashMap<Namespace, HashMap<String, Vec<u8>>>;

#[derive(Debug, Default, Clone)]
pub struct Store {
    inner: Arc<Mutex<Entries>>,
}

impl Store {
    fn with<T>(&self, f: impl FnOnce(&mut Entries) -> T) -> T {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }

    pub fn len(&self) -> usize {
        self.with(|m| m.values().map(HashMap::len).sum())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn read(&self, ns: Namespace, key: &str) -> Option<Vec<u8>> {
        self.with(|m| m.get(&ns).and_then(|e| e.get(key).cloned()))
    }

    fn write(&self, ns: Namespace, key: String, value: Vec<u8>) {
        self.with(|m| {
            m.entry(ns).or_default().insert(key, value);
        });
    }

    fn remove(&self, ns: Namespace, key: &str) {
        self.with(|m| {
            if let Some(e) = m.get_mut(&ns) {
                e.remove(key);
            }
        });
    }

    fn entries(&self, ns: Namespace) -> Vec<(String, Vec<u8>)> {
        self.with(|m| {
            m.get(&ns)
                .map(|e| e.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default()
        })
    }

    fn clear_namespace(&self, sync_id: &str, prefix: &str) {
        self.with(|m| {
            m.retain(|(s, p), _| !(s == sync_id && (prefix.is_empty() || p == prefix)));
        });
    }
}

fn ns(sync_id: &str, prefix: &str) -> Result<Namespace, Status> {
    if sync_id.is_empty() {
        return Err(Status::invalid_argument("session request has no sync id"));
    }
    Ok((sync_id.to_string(), prefix.to_string()))
}

#[tonic::async_trait]
impl BatonSessionService for Store {
    async fn get(
        &self,
        request: Request<v1::GetRequest>,
    ) -> Result<Response<v1::GetResponse>, Status> {
        let r = request.into_inner();
        let value = self.read(ns(&r.sync_id, &r.prefix)?, &r.key);
        Ok(Response::new(v1::GetResponse {
            found: value.is_some(),
            value: value.unwrap_or_default(),
        }))
    }

    async fn get_many(
        &self,
        request: Request<v1::GetManyRequest>,
    ) -> Result<Response<v1::GetManyResponse>, Status> {
        let r = request.into_inner();
        let ns = ns(&r.sync_id, &r.prefix)?;
        let items = r
            .keys
            .iter()
            .filter_map(|k| {
                self.read(ns.clone(), k).map(|value| v1::GetManyItem {
                    key: k.clone(),
                    value,
                })
            })
            .collect();
        Ok(Response::new(v1::GetManyResponse {
            items,
            unprocessed_keys: vec![],
        }))
    }

    async fn get_all(
        &self,
        request: Request<v1::GetAllRequest>,
    ) -> Result<Response<v1::GetAllResponse>, Status> {
        let r = request.into_inner();
        let items = self
            .entries(ns(&r.sync_id, &r.prefix)?)
            .into_iter()
            .map(|(key, value)| v1::GetAllItem { key, value })
            .collect();
        Ok(Response::new(v1::GetAllResponse {
            items,
            page_token: String::new(),
        }))
    }

    async fn set(
        &self,
        request: Request<v1::SetRequest>,
    ) -> Result<Response<v1::SetResponse>, Status> {
        let r = request.into_inner();
        self.write(ns(&r.sync_id, &r.prefix)?, r.key, r.value);
        Ok(Response::new(v1::SetResponse {}))
    }

    async fn set_many(
        &self,
        request: Request<v1::SetManyRequest>,
    ) -> Result<Response<v1::SetManyResponse>, Status> {
        let r = request.into_inner();
        let ns = ns(&r.sync_id, &r.prefix)?;
        for (key, value) in r.values {
            self.write(ns.clone(), key, value);
        }
        Ok(Response::new(v1::SetManyResponse {}))
    }

    async fn delete(
        &self,
        request: Request<v1::DeleteRequest>,
    ) -> Result<Response<v1::DeleteResponse>, Status> {
        let r = request.into_inner();
        self.remove(ns(&r.sync_id, &r.prefix)?, &r.key);
        Ok(Response::new(v1::DeleteResponse {}))
    }

    async fn delete_many(
        &self,
        request: Request<v1::DeleteManyRequest>,
    ) -> Result<Response<v1::DeleteManyResponse>, Status> {
        let r = request.into_inner();
        let ns = ns(&r.sync_id, &r.prefix)?;
        for key in &r.keys {
            self.remove(ns.clone(), key);
        }
        Ok(Response::new(v1::DeleteManyResponse {}))
    }

    async fn clear(
        &self,
        request: Request<v1::ClearRequest>,
    ) -> Result<Response<v1::ClearResponse>, Status> {
        let r = request.into_inner();
        self.clear_namespace(&r.sync_id, &r.prefix);
        Ok(Response::new(v1::ClearResponse {}))
    }
}

/// A running session-store server on the loopback interface.
#[derive(Debug)]
pub struct SessionServer {
    pub port: u16,
    pub store: Store,
    stop: Option<oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<Result<(), tonic::transport::Error>>,
}

impl SessionServer {
    /// Serves with the client leaf as identity (it carries the loopback IPs
    /// and server-auth usage) and requires the child's certificate, which
    /// our CA signed, so only the connector we spawned can talk to it.
    pub async fn start(credentials: &SessionCredentials) -> Result<Self, Error> {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let tls = ServerTlsConfig::new()
            .identity(Identity::from_pem(
                &credentials.client.cert_pem,
                &credentials.client.key_pem,
            ))
            .client_ca_root(Certificate::from_pem(&credentials.ca_cert_pem));
        let store = Store::default();
        let (stop, stopped) = oneshot::channel();
        let router = Server::builder()
            .tls_config(tls)
            .map_err(|e| Error::Protocol(format!("session store tls: {e}")))?
            .add_service(BatonSessionServiceServer::new(store.clone()));
        let task = tokio::spawn(router.serve_with_incoming_shutdown(
            TcpListenerStream::new(listener),
            async {
                let _ = stopped.await;
            },
        ));
        Ok(Self {
            port,
            store,
            stop: Some(stop),
            task,
        })
    }

    pub async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        match self.task.await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(%error, "session store server ended with an error"),
            Err(error) => tracing::warn!(%error, "session store server task failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn namespaces_and_clear_follow_the_sdk() {
        let store = Store::default();
        let a = ("sync1".to_string(), "users".to_string());
        let b = ("sync1".to_string(), String::new());
        store.write(a.clone(), "k".into(), b"1".to_vec());
        store.write(b.clone(), "k".into(), b"2".to_vec());
        assert_eq!(store.read(a.clone(), "k"), Some(b"1".to_vec()));
        assert_eq!(store.read(b.clone(), "k"), Some(b"2".to_vec()));
        assert_eq!(store.len(), 2);

        store.clear_namespace("sync1", "users");
        assert_eq!(store.read(a.clone(), "k"), None);
        assert_eq!(store.read(b.clone(), "k"), Some(b"2".to_vec()));
        store.clear_namespace("sync1", "");
        assert!(store.is_empty());

        let resp = store
            .get_many(Request::new(v1::GetManyRequest {
                sync_id: "sync1".into(),
                keys: vec!["x".into()],
                prefix: String::new(),
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(resp.items.is_empty());
        assert!(
            store
                .get(Request::new(v1::GetRequest::default()))
                .await
                .is_err()
        );
    }
}
