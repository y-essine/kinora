//! Which YouTube account the app signs in with, and switching it while the
//! app runs.
//!
//! The account is the `account-cookies-command` setting that Kinora (GTK)
//! keeps in GSettings (`io.github.y_essine.Kinora`), with `account-label` as
//! its name; the launcher hands it over as `KQ_ACCOUNT_CMD`. Library,
//! services and tracks all hold the same [`Account`], so choosing another
//! profile here reaches them at once, and is written back to GSettings so
//! Kinora and the next start use it too.

use std::process::Command;
use std::sync::{Arc, OnceLock, RwLock};

use kinora_core::AccountConfig;
use serde::{Deserialize, Serialize};

const SCHEMA: &str = "io.github.y_essine.Kinora";

/// A shared, switchable account.
#[derive(Clone, Debug, Default)]
pub struct Account(Arc<RwLock<AccountConfig>>);

impl From<AccountConfig> for Account {
    /// An account of its own, not the app's (for tests and tools).
    fn from(config: AccountConfig) -> Self {
        Self(Arc::new(RwLock::new(config)))
    }
}

impl Account {
    /// The app's account: `KQ_ACCOUNT_CMD` at start, whatever was chosen since.
    pub fn shared() -> Self {
        static SHARED: OnceLock<Account> = OnceLock::new();
        SHARED
            .get_or_init(|| AccountConfig::new(std::env::var("KQ_ACCOUNT_CMD").unwrap_or_default()).into())
            .clone()
    }

    pub fn get(&self) -> AccountConfig {
        self.0.read().map(|c| c.clone()).unwrap_or_default()
    }

    pub fn set(&self, command: &str) {
        if let Ok(mut config) = self.0.write() {
            *config = AccountConfig::new(command);
        }
    }
}

/// A browser profile that is signed in to YouTube (`kinora-account --list`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub browser: String,
    pub browser_name: String,
    pub profile: String,
    pub name: String,
    /// The command that reads this profile's cookies (filled in here).
    #[serde(default)]
    pub command: String,
    /// The account in use now.
    #[serde(default)]
    pub current: bool,
}

impl Profile {
    /// "hellyeah · Chromium", as Kinora shows it.
    pub fn label(&self) -> String {
        format!("{} · {}", self.name, self.browser_name)
    }
}

/// Every signed-in browser profile, the one in use marked. Slow (reads the
/// browsers' cookie stores): call it off the UI thread.
pub fn profiles() -> Result<Vec<Profile>, String> {
    let out = Command::new("kinora-account")
        .arg("--list")
        .output()
        .map_err(|e| format!("Could not look for browsers ({e})."))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(why.lines().last().unwrap_or("Could not look for browsers.").to_owned());
    }
    parse_profiles(&String::from_utf8_lossy(&out.stdout), &Account::shared().get().cookies_command)
}

fn parse_profiles(json: &str, current: &str) -> Result<Vec<Profile>, String> {
    let mut list: Vec<Profile> = serde_json::from_str(json).map_err(|e| format!("Could not read the browser list ({e})."))?;
    for profile in &mut list {
        profile.command = command_for(&profile.browser, &profile.profile);
        profile.current = profile.command == current.trim();
    }
    Ok(list)
}

/// The same command Kinora (GTK) saves for a profile, so both apps agree.
fn command_for(browser: &str, profile: &str) -> String {
    format!("kinora-account --browser {} --profile {}", quote(browser), quote(profile))
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Signs in with `command` (empty: signs out) from now on, here and in
/// Kinora's settings.
pub fn choose(command: &str, label: &str) {
    forget_other_cookies(command);
    Account::shared().set(command);
    if std::env::var_os("KQ_NO_GSETTINGS").is_none() {
        for (key, value) in [("account-cookies-command", command), ("account-label", label)] {
            let saved = Command::new("gsettings").args(["set", SCHEMA, key, value]).status();
            if !matches!(saved, Ok(s) if s.success()) {
                eprintln!("Account: could not save {key} in GSettings");
            }
        }
    }
}

/// Deletes the cookies `kinora-account` saved for any other account than
/// `command`'s (all of them when signing out): an account left is not kept
/// signed in on disk.
fn forget_other_cookies(command: &str) {
    let Some(dir) = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".cache")))
        .map(|cache| cache.join("kinora"))
    else {
        return;
    };
    let keep = browser_of(command).map(|(browser, profile)| cookies_name(&browser, &profile));
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = name.starts_with("cookies-") && name.ends_with(".txt");
        if ours && keep.as_deref() != Some(name.as_str()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The file `kinora-account` saves a browser profile's cookies in (its
/// `out_path`).
fn cookies_name(browser: &str, profile: &str) -> String {
    let safe = |part: &str| -> String {
        let base = part.trim_end_matches('/').rsplit('/').next().unwrap_or(part);
        base.chars().map(|ch| if ch.is_alphanumeric() { ch } else { '_' }).collect()
    };
    format!("cookies-{}-{}.txt", safe(browser), safe(profile))
}

/// The name of the account in use ("" when there is none).
pub fn label() -> String {
    if !Account::shared().get().is_connected() {
        return String::new();
    }
    let out = Command::new("gsettings").args(["get", SCHEMA, "account-label"]).output();
    let label = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
    let label = label.trim_matches('\'').trim_matches('"').to_owned();
    if label.is_empty() { "YouTube account".to_owned() } else { label }
}

/// Opens YouTube in the account's own browser profile, to sign in again
/// there when YouTube has ended the session.
pub fn open_in_browser() -> Result<(), String> {
    let command = Account::shared().get().cookies_command;
    let (browser, profile) = browser_of(&command).ok_or("This account is not from a browser.")?;
    let (program, args): (&str, Vec<String>) = match browser.as_str() {
        "firefox" | "librewolf" => (if browser == "firefox" { "firefox" } else { "librewolf" }, vec!["--profile".into(), profile, "https://www.youtube.com".into()]),
        "chrome" => ("google-chrome-stable", vec![format!("--profile-directory={profile}"), "https://www.youtube.com".into()]),
        "brave" => ("brave", vec![format!("--profile-directory={profile}"), "https://www.youtube.com".into()]),
        "vivaldi" => ("vivaldi-stable", vec![format!("--profile-directory={profile}"), "https://www.youtube.com".into()]),
        "edge" => ("microsoft-edge-stable", vec![format!("--profile-directory={profile}"), "https://www.youtube.com".into()]),
        _ => ("chromium", vec![format!("--profile-directory={profile}"), "https://www.youtube.com".into()]),
    };
    Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open {program} ({e})."))
}

/// The browser and profile in a `kinora-account --browser B --profile P` command.
fn browser_of(command: &str) -> Option<(String, String)> {
    let words = shell_words(command);
    let after = |flag: &str| words.iter().position(|w| w == flag).and_then(|i| words.get(i + 1)).cloned();
    Some((after("--browser")?, after("--profile")?))
}

/// Splits a command line the way `sh` does for plain words and '…' / "…" quotes.
fn shell_words(command: &str) -> Vec<String> {
    let (mut words, mut word, mut quote, mut any) = (Vec::new(), String::new(), None::<char>, false);
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, '\\') => word.extend(chars.next()),
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            (None, c) => word.push(c),
        }
    }
    if any || !word.is_empty() {
        words.push(word);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cookies_file_is_named_as_kinora_account_names_it() {
        assert_eq!(cookies_name("chrome", "Default"), "cookies-chrome-Default.txt");
        assert_eq!(cookies_name("chromium", "Profile 3"), "cookies-chromium-Profile_3.txt");
        assert_eq!(cookies_name("firefox", "/home/x/.mozilla/firefox/ab.default-release"), "cookies-firefox-ab_default_release.txt");
    }

    #[test]
    fn the_listed_profiles_get_kinoras_command_and_the_current_one_is_marked() {
        let json = r#"[{"browser":"chromium","browser_name":"Chromium","profile":"Default","name":"Work"},
                       {"browser":"chromium","browser_name":"Chromium","profile":"Profile 3","name":"hellyeah"}]"#;
        let list = parse_profiles(json, "kinora-account --browser 'chromium' --profile 'Profile 3'").unwrap();
        assert_eq!(list[1].command, "kinora-account --browser 'chromium' --profile 'Profile 3'");
        assert!(!list[0].current && list[1].current);
        assert_eq!(list[1].label(), "hellyeah · Chromium");
        assert!(parse_profiles("nope", "").is_err());
    }

    #[test]
    fn the_browser_and_profile_come_back_out_of_the_command() {
        assert_eq!(
            browser_of("kinora-account --browser 'chromium' --profile 'Profile 3'"),
            Some(("chromium".into(), "Profile 3".into()))
        );
        assert_eq!(browser_of(&command_for("firefox", "/home/x/it's")), Some(("firefox".into(), "/home/x/it's".into())));
        assert_eq!(browser_of("kinora-account --file '/a b.txt'"), None);
    }

    #[test]
    fn a_shared_account_switches_for_everyone_who_holds_it() {
        let one = Account::from(AccountConfig::anonymous());
        let two = one.clone();
        one.set("kinora-account --file x");
        assert!(two.get().is_connected());
    }
}
