//! Generates Rust bindings for the vendored Baton protos when the `baton`
//! feature is on. `protox` compiles the `.proto` files in pure Rust, so
//! contributors do not need `protoc`.

use std::path::PathBuf;

fn main() {
    if std::env::var_os("CARGO_FEATURE_BATON").is_none() {
        return;
    }
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("proto");
    println!("cargo:rerun-if-changed={}", root.display());

    let entry_points = [
        "c1/connector/v2/connector.proto",
        "c1/connector/v2/resource.proto",
        "c1/connector/v2/entitlement.proto",
        "c1/connector/v2/grant.proto",
        "c1/connector/v2/annotation_trait.proto",
        "c1/connector/v2/annotation_external_link.proto",
        "c1/connector/v2/annotation_resource_tree.proto",
        "c1/connector/v2/annotation_grant.proto",
        "c1/connector/v2/annotation_type_scoped_entitlements.proto",
        "c1/connector/v2/annotation_type_scoped_grants.proto",
        "c1/connector_wrapper/v1/connector_wrapper.proto",
        "c1/connectorapi/baton/v1/session.proto",
    ];
    let files: Vec<PathBuf> = entry_points.iter().map(|f| root.join(f)).collect();
    let fds = protox::compile(&files, [&root]).expect("compile Baton protos");

    let mut config = prost_build::Config::new();
    // Go's anypb puts `type.googleapis.com/` in front of every type URL;
    // matching it lets `Any::to_msg` decode Baton annotations.
    config.enable_type_names();
    config.type_name_domain(["."], "type.googleapis.com");

    tonic_prost_build::configure()
        .build_server(true)
        .build_client(true)
        .compile_fds_with_config(fds, config)
        .expect("generate Baton bindings");
}
