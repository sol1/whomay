//! The whomay server: connects to Postgres, applies migrations, serves the
//! API. Also the operator's command line for one-off syncs.

#![forbid(unsafe_code)]

use std::net::SocketAddr;
use std::path::Path;

use clap::{Args, Parser, Subcommand};
use serde_json::json;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(
    name = "whomay-server",
    version,
    about = "whomay: who may do what, and why."
)]
struct Cli {
    #[command(flatten)]
    serve: ServeArgs,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Args, Debug)]
struct ServeArgs {
    /// Address to listen on.
    #[arg(long, env = "WHOMAY_LISTEN", default_value = "127.0.0.1:8080")]
    listen: SocketAddr,

    /// Postgres connection string. Without it the server runs database-free.
    #[arg(long, env = "DATABASE_URL", global = true)]
    database_url: Option<String>,

    /// Do not apply pending migrations on start.
    #[arg(long, env = "WHOMAY_SKIP_MIGRATE", default_value_t = false)]
    skip_migrate: bool,

    /// Directory holding the built web frontend (web/dist). Served at /.
    #[arg(long, env = "WHOMAY_WEB_DIR")]
    web_dir: Option<std::path::PathBuf>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Run one full sync of a system and print the report.
    ///
    /// With --connector the system is created or updated first. The
    /// connector's BATON_* settings come from this process's environment
    /// prefixed with the upper-cased slug, e.g. JUMPCLOUD_BATON_API_KEY.
    Sync(SyncArgs),
    /// Print the OpenAPI document as JSON.
    Openapi,
}

#[derive(Args, Debug)]
struct SyncArgs {
    /// System slug, e.g. jumpcloud.
    #[arg(long)]
    system: String,

    /// Path or name of the Baton connector binary, e.g. baton-jumpcloud.
    #[arg(long)]
    connector: Option<String>,

    /// Display name for the system. Defaults to the slug.
    #[arg(long)]
    name: Option<String>,

    /// Extra argument for the connector binary, e.g. --arg --org-id=abc;
    /// repeatable.
    #[arg(long = "arg", allow_hyphen_values = true)]
    args: Vec<String>,

    /// Environment prefix for the connector's BATON_* variables.
    #[arg(long)]
    env_prefix: Option<String>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();
    let cli = Cli::parse();

    match cli.command {
        None => serve(cli.serve).await,
        Some(Command::Sync(args)) => sync(cli.serve, args).await,
        Some(Command::Openapi) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&whomay_api::openapi_document())?
            );
            Ok(())
        }
    }
}

async fn connect(serve: &ServeArgs) -> anyhow::Result<Option<whomay_db::PgPool>> {
    let Some(url) = &serve.database_url else {
        return Ok(None);
    };
    let pool = whomay_db::connect(url).await?;
    if serve.skip_migrate {
        tracing::warn!("skipping migrations");
    } else {
        whomay_db::migrate(&pool).await?;
    }
    Ok(Some(pool))
}

async fn serve(args: ServeArgs) -> anyhow::Result<()> {
    let pool = connect(&args).await?;
    if pool.is_none() {
        tracing::warn!("DATABASE_URL not set; running without a database");
    }
    if let Some(dir) = &args.web_dir {
        if dir.join("index.html").is_file() {
            tracing::info!(dir = %dir.display(), "serving web frontend");
        } else {
            tracing::warn!(dir = %dir.display(), "web dir has no index.html; serving API only");
        }
    }
    let app = whomay_api::router(whomay_api::AppState { pool }, args.web_dir.as_deref());
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    tracing::info!(addr = %args.listen, "whomay-server listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn sync(serve: ServeArgs, args: SyncArgs) -> anyhow::Result<()> {
    let pool = connect(&serve)
        .await?
        .ok_or_else(|| anyhow::anyhow!("DATABASE_URL is required for sync"))?;

    let system = match &args.connector {
        Some(binary) => {
            let org = whomay_db::queries::default_org_id(&pool).await?;
            let connector_name = Path::new(binary)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| binary.clone());
            let config = json!({
                "baton": {
                    "binary": binary,
                    "args": args.args,
                    "env_prefix": args.env_prefix,
                }
            });
            whomay_db::queries::upsert_system(
                &pool,
                org,
                &args.system,
                args.name.as_deref().unwrap_or(&args.system),
                Some(&connector_name),
                &config,
            )
            .await?
        }
        None => whomay_db::queries::system_by_slug(&pool, &args.system)
            .await?
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "system {} does not exist; pass --connector to create it",
                    args.system
                )
            })?,
    };

    let report = whomay_sync::sync_system(&pool, &system).await?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

async fn shutdown_signal() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::error!(%error, "failed to listen for shutdown signal");
    }
    tracing::info!("shutting down");
}
