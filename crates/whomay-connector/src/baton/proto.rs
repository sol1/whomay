//! Generated bindings for the vendored Baton protos (`proto/`).

#![allow(clippy::all, clippy::pedantic, missing_docs)]

pub mod c1 {
    pub mod connector {
        pub mod v2 {
            tonic::include_proto!("c1.connector.v2");
        }
    }
    pub mod connectorapi {
        pub mod baton {
            pub mod v1 {
                tonic::include_proto!("c1.connectorapi.baton.v1");
            }
        }
    }
    pub mod connector_wrapper {
        pub mod v1 {
            tonic::include_proto!("c1.connector_wrapper.v1");
        }
    }
    pub mod utls {
        pub mod v1 {
            tonic::include_proto!("c1.utls.v1");
        }
    }
    pub mod ratelimit {
        pub mod v1 {
            tonic::include_proto!("c1.ratelimit.v1");
        }
    }
}
pub mod validate {
    tonic::include_proto!("validate");
}
