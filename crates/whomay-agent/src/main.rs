//! The whomay agent. Deployed next to systems the server cannot reach (AD,
//! on-premises databases, private networks). It makes outbound mTLS gRPC
//! connections to the server, pulls jobs, runs connectors, and streams
//! observations back. The server runs the same code in-process for SaaS
//! targets.
//!
//! The transport is not implemented yet; see ADR-0004.

#![forbid(unsafe_code)]

use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(name = "whomay-agent", version, about = "whomay agent")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Connect to a whomay server and run the connector jobs assigned to this agent.
    Run {
        /// Server URL, e.g. https://whomay.example.com
        #[arg(long, env = "WHOMAY_SERVER")]
        server: String,

        /// Enrolment token issued by the server. Never logged.
        #[arg(long, env = "WHOMAY_AGENT_TOKEN", hide_env_values = true)]
        token: String,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    match Cli::parse().command {
        Command::Run { server, token } => {
            anyhow::ensure!(!token.is_empty(), "an enrolment token is required");
            tracing::info!(%server, "whomay-agent starting");
            anyhow::bail!(
                "the agent transport is not implemented yet; see docs/adr/0004-connector-protocol.md"
            );
        }
    }
}
