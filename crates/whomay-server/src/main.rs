//! The whomay server: connects to Postgres, applies migrations, serves the
//! API and console, runs scheduled syncs. Also the operator's command line
//! for one-off syncs and user management.

#![forbid(unsafe_code)]

use std::net::SocketAddr;
use std::path::Path;

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::json;
use tracing_subscriber::EnvFilter;
use whomay_db::queries::SystemInput;
use whomay_db::users::Role;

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

    /// Mark the session cookie Secure. Set this when serving over HTTPS.
    #[arg(long, env = "WHOMAY_COOKIE_SECURE", default_value_t = false)]
    cookie_secure: bool,

    /// Create the first admin user, named "admin", with this password when
    /// no user exists yet.
    #[arg(long, env = "WHOMAY_BOOTSTRAP_ADMIN_PASSWORD", hide_env_values = true)]
    bootstrap_admin_password: Option<String>,

    /// Do not run scheduled syncs in this process.
    #[arg(long, env = "WHOMAY_NO_SCHEDULER", default_value_t = false)]
    no_scheduler: bool,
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
    /// Manage console users.
    #[command(subcommand)]
    User(UserCommand),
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

    /// Accounts in this system create and maintain people.
    #[arg(long)]
    identity_source: bool,

    /// Let whomay grant and revoke here through the connector.
    #[arg(long)]
    provisioning: bool,

    /// Sync automatically every N seconds (at least 60). Omit for manual.
    #[arg(long)]
    every: Option<i32>,
}

#[derive(Subcommand, Debug)]
enum UserCommand {
    /// Create a console user. The password comes from --password or
    /// WHOMAY_USER_PASSWORD.
    Create(UserCreateArgs),
    /// Set a user's password, signing them out everywhere.
    SetPassword(UserPasswordArgs),
    /// List console users.
    List,
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum RoleArg {
    Admin,
    Viewer,
}

impl From<RoleArg> for Role {
    fn from(r: RoleArg) -> Self {
        match r {
            RoleArg::Admin => Role::Admin,
            RoleArg::Viewer => Role::Viewer,
        }
    }
}

#[derive(Args, Debug)]
struct UserCreateArgs {
    #[arg(long)]
    username: String,
    #[arg(long)]
    display_name: Option<String>,
    #[arg(long, value_enum, default_value = "viewer")]
    role: RoleArg,
    #[arg(long, env = "WHOMAY_USER_PASSWORD", hide_env_values = true)]
    password: String,
}

#[derive(Args, Debug)]
struct UserPasswordArgs {
    #[arg(long)]
    username: String,
    #[arg(long, env = "WHOMAY_USER_PASSWORD", hide_env_values = true)]
    password: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    // Several dependencies bring rustls; one provider for all of them.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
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
        Some(Command::User(cmd)) => user(cli.serve, cmd).await,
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

async fn require_pool(serve: &ServeArgs) -> anyhow::Result<whomay_db::PgPool> {
    connect(serve)
        .await?
        .ok_or_else(|| anyhow::anyhow!("DATABASE_URL is required for this command"))
}

async fn serve(args: ServeArgs) -> anyhow::Result<()> {
    let pool = connect(&args).await?;
    let mail = whomay_sync::mail::MailConfig::from_env();
    let mailer = match whomay_sync::mail::Mailer::new(&mail) {
        Ok(Some(m)) => {
            tracing::info!("notifications go out by email");
            Some(m)
        }
        Ok(None) => {
            tracing::warn!("WHOMAY_SMTP_URL not set; notifications are recorded but not sent");
            None
        }
        Err(error) => {
            tracing::error!(%error, "mail is misconfigured; notifications are recorded but not sent");
            None
        }
    };
    let mail_enabled = mailer.is_some();
    let oidc = match whomay_api::oidc::OidcConfig::from_env() {
        Ok(Some(config)) => match whomay_api::oidc::Oidc::new(config) {
            Ok(o) => {
                tracing::info!(issuer = %o.config.issuer, name = %o.config.name, "single sign-on enabled");
                Some(std::sync::Arc::new(o))
            }
            Err(error) => {
                tracing::error!(%error, "single sign-on disabled");
                None
            }
        },
        Ok(None) => None,
        Err(error) => {
            tracing::error!(%error, "single sign-on disabled");
            None
        }
    };
    let mut org_id = None;
    if let Some(pool) = &pool {
        org_id = Some(whomay_db::queries::default_org_id(pool).await?);
        bootstrap_admin(
            pool,
            org_id.expect("set above"),
            args.bootstrap_admin_password.as_deref(),
        )
        .await?;
        // Nothing can still be syncing from before this process started.
        let orphaned = whomay_sync::ingest::fail_orphaned_runs(pool).await?;
        if orphaned > 0 {
            tracing::warn!(
                count = orphaned,
                "sync runs left running by an earlier process marked failed"
            );
        }
        if args.no_scheduler {
            tracing::warn!("scheduled syncs are off in this process");
        } else {
            tokio::spawn(whomay_sync::scheduler::run(pool.clone()));
        }
        tokio::spawn(whomay_sync::mail::run(pool.clone(), mailer));
    } else {
        tracing::warn!("DATABASE_URL not set; running without a database");
    }
    if let Some(dir) = &args.web_dir {
        if dir.join("index.html").is_file() {
            tracing::info!(dir = %dir.display(), "serving web frontend");
        } else {
            tracing::warn!(dir = %dir.display(), "web dir has no index.html; serving API only");
        }
    }
    let state = whomay_api::AppState {
        pool,
        org_id,
        cookie_secure: args.cookie_secure,
        oidc,
        mail_enabled,
    };
    let app = whomay_api::router(state, args.web_dir.as_deref());
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    tracing::info!(addr = %args.listen, "whomay-server listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

/// Creates `admin` when the user table is empty and a bootstrap password
/// is configured. Does nothing once any user exists.
async fn bootstrap_admin(
    pool: &whomay_db::PgPool,
    org_id: uuid::Uuid,
    password: Option<&str>,
) -> anyhow::Result<()> {
    if whomay_db::users::count_users(pool).await? > 0 {
        return Ok(());
    }
    match password {
        Some(p) if p.chars().count() >= whomay_db::auth::MIN_PASSWORD_LEN => {
            let hash = whomay_db::auth::hash_password(p).map_err(|e| anyhow::anyhow!("{e}"))?;
            whomay_db::users::create_user(
                pool,
                org_id,
                "admin",
                "Administrator",
                &hash,
                Role::Admin,
            )
            .await?;
            tracing::info!("created the first admin user: admin");
        }
        Some(_) => tracing::error!(
            "WHOMAY_BOOTSTRAP_ADMIN_PASSWORD is too short (minimum {} characters); no admin created",
            whomay_db::auth::MIN_PASSWORD_LEN
        ),
        None => tracing::warn!(
            "no console users exist; set WHOMAY_BOOTSTRAP_ADMIN_PASSWORD or run `whomay-server user create`"
        ),
    }
    Ok(())
}

async fn sync(serve: ServeArgs, args: SyncArgs) -> anyhow::Result<()> {
    let pool = require_pool(&serve).await?;

    let system = match &args.connector {
        Some(binary) => {
            let org = whomay_db::queries::default_org_id(&pool).await?;
            let connector_name = Path::new(binary)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| binary.clone());
            let input = SystemInput {
                slug: args.system.clone(),
                name: args.name.clone().unwrap_or_else(|| args.system.clone()),
                connector: Some(connector_name),
                config: json!({
                    "baton": {
                        "binary": binary,
                        "args": args.args,
                        "env_prefix": args.env_prefix,
                    }
                }),
                identity_source: args.identity_source,
                provisioning: args.provisioning,
                sync_interval_secs: args.every,
            };
            whomay_db::queries::upsert_system(&pool, org, &input).await?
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

async fn user(serve: ServeArgs, cmd: UserCommand) -> anyhow::Result<()> {
    let pool = require_pool(&serve).await?;
    let org = whomay_db::queries::default_org_id(&pool).await?;
    match cmd {
        UserCommand::Create(args) => {
            if args.password.chars().count() < whomay_db::auth::MIN_PASSWORD_LEN {
                anyhow::bail!(
                    "password must be at least {} characters",
                    whomay_db::auth::MIN_PASSWORD_LEN
                );
            }
            let username = args.username.trim().to_ascii_lowercase();
            let hash = whomay_db::auth::hash_password(&args.password)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let user = whomay_db::users::create_user(
                &pool,
                org,
                &username,
                args.display_name.as_deref().unwrap_or(&username),
                &hash,
                args.role.into(),
            )
            .await?;
            println!("created {} ({})", user.username, user.role.as_str());
        }
        UserCommand::SetPassword(args) => {
            let username = args.username.trim().to_ascii_lowercase();
            let user = whomay_db::users::user_by_username(&pool, org, &username)
                .await?
                .ok_or_else(|| anyhow::anyhow!("no user {username}"))?;
            let hash = whomay_db::auth::hash_password(&args.password)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            whomay_db::users::update_user(&pool, user.id, None, None, Some(&hash), None, None)
                .await?;
            println!("password set for {username}; existing sessions signed out");
        }
        UserCommand::List => {
            for u in whomay_db::users::list_users(&pool, org).await? {
                println!(
                    "{:<24} {:<8} {}{}",
                    u.username,
                    u.role.as_str(),
                    u.display_name,
                    if u.disabled { "  (disabled)" } else { "" }
                );
            }
        }
    }
    Ok(())
}

async fn shutdown_signal() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::error!(%error, "failed to listen for shutdown signal");
    }
    tracing::info!("shutting down");
}
