//! Runs each system's sync on its schedule.
//!
//! Every tick claims the systems that are due (which moves their next run
//! forward, so a second server would not start the same sync) and runs
//! them in the background. A system with a run still in progress is left
//! for the next tick.

use std::time::Duration;

use whomay_db::PgPool;

pub const TICK: Duration = Duration::from_secs(30);

pub async fn run(pool: PgPool) {
    loop {
        if let Err(error) = tick(&pool).await {
            tracing::error!(%error, "scheduler tick failed");
        }
        tokio::time::sleep(TICK).await;
    }
}

pub async fn tick(pool: &PgPool) -> sqlx::Result<()> {
    for system in whomay_db::queries::claim_due_systems(pool).await? {
        let running = whomay_db::queries::list_sync_runs(pool, system.id, 1)
            .await?
            .first()
            .is_some_and(|r| {
                r.status == "running"
                    && time::OffsetDateTime::now_utc() - r.started_at < time::Duration::hours(6)
            });
        if running {
            tracing::info!(system = %system.slug, "scheduled sync skipped: one is still running");
            continue;
        }
        tracing::info!(system = %system.slug, "scheduled sync starting");
        let pool = pool.clone();
        tokio::spawn(async move {
            if let Err(error) = crate::sync_system(&pool, &system).await {
                tracing::error!(system = %system.slug, %error, "scheduled sync failed");
            }
        });
    }
    Ok(())
}
