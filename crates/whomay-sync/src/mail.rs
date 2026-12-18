//! Delivers the notification outbox by email.
//!
//! How mail goes out is a setting (Admin, Settings, or the environment as
//! a fallback: `WHOMAY_SMTP_URL` and `WHOMAY_MAIL_FROM`). The settings are
//! read again on every pass, so a change in the console takes effect at
//! the next tick. The base URL turns each notification's console path
//! into a link. Without a mail host nothing is sent and pending rows are
//! marked skipped, so the console still shows what would have gone.

use std::time::Duration;

use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use uuid::Uuid;
use whomay_db::PgPool;
use whomay_db::notify::{self, Notification};
use whomay_db::settings::{self, MailSecurity, MailSettings, Settings};

pub const TICK: Duration = Duration::from_secs(20);
const BATCH: i64 = 50;
const MAX_ATTEMPTS: i32 = 5;

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    #[error("the from address is not set or is not an address")]
    From,
    #[error("mail server: {0}")]
    Transport(String),
    #[error("{0}")]
    Send(String),
}

pub struct Mailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
    base_url: Option<String>,
    /// What the mailer was built from, to notice a change.
    settings: MailSettings,
}

impl Mailer {
    /// `None` when mail is not configured (no host or no from address).
    pub fn from_settings(settings: &Settings) -> Result<Option<Self>, MailError> {
        let mail = &settings.mail;
        let Some(host) = &mail.host else {
            return Ok(None);
        };
        let from: Mailbox = mail
            .from
            .as_deref()
            .ok_or(MailError::From)?
            .parse()
            .map_err(|_| MailError::From)?;
        let builder = match mail.security {
            MailSecurity::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(host),
            MailSecurity::StartTls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host),
            MailSecurity::None => Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(
                host,
            )),
        }
        .map_err(|e| MailError::Transport(e.to_string()))?;
        let mut builder = builder.timeout(Some(Duration::from_secs(30)));
        if let Some(port) = mail.port {
            builder = builder.port(port);
        }
        if let Some(user) = &mail.username {
            builder = builder.credentials(Credentials::new(
                user.clone(),
                mail.password.clone().unwrap_or_default(),
            ));
        }
        Ok(Some(Self {
            transport: builder.build(),
            from,
            base_url: settings.base_url.clone(),
            settings: mail.clone(),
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

    fn mailbox(email: &str, name: Option<&str>) -> Result<Mailbox, MailError> {
        let address = email
            .parse()
            .map_err(|e| MailError::Send(format!("bad address {email}: {e}")))?;
        Ok(Mailbox::new(name.map(String::from), address))
    }

    /// Sends one plain-text message.
    pub async fn send_text(
        &self,
        to_email: &str,
        to_name: Option<&str>,
        subject: &str,
        body: String,
    ) -> Result<(), MailError> {
        let message = Message::builder()
            .from(self.from.clone())
            .to(Self::mailbox(to_email, to_name)?)
            .subject(subject)
            .header(lettre::message::header::ContentType::TEXT_PLAIN)
            .body(body)
            .map_err(|e| MailError::Send(e.to_string()))?;
        self.transport
            .send(message)
            .await
            .map_err(|e| MailError::Send(e.to_string()))?;
        Ok(())
    }

    pub async fn send(&self, n: &Notification) -> Result<(), MailError> {
        self.send_text(
            &n.to_email,
            n.to_name.as_deref(),
            &n.subject,
            self.render(n),
        )
        .await
    }

    /// A message that proves the settings work, to whoever asked.
    pub async fn send_test(&self, to_email: &str, to_name: Option<&str>) -> Result<(), MailError> {
        let body = format!(
            "This is a test message from whomay. Mail is set up and reaches you.\n\n{}\n\nThis was sent by whomay, which keeps who may do what.\n",
            match &self.base_url {
                Some(base) => format!("The console is at {base}"),
                None =>
                    "The console has no base URL yet, so notifications will carry no links.".into(),
            }
        );
        self.send_text(to_email, to_name, "whomay can send mail", body)
            .await
    }
}

/// One pass over the outbox. Returns (sent, failed).
pub async fn deliver(pool: &PgPool, mailer: Option<&Mailer>) -> sqlx::Result<(usize, usize)> {
    let Some(mailer) = mailer else {
        let skipped =
            notify::skip_pending(pool, "mail is not configured (Admin, Settings)").await?;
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

/// Delivers the outbox every [`TICK`], rebuilding the mailer when the
/// settings change.
pub async fn run(pool: PgPool, org_id: Uuid) {
    let mut mailer: Option<Mailer> = None;
    let mut announced = false;
    loop {
        match settings::load(&pool, org_id).await {
            Ok(settings) => {
                let same = mailer.as_ref().is_some_and(|m| {
                    m.settings == settings.mail && m.base_url == settings.base_url
                });
                if !same {
                    mailer = match Mailer::from_settings(&settings) {
                        Ok(Some(m)) => {
                            tracing::info!(host = ?settings.mail.host, "notifications go out by email");
                            announced = false;
                            Some(m)
                        }
                        Ok(None) => {
                            if !announced {
                                tracing::warn!(
                                    "mail is not configured; notifications are recorded but not sent"
                                );
                                announced = true;
                            }
                            None
                        }
                        Err(error) => {
                            if !announced {
                                tracing::error!(%error, "mail is misconfigured; notifications are recorded but not sent");
                                announced = true;
                            }
                            None
                        }
                    };
                }
            }
            Err(error) => tracing::error!(%error, "settings could not be read"),
        }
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

    fn settings(base: Option<&str>) -> Settings {
        Settings {
            base_url: base.map(String::from),
            mail: MailSettings {
                host: Some("localhost".into()),
                port: Some(2525),
                security: MailSecurity::None,
                username: None,
                password: None,
                from: Some("whomay <whomay@example.com>".into()),
            },
            ..Default::default()
        }
    }

    // Building the transport needs a tokio runtime.
    #[tokio::test]
    async fn links_use_the_base_url_when_there_is_one() {
        let mailer = Mailer::from_settings(&settings(Some("https://whomay.example.com")))
            .unwrap()
            .unwrap();
        let text = mailer.render(&notification(Some("/workflows/leavers/1")));
        assert!(text.contains("Hello Jane,"));
        assert!(text.contains("https://whomay.example.com/workflows/leavers/1"));
        let mailer = Mailer::from_settings(&settings(None)).unwrap().unwrap();
        let text = mailer.render(&notification(Some("/workflows/leavers/1")));
        assert!(text.contains("go to /workflows/leavers/1"));
    }

    #[tokio::test]
    async fn mail_is_off_without_a_host_and_needs_a_from_address() {
        let none = Mailer::from_settings(&Settings::default()).unwrap();
        assert!(none.is_none());
        let mut no_from = settings(None);
        no_from.mail.from = None;
        assert!(matches!(
            Mailer::from_settings(&no_from),
            Err(MailError::From)
        ));
        let mut tls = settings(None);
        tls.mail.security = MailSecurity::Tls;
        tls.mail.username = Some("user".into());
        tls.mail.password = Some("pass".into());
        assert!(Mailer::from_settings(&tls).unwrap().is_some());
    }
}
