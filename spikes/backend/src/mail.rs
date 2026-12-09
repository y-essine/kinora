use std::sync::Arc;

/// Sends sign-in codes. Development logs them; production plugs an SMTP or API mailer in here.
pub trait Mailer: Send + Sync + 'static {
    fn send_code(&self, email: &str, code: &str);
}

/// Writes the code to the log (KINORA_LOG_CODES=1) or drops it.
pub struct LogMailer {
    pub show: bool,
}

impl Mailer for LogMailer {
    fn send_code(&self, email: &str, code: &str) {
        if self.show {
            tracing::info!(%email, %code, "sign-in code");
        } else {
            tracing::warn!(%email, "no mailer configured: sign-in code not sent");
        }
    }
}

/// Keeps the last code per email, for tests.
#[derive(Default)]
pub struct MemoryMailer {
    pub sent: dashmap::DashMap<String, String>,
}

impl Mailer for Arc<MemoryMailer> {
    fn send_code(&self, email: &str, code: &str) {
        self.sent.insert(email.to_string(), code.to_string());
    }
}
