//! The Kinora account on this computer (not the YouTube one: that is
//! `crate::account`): signing in by pairing with a device that is signed in,
//! the tokens, and who this install is to the account's other devices.
//!
//! Tokens: a 15-minute access token, refreshed ahead of its end with a
//! one-use refresh token. The server rotates it, and a refresh token used
//! twice signs the device out, so refreshes go one at a time here and the
//! new pair is written before anyone gets the access token. They live in
//! `kinora-account.json` beside the settings, readable by the user only
//! (mode 600), and are never logged or printed.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::proto::Hello;

pub const DEFAULT_BASE: &str = "https://kinora-api.yessine.xyz";
const ACCOUNT_FILE: &str = "kinora-account.json";
const DEVICE_FILE: &str = "connect-device.json";
/// An access token with less than this left (ms) is renewed before use.
const EARLY: f64 = 60_000.0;

pub fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |since| since.as_secs_f64() * 1000.0)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct User {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

impl User {
    /// What to call the account on screen.
    pub fn label(&self) -> String {
        self.name.clone().or_else(|| self.email.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| "Kinora account".to_owned())
    }
}

/// (No `Debug`: nothing of it is ever printed.)
#[derive(Clone, Serialize, Deserialize)]
struct Account {
    base: String,
    access: String,
    /// When the access token ends, ms since 1970.
    access_exp: f64,
    refresh: String,
    user: User,
}

#[derive(Deserialize)]
struct Tokens {
    access: String,
    refresh: String,
    expires_in: f64,
    user: User,
}

/// Who this install is: an id made once, and the name once the server holds one.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Identity {
    #[serde(default)]
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// The server could not be reached.
    Offline,
    /// It answered with this status, and said this.
    Status(u16, String),
    SignedOut,
}

impl ApiError {
    pub fn status(&self) -> u16 {
        match self {
            ApiError::Status(status, _) => *status,
            ApiError::SignedOut => 401,
            ApiError::Offline => 0,
        }
    }
}

pub struct Store {
    dir: PathBuf,
    base: String,
    client: reqwest::Client,
    account: Mutex<Option<Account>>,
    identity: Mutex<Identity>,
    /// One refresh at a time.
    refreshing: tokio::sync::Mutex<()>,
    /// Counts sign-ins and sign-outs, for whoever follows them (the socket).
    signs: tokio::sync::watch::Sender<u64>,
    /// Called after anything the screen shows of the account changed.
    on_change: Mutex<Option<Box<dyn Fn() + Send>>>,
}

/// Writes a file only its owner can read, whole or not at all.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temporary)?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// A random id (uuid v4), made once per install.
fn new_id() -> String {
    let mut bytes = [0u8; 16];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut file| std::io::Read::read_exact(&mut file, &mut bytes));
    if read.is_err() {
        // (Never in practice; still unique enough for a device id.)
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos());
        bytes = (nanos ^ (u128::from(std::process::id()) << 64)).to_le_bytes();
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

/// "Yessine’s laptop": from the user's real name when the system has one,
/// else the computer's name.
pub fn nice_name() -> String {
    let laptop = std::fs::read_dir("/sys/class/power_supply")
        .map(|entries| entries.flatten().any(|entry| entry.file_name().to_string_lossy().starts_with("BAT")))
        .unwrap_or(false);
    let login = std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).unwrap_or_default();
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    name_from(&login, &passwd, host.trim(), laptop)
}

fn name_from(login: &str, passwd: &str, host: &str, laptop: bool) -> String {
    let what = if laptop { "laptop" } else { "computer" };
    let real = passwd
        .lines()
        .map(|line| line.split(':').collect::<Vec<_>>())
        .find(|fields| !login.is_empty() && fields.first() == Some(&login))
        .and_then(|fields| fields.get(4).map(|gecos| gecos.split(',').next().unwrap_or("").trim().to_owned()))
        .and_then(|full| full.split_whitespace().next().map(str::to_owned))
        .filter(|first| first.chars().any(char::is_alphabetic));
    let name = match real {
        Some(first) => format!("{first}’s {what}"),
        None if !host.is_empty() && host != "localhost" => host.to_owned(),
        None => format!("Linux {what}"),
    };
    name.chars().take(40).collect()
}

impl Store {
    /// Reads what is kept in `dir`. `base`: the server (an account kept for
    /// another one is not used).
    pub fn open(dir: PathBuf, base: String) -> Self {
        let read = |file: &str| std::fs::read_to_string(dir.join(file)).ok();
        let account = read(ACCOUNT_FILE)
            .and_then(|text| serde_json::from_str::<Account>(&text).ok())
            .filter(|account| account.base == base && !account.refresh.is_empty());
        let mut identity = read(DEVICE_FILE).and_then(|text| serde_json::from_str::<Identity>(&text).ok()).unwrap_or_default();
        if identity.id.is_empty() || identity.id.len() > 64 {
            identity.id = new_id();
            let _ = write_private(&dir.join(DEVICE_FILE), &serde_json::to_string(&identity).unwrap_or_default());
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(10))
            .user_agent("kinora-desktop")
            .build()
            .unwrap_or_default();
        Self {
            dir,
            base,
            client,
            account: Mutex::new(account),
            identity: Mutex::new(identity),
            refreshing: tokio::sync::Mutex::new(()),
            signs: tokio::sync::watch::channel(0).0,
            on_change: Mutex::new(None),
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn on_change(&self, call: Box<dyn Fn() + Send>) {
        *lock(&self.on_change) = Some(call);
    }

    fn changed(&self) {
        if let Some(call) = lock(&self.on_change).as_ref() {
            call();
        }
    }

    /// Follows sign-ins and sign-outs.
    pub fn signs(&self) -> tokio::sync::watch::Receiver<u64> {
        self.signs.subscribe()
    }

    pub fn user(&self) -> Option<User> {
        lock(&self.account).as_ref().map(|account| account.user.clone())
    }

    pub fn signed_in(&self) -> bool {
        lock(&self.account).is_some()
    }

    pub fn device_id(&self) -> String {
        lock(&self.identity).id.clone()
    }

    pub fn device_name(&self) -> String {
        lock(&self.identity).name.clone().unwrap_or_else(nice_name)
    }

    pub fn hello(&self) -> Hello {
        Hello { id: self.device_id(), name: self.device_name(), kind: "desktop", app: "kinora-desktop", play: true }
    }

    /// The name the server holds for this device (after a rename, here or elsewhere).
    pub fn adopt_name(&self, name: &str) {
        let name = name.trim();
        {
            let mut identity = lock(&self.identity);
            if name.is_empty() || identity.name.as_deref() == Some(name) {
                return;
            }
            identity.name = Some(name.to_owned());
            let _ = write_private(&self.dir.join(DEVICE_FILE), &serde_json::to_string(&*identity).unwrap_or_default());
        }
        self.changed();
    }

    fn keep(&self, next: Option<Account>) {
        let path = self.dir.join(ACCOUNT_FILE);
        let kept = match &next {
            Some(account) => write_private(&path, &serde_json::to_string(account).unwrap_or_default()),
            None => match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
        };
        if let Err(e) = kept {
            eprintln!("Kinora account: could not write {}: {e}", path.display());
        }
        let signs = {
            let mut account = lock(&self.account);
            let signs = account.is_some() != next.is_some() || account.as_ref().zip(next.as_ref()).is_some_and(|(old, new)| old.user.id != new.user.id);
            *account = next;
            signs
        };
        if signs {
            self.signs.send_modify(|count| *count += 1);
        }
        self.changed();
    }

    fn adopt(&self, tokens: Tokens) -> User {
        let user = tokens.user.clone();
        self.keep(Some(Account {
            base: self.base.clone(),
            access: tokens.access,
            access_exp: now_ms() + tokens.expires_in * 1000.0,
            refresh: tokens.refresh,
            user: tokens.user,
        }));
        user
    }

    async fn raw(&self, method: reqwest::Method, path: &str, body: Option<&Value>, token: Option<&str>) -> Result<Value, ApiError> {
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        if let Some(body) = body {
            request = request.header(reqwest::header::CONTENT_TYPE, "application/json").body(body.to_string());
        }
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(|_| ApiError::Offline)?;
        let status = response.status();
        let text = response.text().await.map_err(|_| ApiError::Offline)?;
        let data = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(data);
        }
        let said = data.get("message").and_then(Value::as_str).unwrap_or("").to_owned();
        Err(ApiError::Status(status.as_u16(), said))
    }

    /// Signs this computer in with the code a signed-in device shows.
    pub async fn claim(&self, code: &str) -> Result<User, ApiError> {
        let body = json!({ "code": code.trim().to_uppercase(), "device": self.device_name() });
        let data = self.raw(reqwest::Method::POST, "/v1/auth/pair/claim", Some(&body), None).await?;
        let tokens: Tokens = serde_json::from_value(data).map_err(|_| ApiError::Status(502, "the server's answer made no sense".to_owned()))?;
        Ok(self.adopt(tokens))
    }

    /// Step 1 of signing in with the account's email, when no other device
    /// is at hand: the server mails it a 6-digit code (404: no account has
    /// that email).
    pub async fn request_code(&self, email: &str) -> Result<(), ApiError> {
        let body = json!({ "email": email.trim(), "existing": true });
        self.raw(reqwest::Method::POST, "/v1/auth/code", Some(&body), None).await.map(|_| ())
    }

    /// Step 2: the mailed code signs this computer in (401: wrong or expired).
    pub async fn verify_code(&self, email: &str, code: &str) -> Result<User, ApiError> {
        let body = json!({ "email": email.trim(), "code": code.trim(), "device": self.device_name() });
        let data = self.raw(reqwest::Method::POST, "/v1/auth/verify", Some(&body), None).await?;
        let tokens: Tokens = serde_json::from_value(data).map_err(|_| ApiError::Status(502, "the server's answer made no sense".to_owned()))?;
        Ok(self.adopt(tokens))
    }

    /// Puts an email on the signed-in account, so it can be found again:
    /// step 1 mails a code to it (409: another account has it).
    pub async fn add_email(&self, email: &str) -> Result<(), ApiError> {
        self.call(reqwest::Method::POST, "/v1/me/email", Some(json!({ "email": email.trim() }))).await.map(|_| ())
    }

    /// Step 2: the mailed code; the account has that email from now on.
    pub async fn confirm_email(&self, email: &str, code: &str) -> Result<User, ApiError> {
        let body = json!({ "email": email.trim(), "code": code.trim() });
        let data = self.call(reqwest::Method::POST, "/v1/me/email/verify", Some(body)).await?;
        let user: User = serde_json::from_value(data).map_err(|_| ApiError::Status(502, "the server's answer made no sense".to_owned()))?;
        // (Not while a refresh is under way: its new tokens must not be written over.)
        let _one = self.refreshing.lock().await;
        let next = lock(&self.account).clone().filter(|account| account.user.id == user.id || user.id.is_empty()).map(|mut account| {
            account.user.email = user.email.clone();
            if user.name.is_some() {
                account.user.name = user.name.clone();
            }
            account
        });
        if next.is_some() {
            self.keep(next);
        }
        Ok(user)
    }

    /// A fresh access token, refreshing once for everyone waiting; `None`
    /// when signed out. `refused`: an access token the server just turned
    /// down, so the one kept is renewed even if it looks good (unless it is
    /// another one by now). A refusal of the refresh signs this computer
    /// out; no network keeps the account for later.
    pub async fn access(&self, refused: Option<&str>) -> Result<Option<String>, ApiError> {
        let good = |account: &Account| account.access_exp - now_ms() > EARLY && refused != Some(account.access.as_str());
        {
            let account = lock(&self.account);
            let Some(account) = account.as_ref() else { return Ok(None) };
            if good(account) {
                return Ok(Some(account.access.clone()));
            }
        }
        let _one = self.refreshing.lock().await;
        // (Someone else may have renewed it while this waited.)
        let refresh = {
            let account = lock(&self.account);
            let Some(account) = account.as_ref() else { return Ok(None) };
            if good(account) {
                return Ok(Some(account.access.clone()));
            }
            account.refresh.clone()
        };
        match self.raw(reqwest::Method::POST, "/v1/auth/refresh", Some(&json!({ "refresh": refresh })), None).await {
            Ok(data) => {
                let tokens: Tokens = serde_json::from_value(data).map_err(|_| ApiError::Status(502, String::new()))?;
                let access = tokens.access.clone();
                self.adopt(tokens);
                Ok(Some(access))
            }
            Err(e) => {
                // Revoked or expired: this computer is signed out.
                if matches!(e.status(), 401 | 403) {
                    self.keep(None);
                    return Ok(None);
                }
                Err(e)
            }
        }
    }

    /// A call as the account; once more with a new token on a 401.
    pub async fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, ApiError> {
        let token = self.access(None).await?.ok_or(ApiError::SignedOut)?;
        match self.raw(method.clone(), path, body.as_ref(), Some(&token)).await {
            Err(ApiError::Status(401, _)) => {
                let token = self.access(Some(&token)).await?.ok_or(ApiError::SignedOut)?;
                self.raw(method, path, body.as_ref(), Some(&token)).await
            }
            other => other,
        }
    }

    /// Forgets the account here at once, and tells the server its tokens are over.
    pub async fn sign_out(&self) {
        let refresh = lock(&self.account).as_ref().map(|account| account.refresh.clone());
        self.keep(None);
        if let Some(refresh) = refresh {
            let _ = self.raw(reqwest::Method::POST, "/v1/auth/logout", Some(&json!({ "refresh": refresh })), None).await;
        }
    }

    /// Renames this device for the whole account (1 to 40 characters).
    pub async fn rename(&self, name: &str) -> Result<(), ApiError> {
        let name: String = name.trim().chars().take(40).collect();
        if name.is_empty() {
            return Err(ApiError::Status(400, "a name is 1 to 40 characters".to_owned()));
        }
        let path = format!("/v1/me/devices/{}", self.device_id());
        match self.call(reqwest::Method::PATCH, &path, Some(json!({ "name": name }))).await {
            // (Not known to the server yet: the next hello carries the name.)
            Ok(_) | Err(ApiError::Status(404, _)) => {
                self.adopt_name(&name);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    pub fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kq-connect-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_device_name_comes_from_the_real_name_or_the_host() {
        let passwd = "root:x:0:0::/root:/bin/bash\nyess:x:1000:1000:Yessine Example,,,:/home/yess:/bin/bash\nplain:x:1001:1001::/home/plain:/bin/sh\n";
        assert_eq!(name_from("yess", passwd, "box", true), "Yessine’s laptop");
        assert_eq!(name_from("yess", passwd, "box", false), "Yessine’s computer");
        assert_eq!(name_from("plain", passwd, "box", true), "box");
        assert_eq!(name_from("nobody", passwd, "", true), "Linux laptop");
        assert_eq!(name_from("", passwd, "localhost", false), "Linux computer");
        assert!(name_from("x", "x:x:1:1:Averyveryveryveryveryveryveryveryveryverylongname:/:/", "", true).chars().count() <= 40);
    }

    #[test]
    fn the_device_id_is_made_once_and_kept() {
        let dir = scratch("id");
        let first = Store::open(dir.clone(), DEFAULT_BASE.to_owned());
        let id = first.device_id();
        assert_eq!(id.len(), 36);
        assert_eq!(id.as_bytes()[14], b'4');
        assert!(!first.signed_in());
        first.adopt_name("Desk");
        let again = Store::open(dir.clone(), DEFAULT_BASE.to_owned());
        assert_eq!(again.device_id(), id);
        assert_eq!(again.device_name(), "Desk");
        assert_ne!(new_id(), new_id());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tokens_are_kept_for_the_user_only_and_for_their_server_only() {
        let dir = scratch("tokens");
        let store = Store::open(dir.clone(), "http://one.invalid".to_owned());
        let changes = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let seen = changes.clone();
        store.on_change(Box::new(move || {
            seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }));
        let signs = store.signs();
        store.adopt(Tokens {
            access: "an-access-token".into(),
            refresh: "a-refresh-token".into(),
            expires_in: 900.0,
            user: User { id: "u1".into(), email: None, name: Some("someone".into()) },
        });
        assert!(store.signed_in());
        assert_eq!(*signs.borrow(), 1);
        assert_eq!(changes.load(std::sync::atomic::Ordering::Relaxed), 1);
        let file = dir.join(ACCOUNT_FILE);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        // The next start finds it; another server's build does not use it.
        assert_eq!(Store::open(dir.clone(), "http://one.invalid".to_owned()).user().unwrap().label(), "someone");
        assert!(!Store::open(dir.clone(), "http://two.invalid".to_owned()).signed_in());
        store.keep(None);
        assert!(!file.exists());
        assert_eq!(*signs.borrow(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
