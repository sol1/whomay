//! The whomay server: connects to Postgres, applies migrations, serves the
//! API and console, runs scheduled syncs. Also the operator's command line
//! for one-off syncs and user management.

#![forbid(unsafe_code)]

use std::net::SocketAddr;
use std::path::Path;

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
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

    /// Where the server keeps what must outlive a restart: the secret key
    /// that protects stored secrets, and connectors' scratch files.
    #[arg(long, env = "WHOMAY_DATA_DIR", default_value = "data", global = true)]
    data_dir: std::path::PathBuf,

    /// Do not run scheduled syncs in this process.
    #[arg(long, env = "WHOMAY_NO_SCHEDULER", default_value_t = false)]
    no_scheduler: bool,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Run one full sync of a system and print the report.
    ///
    /// With --connector the system is created or updated first. The
    /// connector's BATON_* settings come from what the console holds for
    /// the system, else from this process's environment prefixed with the
    /// upper-cased slug, e.g. JUMPCLOUD_BATON_API_KEY.
    Sync(SyncArgs),
    /// Print the OpenAPI document as JSON.
    Openapi,
    /// Manage console users.
    #[command(subcommand)]
    User(UserCommand),
    /// Support keys: Sol1's side of the honesty box, and a check.
    #[command(subcommand)]
    Support(SupportCommand),
    /// Move a source between whomay instances: export prints one as
    /// JSON with its connector settings decrypted, import stores that
    /// JSON here under this instance's key.
    #[command(subcommand)]
    Source(SourceCommand),
}

#[derive(Subcommand, Debug)]
enum SourceCommand {
    /// Print a source as JSON: name, connector, config, schedule and its
    /// connector settings with their values. Those values are secrets:
    /// pipe this straight into `source import` on the other instance,
    /// not into a file or a shared terminal.
    Export(SourceExportArgs),
    /// Read `source export`'s JSON on stdin and create or update that
    /// source here, its settings encrypted under this instance's key.
    Import(SourceImportArgs),
}

#[derive(Args, Debug)]
struct SourceExportArgs {
    /// The source's slug.
    #[arg(long, visible_alias = "system")]
    source: String,
}

#[derive(Args, Debug)]
struct SourceImportArgs {
    /// Store it under this slug instead of the exported one.
    #[arg(long, visible_alias = "system")]
    source: Option<String>,
}

/// One source as `source export` prints it and `source import` reads it.
#[derive(Debug, Serialize, Deserialize)]
struct SourceExport {
    slug: String,
    name: String,
    connector: Option<String>,
    config: serde_json::Value,
    #[serde(default)]
    identity_source: bool,
    #[serde(default)]
    provisioning: bool,
    sync_interval_secs: Option<i32>,
    #[serde(default)]
    settings: Vec<SourceSetting>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SourceSetting {
    key: String,
    value: String,
    #[serde(default = "yes")]
    secret: bool,
}

fn yes() -> bool {
    true
}

#[derive(Subcommand, Debug)]
enum SupportCommand {
    /// Make a signing key. Writes its secret to --out (mode 0600) and
    /// prints the public key to compile into whomay_core::support.
    Keygen(SupportKeygenArgs),
    /// Issue a support key, signed with the secret from --signing-key.
    /// Prints the key and a ledger line (id, date, note).
    Issue(SupportIssueArgs),
    /// Check a key against the public keys in this build.
    Verify(SupportVerifyArgs),
}

#[derive(Args, Debug)]
struct SupportKeygenArgs {
    /// Where to write the secret; refused if the file exists.
    #[arg(long)]
    out: std::path::PathBuf,
}

#[derive(Args, Debug)]
struct SupportIssueArgs {
    /// The secret written by keygen.
    #[arg(long)]
    signing_key: std::path::PathBuf,
    /// Who or what the key is for, for the ledger line only.
    #[arg(long)]
    note: Option<String>,
}

#[derive(Args, Debug)]
struct SupportVerifyArgs {
    /// The key as the customer would paste it.
    key: String,
}

#[derive(Args, Debug)]
struct SyncArgs {
    /// Source slug, e.g. jumpcloud. (`--system` still works.)
    #[arg(long, visible_alias = "system")]
    source: String,

    /// Path or name of the Baton connector binary, e.g. baton-jumpcloud.
    #[arg(long)]
    connector: Option<String>,

    /// Display name for the source. Defaults to the slug.
    #[arg(long)]
    name: Option<String>,

    /// Extra argument for the connector binary, e.g. --arg --org-id=abc;
    /// repeatable.
    #[arg(long = "arg", allow_hyphen_values = true)]
    args: Vec<String>,

    /// Environment prefix for the connector's BATON_* variables.
    #[arg(long)]
    env_prefix: Option<String>,

    /// Accounts in this source create and maintain people.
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
    Operator,
    Viewer,
}

impl From<RoleArg> for Role {
    fn from(r: RoleArg) -> Self {
        match r {
            RoleArg::Admin => Role::Admin,
            RoleArg::Operator => Role::Operator,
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
        Some(Command::Support(cmd)) => support(cmd),
        Some(Command::Source(cmd)) => source(cli.serve, cmd).await,
    }
}

fn support(cmd: SupportCommand) -> anyhow::Result<()> {
    use rand::RngCore;
    use whomay_core::support as keys;
    match cmd {
        SupportCommand::Keygen(args) => {
            let mut seed = [0u8; 32];
            rand::rng().fill_bytes(&mut seed);
            let signing = keys::signing_key(&seed);
            let public = keys::public_key(&signing);
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options
                .open(&args.out)
                .map_err(|e| anyhow::anyhow!("cannot create {}: {e}", args.out.display()))?;
            use std::io::Write;
            writeln!(file, "{}", hex::encode(seed))?;
            println!(
                "secret written to {}; keep it out of the repository",
                args.out.display()
            );
            println!("public key, hex:    {}", hex::encode(public));
            let literal: Vec<String> = public.iter().map(|b| format!("0x{b:02x}")).collect();
            println!("public key, Rust:   [{}]", literal.join(", "));
            Ok(())
        }
        SupportCommand::Issue(args) => {
            let text = std::fs::read_to_string(&args.signing_key)
                .map_err(|e| anyhow::anyhow!("cannot read {}: {e}", args.signing_key.display()))?;
            let bytes = hex::decode(text.trim())
                .map_err(|_| anyhow::anyhow!("the signing key file is not 64 hex digits"))?;
            let seed: [u8; 32] = bytes
                .try_into()
                .map_err(|_| anyhow::anyhow!("the signing key file is not 32 bytes"))?;
            let signing = keys::signing_key(&seed);
            let mut id = [0u8; 8];
            rand::rng().fill_bytes(&mut id);
            let today = time::OffsetDateTime::now_utc().date();
            let key = keys::issue(&signing, id, today);
            println!("{key}");
            eprintln!(
                "ledger: {}\t{}\t{}",
                hex::encode(id),
                today,
                args.note.as_deref().unwrap_or("")
            );
            Ok(())
        }
        SupportCommand::Verify(args) => match keys::verify(&args.key) {
            Ok(info) => {
                println!("valid: id {} issued {}", info.id, info.issued_on);
                Ok(())
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        },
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

/// Makes the secret key the process's own, creating it on first start.
fn install_secret_key(args: &ServeArgs) -> anyhow::Result<()> {
    let key = whomay_db::secrets::load_or_create(&args.data_dir)?;
    whomay_db::secrets::install(key);
    Ok(())
}

async fn serve(args: ServeArgs) -> anyhow::Result<()> {
    install_secret_key(&args)?;
    let pool = connect(&args).await?;
    let mut org_id = None;
    if let Some(pool) = &pool {
        org_id = Some(whomay_db::queries::default_org_id(pool).await?);
        if whomay_db::users::count_users(pool).await? == 0 {
            tracing::warn!("no console users exist; open the console to create the first admin");
        }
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
        tokio::spawn(whomay_sync::mail::run(
            pool.clone(),
            org_id.expect("set above"),
        ));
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
        oidc: std::sync::Arc::new(whomay_api::oidc::Oidc::new().map_err(|e| anyhow::anyhow!(e))?),
    };
    let app = whomay_api::router(state, args.web_dir.as_deref());
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    tracing::info!(addr = %args.listen, "whomay-server listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn sync(serve: ServeArgs, args: SyncArgs) -> anyhow::Result<()> {
    install_secret_key(&serve)?;
    let pool = require_pool(&serve).await?;

    let system = match &args.connector {
        Some(binary) => {
            let org = whomay_db::queries::default_org_id(&pool).await?;
            let connector_name = Path::new(binary)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| binary.clone());
            let input = SystemInput {
                slug: args.source.clone(),
                name: args.name.clone().unwrap_or_else(|| args.source.clone()),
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
        None => whomay_db::queries::system_by_slug(&pool, &args.source)
            .await?
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "system {} does not exist; pass --connector to create it",
                    args.source
                )
            })?,
    };

    let report = whomay_sync::sync_system(&pool, &system).await?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

async fn source(serve: ServeArgs, cmd: SourceCommand) -> anyhow::Result<()> {
    install_secret_key(&serve)?;
    let pool = require_pool(&serve).await?;
    match cmd {
        SourceCommand::Export(args) => {
            let system = whomay_db::queries::system_by_slug(&pool, &args.source)
                .await?
                .ok_or_else(|| anyhow::anyhow!("no source {}", args.source))?;
            let settings = whomay_db::settings::system_values(&pool, system.id)
                .await?
                .into_iter()
                .map(|(key, value, secret)| SourceSetting { key, value, secret })
                .collect();
            let out = SourceExport {
                slug: system.slug,
                name: system.name,
                connector: system.connector,
                config: system.config,
                identity_source: system.identity_source,
                provisioning: system.provisioning,
                sync_interval_secs: system.sync_interval_secs,
                settings,
            };
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        SourceCommand::Import(args) => {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)?;
            let doc: SourceExport = serde_json::from_str(&text)
                .map_err(|e| anyhow::anyhow!("stdin is not what `source export` prints: {e}"))?;
            let org = whomay_db::queries::default_org_id(&pool).await?;
            let input = SystemInput {
                slug: args.source.unwrap_or(doc.slug),
                name: doc.name,
                connector: doc.connector,
                config: doc.config,
                identity_source: doc.identity_source,
                provisioning: doc.provisioning,
                sync_interval_secs: doc.sync_interval_secs,
            };
            let system = whomay_db::queries::upsert_system(&pool, org, &input).await?;
            for s in &doc.settings {
                whomay_db::settings::set_system_value(
                    &pool,
                    system.id,
                    &s.key,
                    Some(&s.value),
                    s.secret,
                )
                .await?;
            }
            eprintln!(
                "source {} stored with {} connector setting{}",
                system.slug,
                doc.settings.len(),
                if doc.settings.len() == 1 { "" } else { "s" }
            );
        }
    }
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
