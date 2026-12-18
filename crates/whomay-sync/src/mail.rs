//! Delivers the notification outbox by email.
//!
//! Configured from the environment: `WHOMAY_SMTP_URL` (such as
//! `smtps://user:pass@mail.example.com:465` or
//! `smtp://mail.example.com:587`, which upgrades with STARTTLS) and
//! `WHOMAY_MAIL_FROM`. `WHOMAY_BASE_URL` turns each notification's console
//! path into a link. Without an SMTP URL nothing is sent and pending rows
//! are marked skipped, so the console still shows what would have gone.

use std::time::Duration;

use lettre::message::Mailbox;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use whomay_db::PgPool;
use whomay_db::notify::{self, Notification};

pub const TICK: Duration = Duration::from_secs(20);
const BATCH: i64 = 50;
const MAX_ATTEMPTS: i32 = 5;

#[derive(Debug, Clone)]
pub struct MailConfig {
    /// `None`: mail is off.
    pub smtp_url: Option<String>,
    pub from: Option<String>,
    /// Where the console lives, for links; no trailing slash.
    pub base_url: Option<String>,
}

impl MailConfig {
    pub fn from_env() -> Self {
        let get = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        Self {
            smtp_url: get("WHOMAY_SMTP_URL"),
            from: get("WHOMAY_MAIL_FROM"),
            base_url: get("WHOMAY_BASE_URL").map(|u| u.trim_end_matches('/').to_string()),
        }
    }

    pub fn enabled(&self) -> bool {
        self.smtp_url.is_some()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    #[error("WHOMAY_MAIL_FROM is not set or not an address")]
    From,
    #[error("WHOMAY_SMTP_URL: {0}")]
    Url(String),
    #[error("{0}")]
    Send(String),
}

pub struct Mailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
    base_url: Option<String>,
}

impl Mailer {
    pub fn new(config: &MailConfig) -> Result<Option<Self>, MailError> {
        let Some(url) = &config.smtp_url else {
            return Ok(None);
        };
        let from: Mailbox = config
            .from
            .as_deref()
            .ok_or(MailError::From)?
            .parse()
            .map_err(|_| MailError::From)?;
        let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
            .map_err(|e| MailError::Url(e.to_string()))?
            .timeout(Some(Duration::from_secs(30)))
            .build();
        Ok(Some(Self {
            transport,
            from,
            base_url: config.base_url.clone(),
        }))
    }

    /// The text of one notification: the body, then where to go.
    pub fn render(&self, n: &Notification) -> String {
        let mut text = String::new();
        if let Some(name) = &n.to_name {
            text.push_str(&format!("Hello {name},\n\n"));
        }
        text.push_str(&n.body);
        text.push_str("\n\n");
        match (&self.base_url, &n.path) {
            (Some(base), Some(path)) => {
                text.push_str(&format!("Open it in whomay: {base}{path}\n"))
            }
            (None, Some(path)) => text.push_str(&format!("Open whomay and go to {path}\n")),
            _ => text.push_str("Open whomay to see it.\n"),
        }
        text.push_str("\nThis was sent by whomay, which keeps who may do what.\n");
        text
    }

    pub async fn send(&self, n: &Notification) -> Result<(), MailError> {
        let to: Mailbox = match &n.to_name {
            Some(name) => Mailbox::new(
                Some(name.clone()),
                n.to_email
                    .parse()
                    .map_err(|e| MailError::Send(format!("bad address {}: {e}", n.to_email)))?,
            ),
            None => n
                .to_email
                .parse()
                .map_err(|e| MailError::Send(format!("bad address {}: {e}", n.to_email)))?,
        };
        let message = Message::builder()
            .from(self.from.clone())
            .to(to)
            .subject(&n.subject)
            .header(lettre::message::header::ContentType::TEXT_PLAIN)
            .body(self.render(n))
            .map_err(|e| MailError::Send(e.to_string()))?;
        self.transport
            .send(message)
            .await
            .map_err(|e| MailError::Send(e.to_string()))?;
        Ok(())
    }
}

/// One pass over the outbox. Returns (sent, failed).
pub async fn deliver(pool: &PgPool, mailer: Option<&Mailer>) -> sqlx::Result<(usize, usize)> {
    let Some(mailer) = mailer else {
        let skipped =
            notify::skip_pending(pool, "mail is not configured (WHOMAY_SMTP_URL)").await?;
        if skipped > 0 {
            tracing::info!(skipped, "notifications skipped: mail is not configured");
        }
        return Ok((0, 0));
    };
    let mut sent = 0;
    let mut failed = 0;
    for n in notify::pending(pool, BATCH).await? {
        match mailer.send(&n).await {
            Ok(()) => {
                notify::mark_sent(pool, n.id).await?;
                sent += 1;
            }
            Err(error) => {
                tracing::warn!(id = %n.id, to = %n.to_email, %error, "notification not sent");
                notify::mark_failed(pool, n.id, &error.to_string(), MAX_ATTEMPTS).await?;
                failed += 1;
            }
        }
    }
    Ok((sent, failed))
}

/// Delivers the outbox every [`TICK`].
pub async fn run(pool: PgPool, mailer: Option<Mailer>) {
    loop {
        match deliver(&pool, mailer.as_ref()).await {
            Ok((sent, failed)) if sent + failed > 0 => {
                tracing::info!(sent, failed, "notifications delivered");
            }
            Ok(_) => {}
            Err(error) => tracing::error!(%error, "notification delivery failed"),
        }
        tokio::time::sleep(TICK).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(path: Option<&str>) -> Notification {
        Notification {
            id: uuid::Uuid::nil(),
            kind: "test".into(),
            ref_id: None,
            to_email: "jane@example.com".into(),
            to_name: Some("Jane".into()),
            subject: "s".into(),
            body: "Something waits on you.".into(),
            path: path.map(String::from),
            status: "pending".into(),
            attempts: 0,
            error: None,
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            sent_at: None,
        }
    }

    fn mailer(base: Option<&str>) -> Mailer {
        Mailer::new(&MailConfig {
            smtp_url: Some("smtp://localhost:2525".into()),
            from: Some("whomay <whomay@example.com>".into()),
            base_url: base.map(String::from),
        })
        .unwrap()
        .unwrap()
    }

    // Building the transport needs a tokio runtime.
    #[tokio::test]
    async fn links_use_the_base_url_when_there_is_one() {
        let text = mailer(Some("https://whomay.example.com"))
            .render(&notification(Some("/workflows/leavers/1")));
        assert!(text.contains("Hello Jane,"));
        assert!(text.contains("https://whomay.example.com/workflows/leavers/1"));
        let text = mailer(None).render(&notification(Some("/workflows/leavers/1")));
        assert!(text.contains("go to /workflows/leavers/1"));
    }

    #[tokio::test]
    async fn mail_is_off_without_an_smtp_url() {
        let none = Mailer::new(&MailConfig {
            smtp_url: None,
            from: None,
            base_url: None,
        })
        .unwrap();
        assert!(none.is_none());
        let err = Mailer::new(&MailConfig {
            smtp_url: Some("smtp://localhost".into()),
            from: None,
            base_url: None,
        })
        .err()
        .unwrap();
        assert!(matches!(err, MailError::From));
    }
}
