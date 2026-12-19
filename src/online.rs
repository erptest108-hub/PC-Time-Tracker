//! Online layer.
//! Phase 1: a local sync summary (no network).
//! Phase 2: accounts and secure sign-in. All network calls run on background threads and report
//! back through a message queue, so the window never waits for them. Passwords are sent once to the
//! online service and never stored. The refresh token is kept in Windows Credential Manager.

use chrono::{Duration as CDur, Local};
use eframe::egui::{self, RichText, Ui};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::app::App;
use crate::db::Db;
use crate::widgets::*;

pub(crate) const SCHEMA_VERSION: u32 = 1;
pub(crate) const PAYLOAD_DAYS: i64 = 7;
const KEYRING_SERVICE: &str = "PCTimeTracker";
const KEYRING_USER: &str = "refresh-token";
const DEFAULT_NICK: &str = "My PC";

// ------------------------------------------------------------ phase 1: local sync summary

/// Stable identifier for this PC. Created once and kept in the settings table.
pub(crate) fn device_id(db: &Db) -> String {
    if let Some(id) = db.get_setting("device_id").filter(|s| !s.is_empty()) {
        return id;
    }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let id = format!("{:016x}-{:08x}", nanos as u64, std::process::id());
    let _ = db.set_setting("device_id", &id);
    id
}

/// The name friends see for this PC. Set by the owner; the computer name is never used.
pub(crate) fn device_name(db: &Db) -> String {
    db.get_setting("device_nickname")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_NICK.to_string())
}

/// Writes text as a JSON string literal, with quotes, backslashes, and control characters escaped.
pub(crate) fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Builds the seven-day summary (schema 1). Days with no activity are included as zeros,
/// so the summary always has exactly seven entries.
pub(crate) fn payload_v1(db: &Db) -> String {
    let today = Local::now().date_naive();
    let first = today - CDur::days(PAYLOAD_DAYS - 1);
    let rows = db
        .daily_totals(&first.format("%Y-%m-%d").to_string(), &today.format("%Y-%m-%d").to_string())
        .unwrap_or_default();

    let mut days = Vec::new();
    for i in 0..PAYLOAD_DAYS {
        let d = (first + CDur::days(i)).format("%Y-%m-%d").to_string();
        let (g, a) = rows
            .iter()
            .find(|(day, _, _)| *day == d)
            .map(|(_, g, a)| (*g, *a))
            .unwrap_or((0, 0));
        days.push(format!(
            "{{\"day\": {}, \"games_seconds\": {}, \"apps_seconds\": {}}}",
            json_str(&d),
            g,
            a
        ));
    }

    format!(
        "{{\n  \"schema\": {SCHEMA_VERSION},\n  \"exported_at\": {},\n  \"device\": {{\"id\": {}, \"name\": {}}},\n  \"days\": [\n    {}\n  ]\n}}\n",
        json_str(&Local::now().to_rfc3339()),
        json_str(&device_id(db)),
        json_str(&device_name(db)),
        days.join(",\n    ")
    )
}

impl App {
    /// Saves the summary to a file the owner chooses. Nothing is sent anywhere.
    pub(crate) fn export_sync_payload(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("pc-time-tracker-sync.json")
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        let text = payload_v1(&self.db);
        match std::fs::write(&path, text) {
            Ok(_) => self.toast("Sync summary saved. Nothing was sent anywhere."),
            Err(e) => self.toast(format!("Export failed: {e}")),
        }
    }
}

// ------------------------------------------------------------ phase 2: accounts

#[derive(Deserialize)]
struct Config {
    project_url: String,
    publishable_key: String,
}

fn config_path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PCTimeTracker")
        .join("online.json")
}

/// Reads the project address and public key saved during setup (never the secret key).
fn load_config() -> Result<Config, String> {
    let text = std::fs::read_to_string(config_path())
        .map_err(|_| "Online settings are missing. Save the project address and key first.".to_string())?;
    parse_config(&text)
}

/// Parses the settings text. Accepts a byte-order mark, which Windows PowerShell 5.1 adds when it writes UTF-8.
fn parse_config(text: &str) -> Result<Config, String> {
    let text = text.trim_start_matches('\u{feff}');
    let c: Config = serde_json::from_str(text).map_err(|e| {
        format!("The online settings file is not valid ({e}). Save it again as plain UTF-8 without a byte-order mark.")
    })?;
    let project_url = c.project_url.trim().trim_end_matches('/').to_string();
    let publishable_key = c.publishable_key.trim().to_string();
    if !project_url.starts_with("https://") {
        return Err("The project address must start with https://".to_string());
    }
    if publishable_key.is_empty() {
        return Err("The publishable key is empty.".to_string());
    }
    Ok(Config {
        project_url,
        publishable_key,
    })
}

/// The signed-in account, kept in memory only. The access token is short-lived.
#[derive(Clone)]
pub(crate) struct Session {
    #[allow(dead_code)]
    pub user_id: String,
    pub email: String,
    pub username: String,
    access: String,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static MESSAGES: Mutex<Vec<String>> = Mutex::new(Vec::new());

const OTP_COOLDOWN_SECS: u64 = 60;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AuthView {
    Auth,
    VerifySignup,
    LoginOtpSend,
    LoginOtpVerify,
    ResetSend,
    ResetVerify,
}

/// All sign-in, OTP, account security, and device-nickname state.
/// Passwords are cleared as soon as they are submitted.
struct Form {
    email: String,
    password: String,
    username: String,
    display: String,
    create: bool,
    show_password: bool,
    // Unauthenticated OTP / recovery state
    view: AuthView,
    pending_email: String,
    otp_code: String,
    // Signed-in security state
    force_new_password: bool,
    new_password: String,
    new_password_confirm: String,
    show_new_password: bool,
    email_change_active: bool,
    old_email_snapshot: String,
    new_email: String,
    confirm_new_inbox: bool,
    email_change_code: String,
    // Cooldown & device nickname buffer
    last_otp_sent: Option<std::time::Instant>,
    nick_buf: Option<String>,
}

static FORM: Mutex<Form> = Mutex::new(Form {
    email: String::new(),
    password: String::new(),
    username: String::new(),
    display: String::new(),
    create: false,
    show_password: false,
    view: AuthView::Auth,
    pending_email: String::new(),
    otp_code: String::new(),
    force_new_password: false,
    new_password: String::new(),
    new_password_confirm: String::new(),
    show_new_password: false,
    email_change_active: false,
    old_email_snapshot: String::new(),
    new_email: String::new(),
    confirm_new_inbox: false,
    email_change_code: String::new(),
    last_otp_sent: None,
    nick_buf: None,
});

fn session_slot() -> MutexGuard<'static, Option<Session>> {
    SESSION.lock().unwrap_or_else(|e| e.into_inner())
}

fn form_slot() -> MutexGuard<'static, Form> {
    FORM.lock().unwrap_or_else(|e| e.into_inner())
}

fn say(msg: String) {
    if let Ok(mut m) = MESSAGES.lock() {
        m.push(msg);
    }
}

fn cooldown_remaining(last: Option<std::time::Instant>) -> u64 {
    let Some(t) = last else {
        return 0;
    };
    OTP_COOLDOWN_SECS.saturating_sub(t.elapsed().as_secs())
}

fn mark_otp_sent() {
    let mut f = form_slot();
    f.last_otp_sent = Some(std::time::Instant::now());
}

fn http_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(10))
            .timeout_read(std::time::Duration::from_secs(15))
            .timeout_write(std::time::Duration::from_secs(15))
            .build()
    })
}

enum HttpErr {
    Status(u16, String),
    Network(String),
}

impl HttpErr {
    fn message(&self) -> String {
        match self {
            HttpErr::Status(_, msg) | HttpErr::Network(msg) => msg.clone(),
        }
    }
}

fn map_otp_err(e: HttpErr) -> String {
    if matches!(&e, HttpErr::Status(429, _)) {
        mark_otp_sent();
    }
    e.message()
}

fn map_otp_msg(msg: String) -> String {
    if msg.starts_with("Too many requests") {
        mark_otp_sent();
    }
    msg
}

fn server_message(status: u16, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let err_code = ["error_code", "code"]
        .iter()
        .find_map(|k| v.get(*k).and_then(|s| s.as_str()));
    if status == 429 || err_code == Some("over_email_send_rate_limit") {
        return format!(
            "Too many requests. Please wait about {OTP_COOLDOWN_SECS} seconds before trying again."
        );
    }
    let msg = ["msg", "error_description", "message", "error"]
        .iter()
        .find_map(|k| v.get(*k).and_then(|s| s.as_str()))
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            let trimmed = body.trim();
            if trimmed.is_empty() {
                "The online service refused the request.".to_string()
            } else {
                trimmed.chars().take(160).collect()
            }
        });
    match err_code {
        Some(c) if !c.is_empty() => format!("HTTP {status} ({c}): {msg}"),
        _ => format!("HTTP {status}: {msg}"),
    }
}

fn parse_response(resp: ureq::Response) -> Result<Value, HttpErr> {
    let text = resp
        .into_string()
        .map_err(|e| HttpErr::Network(format!("Could not read server reply: {e}")))?;
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|_| HttpErr::Network("The online service sent an unexpected reply.".to_string()))
}

fn map_http_error(e: ureq::Error) -> HttpErr {
    match e {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            HttpErr::Status(code, server_message(code, &body))
        }
        ureq::Error::Transport(t) => {
            HttpErr::Network(format!("Network error ({:?}): {t}", t.kind()))
        }
    }
}

fn post(cfg: &Config, path: &str, bearer: Option<&str>, body: Value) -> Result<Value, HttpErr> {
    let url = format!("{}{}", cfg.project_url, path);
    let mut req = http_agent()
        .post(&url)
        .set("apikey", &cfg.publishable_key)
        .set("Content-Type", "application/json");
    if let Some(token) = bearer {
        req = req.set("Authorization", &format!("Bearer {token}"));
    }
    match req.send_string(&body.to_string()) {
        Ok(resp) => parse_response(resp),
        Err(e) => Err(map_http_error(e)),
    }
}

fn get(cfg: &Config, path: &str, bearer: &str) -> Result<Value, HttpErr> {
    let url = format!("{}{}", cfg.project_url, path);
    let req = http_agent()
        .get(&url)
        .set("apikey", &cfg.publishable_key)
        .set("Authorization", &format!("Bearer {bearer}"));
    match req.call() {
        Ok(resp) => parse_response(resp),
        Err(e) => Err(map_http_error(e)),
    }
}

fn put_json(cfg: &Config, path: &str, bearer: &str, body: Value) -> Result<Value, HttpErr> {
    let url = format!("{}{}", cfg.project_url, path);
    let req = http_agent()
        .put(&url)
        .set("apikey", &cfg.publishable_key)
        .set("Authorization", &format!("Bearer {bearer}"))
        .set("Content-Type", "application/json");
    match req.send_string(&body.to_string()) {
        Ok(resp) => parse_response(resp),
        Err(e) => Err(map_http_error(e)),
    }
}

fn keyring_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|_| "Windows could not open its credential store.".to_string())
}

fn save_refresh(token: &str) -> Result<(), String> {
    keyring_entry()?
        .set_password(token)
        .map_err(|_| "Could not save your sign-in on this PC.".to_string())
}

fn load_refresh() -> Option<String> {
    keyring_entry().ok()?.get_password().ok()
}

fn forget_refresh() {
    if let Ok(entry) = keyring_entry() {
        let _ = entry.delete_credential();
    }
}

/// Builds the signed-in session from the service's reply and loads the username from the profile.
fn establish(cfg: &Config, v: &Value) -> Result<Session, String> {
    let access = v["access_token"]
        .as_str()
        .ok_or("The online service did not return a session.")?
        .to_string();
    let refresh = v["refresh_token"].as_str().unwrap_or_default().to_string();
    let user_id = v["user"]["id"].as_str().unwrap_or_default().to_string();
    let email = v["user"]["email"].as_str().unwrap_or_default().to_string();
    if user_id.is_empty() {
        return Err("The online service did not return a user ID.".to_string());
    }
    let rows = get(cfg, &format!("/rest/v1/profiles?select=username&id=eq.{user_id}"), &access)
        .map_err(|e| format!("Signed in, but could not load your profile: {}", e.message()))?;
    let username = rows
        .get(0)
        .and_then(|r| r["username"].as_str())
        .filter(|s| !s.is_empty())
        .ok_or("Signed in, but your profile row is missing. Check the on_auth_user_created trigger in Supabase.")?
        .to_string();
    if !refresh.is_empty() {
        if let Err(err) = save_refresh(&refresh) {
            say(format!("Signed in, but this PC could not remember you: {err}"));
        }
    }
    Ok(Session { user_id, email, username, access })
}

/// Refreshes the active session token once (serialized by BUSY).
fn refresh_access_once(cfg: &Config) -> Result<String, String> {
    let refresh = load_refresh().ok_or("Your session expired. Please sign in again.")?;
    let v = post(
        cfg,
        "/auth/v1/token?grant_type=refresh_token",
        None,
        json!({ "refresh_token": refresh }),
    )
    .map_err(|e| match e {
        HttpErr::Status(code, msg) if matches!(code, 400 | 401 | 403) => {
            forget_refresh();
            *session_slot() = None;
            format!("Your session expired ({msg}). Please sign in again.")
        }
        other => other.message(),
    })?;
    let s = establish(cfg, &v)?;
    let access = s.access.clone();
    *session_slot() = Some(s);
    Ok(access)
}

/// Performs an authenticated PUT request, transparently refreshing once on HTTP 401.
fn put_authed(cfg: &Config, path: &str, body: Value) -> Result<Value, String> {
    let access = session_slot()
        .as_ref()
        .map(|s| s.access.clone())
        .ok_or("Sign in first to make this change.")?;
    match put_json(cfg, path, &access, body.clone()) {
        Ok(v) => Ok(v),
        Err(HttpErr::Status(401, _)) => {
            let fresh = refresh_access_once(cfg)?;
            put_json(cfg, path, &fresh, body).map_err(|e| e.message())
        }
        Err(e) => Err(e.message()),
    }
}

fn valid_email(e: &str) -> bool {
    e.len() <= 254
        && e.contains('@')
        && e.split('@')
            .nth(1)
            .map(|d| d.contains('.') && !d.starts_with('.') && !d.ends_with('.'))
            .unwrap_or(false)
}

pub(crate) fn valid_username(u: &str) -> bool {
    (3..=20).contains(&u.len()) && u.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn clean_otp(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_whitespace() && *c != '-').collect()
}

fn valid_otp(code: &str) -> bool {
    (6..=10).contains(&code.len()) && code.chars().all(|c| c.is_ascii_digit())
}

enum Job {
    SignUp { email: String, password: String, username: String, display: String },
    SignIn { email: String, password: String },
    VerifySignupOtp { email: String, token: String },
    ResendSignupOtp { email: String },
    SendLoginOtp { email: String },
    VerifyLoginOtp { email: String, token: String },
    SendPasswordReset { email: String },
    VerifyRecoveryOtp { email: String, token: String },
    UpdatePassword { new_password: String },
    RequestEmailChange { new_email: String },
    VerifyEmailChange { email: String, token: String },
    Restore,
    SignOut,
}

fn sign_up(email: &str, password: &str, username: &str, display: &str) -> Result<String, String> {
    let cfg = load_config()?;
    let v = post(
        &cfg,
        "/auth/v1/signup",
        None,
        json!({
            "email": email,
            "password": password,
            "data": { "username": username, "display_name": display }
        }),
    )
    .map_err(map_otp_err)?;
    if v.get("access_token").is_some() {
        let s = establish(&cfg, &v)?;
        let msg = format!("Account created. Signed in as @{}.", s.username);
        *session_slot() = Some(s);
        return Ok(msg);
    }
    let already_exists = v["user"]["identities"]
        .as_array()
        .map(|a| a.is_empty())
        .unwrap_or(false);
    if already_exists {
        return Err(
            "That email may already be registered. Try Sign in, or use 'Verify signup code' if it is unconfirmed."
                .to_string(),
        );
    }
    {
        let mut f = form_slot();
        f.view = AuthView::VerifySignup;
        f.pending_email = email.to_string();
        f.otp_code.clear();
        f.last_otp_sent = Some(std::time::Instant::now());
    }
    Ok("Account created. Enter the verification code from your email.".to_string())
}

fn sign_in(email: &str, password: &str) -> Result<String, String> {
    let cfg = load_config()?;
    let v = match post(
        &cfg,
        "/auth/v1/token?grant_type=password",
        None,
        json!({ "email": email, "password": password }),
    ) {
        Ok(v) => v,
        Err(e) => {
            let msg = e.message();
            if msg.contains("email_not_confirmed") || msg.to_lowercase().contains("email not confirmed") {
                let mut f = form_slot();
                f.view = AuthView::VerifySignup;
                f.pending_email = email.to_string();
                f.otp_code.clear();
                drop(f);
                return Err(
                    "Your email is not confirmed yet. Enter the verification code or click Resend code.".to_string(),
                );
            }
            return Err(msg);
        }
    };
    let s = establish(&cfg, &v)?;
    let msg = format!("Signed in as @{}.", s.username);
    *session_slot() = Some(s);
    Ok(msg)
}

fn verify_signup_otp(email: &str, token: &str) -> Result<String, String> {
    let cfg = load_config()?;
    let v = post(
        &cfg,
        "/auth/v1/verify",
        None,
        json!({ "type": "signup", "email": email, "token": token }),
    )
    .map_err(|e| e.message())?;
    let s = establish(&cfg, &v)?;
    {
        let mut f = form_slot();
        f.view = AuthView::Auth;
        f.otp_code.clear();
        f.pending_email.clear();
    }
    let msg = format!("Email verified. Signed in as @{}.", s.username);
    *session_slot() = Some(s);
    Ok(msg)
}

fn resend_signup_otp(email: &str) -> Result<String, String> {
    let cfg = load_config()?;
    post(
        &cfg,
        "/auth/v1/resend",
        None,
        json!({ "type": "signup", "email": email }),
    )
    .map_err(map_otp_err)?;
    mark_otp_sent();
    Ok("Verification code sent. Check your inbox and spam folder.".to_string())
}

fn send_login_otp(email: &str) -> Result<String, String> {
    let cfg = load_config()?;
    // create_user: false prevents accidentally creating accounts without a username.
    post(
        &cfg,
        "/auth/v1/otp",
        None,
        json!({ "email": email, "create_user": false }),
    )
    .map_err(map_otp_err)?;
    {
        let mut f = form_slot();
        f.view = AuthView::LoginOtpVerify;
        f.pending_email = email.to_string();
        f.otp_code.clear();
        f.last_otp_sent = Some(std::time::Instant::now());
    }
    Ok("Sign-in code sent. Check your inbox and spam folder.".to_string())
}

fn verify_login_otp(email: &str, token: &str) -> Result<String, String> {
    let cfg = load_config()?;
    let v = post(
        &cfg,
        "/auth/v1/verify",
        None,
        json!({ "type": "email", "email": email, "token": token }),
    )
    .map_err(|e| e.message())?;
    let s = establish(&cfg, &v)?;
    {
        let mut f = form_slot();
        f.view = AuthView::Auth;
        f.otp_code.clear();
        f.pending_email.clear();
    }
    let msg = format!("Signed in as @{}.", s.username);
    *session_slot() = Some(s);
    Ok(msg)
}

fn send_password_reset(email: &str) -> Result<String, String> {
    let cfg = load_config()?;
    post(&cfg, "/auth/v1/recover", None, json!({ "email": email }))
        .map_err(map_otp_err)?;
    {
        let mut f = form_slot();
        f.view = AuthView::ResetVerify;
        f.pending_email = email.to_string();
        f.otp_code.clear();
        f.last_otp_sent = Some(std::time::Instant::now());
    }
    Ok("If that account exists, a recovery code has been sent.".to_string())
}

fn verify_recovery_otp(email: &str, token: &str) -> Result<String, String> {
    let cfg = load_config()?;
    let v = post(
        &cfg,
        "/auth/v1/verify",
        None,
        json!({ "type": "recovery", "email": email, "token": token }),
    )
    .map_err(|e| e.message())?;
    let s = establish(&cfg, &v)?;
    {
        let mut f = form_slot();
        f.view = AuthView::Auth;
        f.otp_code.clear();
        f.pending_email.clear();
        f.force_new_password = true;
        f.new_password.clear();
        f.new_password_confirm.clear();
    }
    *session_slot() = Some(s);
    Ok("Code verified. Choose your new password below.".to_string())
}

fn update_password(new_password: &str) -> Result<String, String> {
    if new_password.chars().count() < 12 {
        return Err("Use a password of at least 12 characters.".to_string());
    }
    let cfg = load_config()?;
    match put_authed(&cfg, "/auth/v1/user", json!({ "password": new_password })) {
        Ok(_) => {
            let mut f = form_slot();
            f.force_new_password = false;
            f.new_password.clear();
            f.new_password_confirm.clear();
            Ok("Password updated.".to_string())
        }
        Err(msg) if msg.contains("reauthentication_needed") => Err(
            "Recent sign-in required to change your password. Sign out, sign back in, and try again."
                .to_string(),
        ),
        Err(msg) => Err(msg),
    }
}

fn request_email_change(new_email: &str) -> Result<String, String> {
    let current_email = session_slot()
        .as_ref()
        .map(|s| s.email.clone())
        .ok_or("Sign in first before changing your email.")?;
    let cfg = load_config()?;
    put_authed(&cfg, "/auth/v1/user", json!({ "email": new_email })).map_err(map_otp_msg)?;
    {
        let mut f = form_slot();
        f.email_change_active = true;
        f.old_email_snapshot = current_email;
        f.new_email = new_email.to_string();
        f.confirm_new_inbox = false;
        f.email_change_code.clear();
        f.last_otp_sent = Some(std::time::Instant::now());
    }
    Ok("Code(s) sent. With Secure email change enabled, check both your old and new inbox.".to_string())
}

fn verify_email_change(email: &str, token: &str) -> Result<String, String> {
    let cfg = load_config()?;
    let v = post(
        &cfg,
        "/auth/v1/verify",
        None,
        json!({ "type": "email_change", "email": email, "token": token }),
    )
    .map_err(|e| e.message())?;
    if v.get("access_token").is_none() {
        let mut f = form_slot();
        f.email_change_code.clear();
        f.confirm_new_inbox = !f.confirm_new_inbox;
        let next_addr = if f.confirm_new_inbox {
            f.new_email.clone()
        } else {
            f.old_email_snapshot.clone()
        };
        drop(f);
        return Ok(format!(
            "First email confirmed. Now enter the code sent to {next_addr}."
        ));
    }
    let s = establish(&cfg, &v)?;
    let msg = format!("Email updated to {}.", s.email);
    *session_slot() = Some(s);
    {
        let mut f = form_slot();
        f.email_change_active = false;
        f.email_change_code.clear();
        f.new_email.clear();
        f.old_email_snapshot.clear();
        f.confirm_new_inbox = false;
    }
    Ok(msg)
}

fn restore() -> Result<String, String> {
    let Some(refresh) = load_refresh() else {
        return Ok(String::new());
    };
    let cfg = load_config()?;
    let v = match post(
        &cfg,
        "/auth/v1/token?grant_type=refresh_token",
        None,
        json!({ "refresh_token": refresh }),
    ) {
        Ok(v) => v,
        Err(HttpErr::Status(code, _)) if matches!(code, 400 | 401 | 403) => {
            forget_refresh();
            return Ok("Your saved sign-in has expired. Please sign in again.".to_string());
        }
        Err(e) => {
            return Err(format!(
                "Could not restore your saved sign-in ({}). It is still saved on this PC.",
                e.message()
            ));
        }
    };
    let s = establish(&cfg, &v)?;
    let msg = format!("Signed in as @{}.", s.username);
    *session_slot() = Some(s);
    Ok(msg)
}

fn sign_out() -> Result<String, String> {
    let access = session_slot().as_ref().map(|s| s.access.clone());
    if let (Some(token), Ok(cfg)) = (access, load_config()) {
        let _ = post(&cfg, "/auth/v1/logout", Some(token.as_str()), json!({}));
    }
    forget_refresh();
    *session_slot() = None;
    {
        let mut f = form_slot();
        f.password.clear();
        f.view = AuthView::Auth;
        f.pending_email.clear();
        f.otp_code.clear();
        f.force_new_password = false;
        f.new_password.clear();
        f.new_password_confirm.clear();
        f.email_change_active = false;
        f.email_change_code.clear();
        f.new_email.clear();
        f.old_email_snapshot.clear();
        f.confirm_new_inbox = false;
    }
    Ok("Signed out on this PC.".to_string())
}

/// Runs one account step on a background thread. Only one step runs at a time.
fn run(ctx: &egui::Context, job: Job) {
    if BUSY.swap(true, Relaxed) {
        say("Please wait for the current step to finish.".to_string());
        ctx.request_repaint();
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = match job {
            Job::SignUp { email, password, username, display } => sign_up(&email, &password, &username, &display),
            Job::SignIn { email, password } => sign_in(&email, &password),
            Job::VerifySignupOtp { email, token } => verify_signup_otp(&email, &token),
            Job::ResendSignupOtp { email } => resend_signup_otp(&email),
            Job::SendLoginOtp { email } => send_login_otp(&email),
            Job::VerifyLoginOtp { email, token } => verify_login_otp(&email, &token),
            Job::SendPasswordReset { email } => send_password_reset(&email),
            Job::VerifyRecoveryOtp { email, token } => verify_recovery_otp(&email, &token),
            Job::UpdatePassword { new_password } => update_password(&new_password),
            Job::RequestEmailChange { new_email } => request_email_change(&new_email),
            Job::VerifyEmailChange { email, token } => verify_email_change(&email, &token),
            Job::Restore => restore(),
            Job::SignOut => sign_out(),
        };
        match result {
            Ok(msg) if !msg.is_empty() => say(msg),
            Ok(_) => {}
            Err(e) => say(e),
        }
        BUSY.store(false, Relaxed);
        ctx.request_repaint();
    });
}

fn check_cooldown_ok(ctx: &egui::Context) -> bool {
    let left = cooldown_remaining(form_slot().last_otp_sent);
    if left > 0 {
        say(format!("Please wait {left}s before requesting another code."));
        ctx.request_repaint();
        return false;
    }
    true
}

/// Checks the sign-in / sign-up form before any network call.
fn submit(ctx: &egui::Context, email: String, password: String, username: String, display: String, create: bool) {
    let problem = if !valid_email(&email) {
        Some("Enter a valid email address.".to_string())
    } else if create && password.chars().count() < 12 {
        Some("Use a password of at least 12 characters.".to_string())
    } else if create && !valid_username(&username) {
        Some("Usernames are 3 to 20 lowercase letters, numbers or underscores.".to_string())
    } else if !create && password.is_empty() {
        Some("Enter your password.".to_string())
    } else {
        None
    };
    if let Some(p) = problem {
        say(p);
        ctx.request_repaint();
        return;
    }
    if create {
        if !check_cooldown_ok(ctx) {
            return;
        }
        run(ctx, Job::SignUp { email, password, username, display });
    } else {
        run(ctx, Job::SignIn { email, password });
    }
}

fn submit_email_job(ctx: &egui::Context, email: String, job_kind: &str) {
    if !valid_email(&email) {
        say("Enter a valid email address.".to_string());
        ctx.request_repaint();
        return;
    }
    if !check_cooldown_ok(ctx) {
        return;
    }
    let job = match job_kind {
        "resend_signup" => Job::ResendSignupOtp { email },
        "login_otp" => Job::SendLoginOtp { email },
        "reset" => Job::SendPasswordReset { email },
        "email_change" => Job::RequestEmailChange { new_email: email },
        _ => return,
    };
    run(ctx, job);
}

fn submit_otp_job(ctx: &egui::Context, email: String, raw_code: String, job_kind: &str) {
    let token = clean_otp(&raw_code);
    if !valid_email(&email) {
        say("Enter a valid email address.".to_string());
        ctx.request_repaint();
        return;
    }
    if !valid_otp(&token) {
        say("Enter the numeric verification code from your email (6 to 10 digits).".to_string());
        ctx.request_repaint();
        return;
    }
    let job = match job_kind {
        "verify_signup" => Job::VerifySignupOtp { email, token },
        "verify_login" => Job::VerifyLoginOtp { email, token },
        "verify_recovery" => Job::VerifyRecoveryOtp { email, token },
        "verify_email_change" => Job::VerifyEmailChange { email, token },
        _ => return,
    };
    run(ctx, job);
}

fn submit_password_change(ctx: &egui::Context, new_password: String, confirm: String) {
    if new_password.chars().count() < 12 {
        say("Use a password of at least 12 characters.".to_string());
        ctx.request_repaint();
        return;
    }
    if new_password != confirm {
        say("The two passwords do not match.".to_string());
        ctx.request_repaint();
        return;
    }
    run(ctx, Job::UpdatePassword { new_password });
}

enum UiAction {
    SignOut,
    SignIn { email: String, password: String },
    SignUp { email: String, password: String, username: String, display: String },
    VerifySignupOtp { email: String, code: String },
    ResendSignupOtp { email: String },
    SendLoginOtp { email: String },
    VerifyLoginOtp { email: String, code: String },
    SendPasswordReset { email: String },
    VerifyRecoveryOtp { email: String, code: String },
    UpdatePassword { new_password: String, confirm: String },
    RequestEmailChange { current_email: String, new_email: String },
    VerifyEmailChange { email: String, code: String },
}

/// At startup, signs in again if a saved sign-in exists and the online settings are present.
pub(crate) fn start(ctx: egui::Context) {
    if config_path().exists() && load_refresh().is_some() {
        run(&ctx, Job::Restore);
    }
}

impl App {
    /// Drains queued messages from background online tasks into app toasts.
    /// You can also call this once per frame in App::update() for global visibility.
    pub(crate) fn poll_online_messages(&mut self) {
        let pending: Vec<String> = MESSAGES.lock().map(|mut m| std::mem::take(&mut *m)).unwrap_or_default();
        for m in pending {
            self.toast(m);
        }
    }

    /// The Account card (with OTP sign-in, password reset, security panel) and "This PC" nickname card.
    pub(crate) fn page_account(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let ctx = ui.ctx().clone();
        self.poll_online_messages();
        let session: Option<Session> = session_slot().clone();
        let busy = BUSY.load(Relaxed);

        let cooldown = {
            let f = form_slot();
            cooldown_remaining(f.last_otp_sent)
        };
        if cooldown > 0 {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }

        let resend_label = if cooldown > 0 {
            format!("Resend ({cooldown}s)")
        } else {
            "Resend code".to_string()
        };

        // Deferred action so FORM mutex is always dropped before calling run()/say().
        let mut action: Option<UiAction> = None;

        card(ui, &th, |ui| {
            ui.horizontal(|ui| {
                section_title(ui, &th, "Account");
                if busy {
                    ui.add_space(6.0);
                    ui.spinner();
                    ui.label(RichText::new("Working...").small().color(th.muted));
                }
            });
            ui.label(
                RichText::new("Your password is checked by the online service and never stored on this PC.")
                    .small()
                    .color(th.muted),
            );
            ui.add_space(6.0);

            match &session {
                Some(s) => {
                    ui.label(RichText::new(format!("Signed in as @{}", s.username)).strong().color(th.text));
                    ui.label(RichText::new(&s.email).small().color(th.muted));
                    ui.add_space(6.0);
                    if ui.add_enabled(!busy, egui::Button::new("Sign out")).clicked() {
                        action = Some(UiAction::SignOut);
                    }

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(4.0);

                    let mut guard = form_slot();
                    let f = &mut *guard;

                    if f.force_new_password {
                        ui.label(RichText::new("Set a new password").strong().color(th.text));
                        ui.label(
                            RichText::new("Your recovery code was verified. Choose a new password (12+ characters).")
                                .small()
                                .color(th.muted),
                        );
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut f.new_password)
                                .password(!f.show_new_password)
                                .hint_text("New password (12+ characters)")
                                .desired_width(300.0),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut f.new_password_confirm)
                                .password(!f.show_new_password)
                                .hint_text("Confirm new password")
                                .desired_width(300.0),
                        );
                        ui.checkbox(&mut f.show_new_password, "Show password");
                        ui.horizontal(|ui| {
                            if ui.add_enabled(!busy, egui::Button::new("Save new password")).clicked() {
                                let pw = f.new_password.clone();
                                let confirm = f.new_password_confirm.clone();
                                f.new_password.clear();
                                f.new_password_confirm.clear();
                                action = Some(UiAction::UpdatePassword { new_password: pw, confirm });
                            }
                            if ui.add_enabled(!busy, egui::Button::new("Skip for now")).clicked() {
                                f.force_new_password = false;
                                f.new_password.clear();
                                f.new_password_confirm.clear();
                            }
                        });
                    } else {
                        egui::CollapsingHeader::new("Account security (password & email)")
                            .default_open(f.email_change_active)
                            .show(ui, |ui| {
                                ui.add_space(4.0);
                                ui.label(RichText::new("Change password").strong().color(th.text));
                                ui.add(
                                    egui::TextEdit::singleline(&mut f.new_password)
                                        .password(!f.show_new_password)
                                        .hint_text("New password (12+ characters)")
                                        .desired_width(300.0),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut f.new_password_confirm)
                                        .password(!f.show_new_password)
                                        .hint_text("Confirm new password")
                                        .desired_width(300.0),
                                );
                                ui.checkbox(&mut f.show_new_password, "Show password");
                                if ui.add_enabled(!busy, egui::Button::new("Update password")).clicked() {
                                    let pw = f.new_password.clone();
                                    let confirm = f.new_password_confirm.clone();
                                    f.new_password.clear();
                                    f.new_password_confirm.clear();
                                    action = Some(UiAction::UpdatePassword { new_password: pw, confirm });
                                }

                                ui.add_space(8.0);
                                ui.separator();
                                ui.add_space(6.0);
                                ui.label(RichText::new("Change email address").strong().color(th.text));

                                if f.email_change_active {
                                    let old_email = if f.old_email_snapshot.is_empty() {
                                        s.email.clone()
                                    } else {
                                        f.old_email_snapshot.clone()
                                    };
                                    let new_email_disp = f.new_email.clone();
                                    ui.label(
                                        RichText::new("Pick the inbox whose code you are entering (both if Secure email change is on).")
                                            .small()
                                            .color(th.muted),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        if chip(ui, &th, &format!("Old: {old_email}"), !f.confirm_new_inbox) {
                                            f.confirm_new_inbox = false;
                                        }
                                        if chip(ui, &th, &format!("New: {new_email_disp}"), f.confirm_new_inbox) {
                                            f.confirm_new_inbox = true;
                                        }
                                    });
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut f.email_change_code)
                                            .hint_text("Verification code from email")
                                            .char_limit(12)
                                            .desired_width(220.0),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.add_enabled(!busy, egui::Button::new("Verify email change")).clicked() {
                                            let target = if f.confirm_new_inbox {
                                                new_email_disp.clone()
                                            } else {
                                                old_email.clone()
                                            };
                                            action = Some(UiAction::VerifyEmailChange {
                                                email: target,
                                                code: f.email_change_code.clone(),
                                            });
                                        }
                                        if ui.add_enabled(!busy && cooldown == 0, egui::Button::new(&resend_label)).clicked() {
                                            action = Some(UiAction::RequestEmailChange {
                                                current_email: s.email.clone(),
                                                new_email: new_email_disp,
                                            });
                                        }
                                        if ui.add_enabled(!busy, egui::Button::new("Cancel")).clicked() {
                                            f.email_change_active = false;
                                            f.email_change_code.clear();
                                            f.confirm_new_inbox = false;
                                        }
                                    });
                                } else {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut f.new_email)
                                            .hint_text("New email address")
                                            .desired_width(300.0),
                                    );
                                    let send_label = if cooldown > 0 {
                                        format!("Send change code ({cooldown}s)")
                                    } else {
                                        "Send change code".to_string()
                                    };
                                    if ui.add_enabled(!busy && cooldown == 0, egui::Button::new(send_label)).clicked() {
                                        action = Some(UiAction::RequestEmailChange {
                                            current_email: s.email.clone(),
                                            new_email: f.new_email.trim().to_string(),
                                        });
                                    }
                                }
                            });
                    }
                }
                None => {
                    let mut guard = form_slot();
                    let f = &mut *guard;

                    match f.view {
                        AuthView::Auth => {
                            ui.horizontal(|ui| {
                                if chip(ui, &th, "Sign in", !f.create) {
                                    f.create = false;
                                }
                                if chip(ui, &th, "Create account", f.create) {
                                    f.create = true;
                                }
                            });
                            ui.add_space(4.0);
                            ui.add(egui::TextEdit::singleline(&mut f.email).hint_text("Email").desired_width(300.0));
                            ui.add(
                                egui::TextEdit::singleline(&mut f.password)
                                    .password(!f.show_password)
                                    .hint_text("Password (at least 12 characters when creating)")
                                    .desired_width(300.0),
                            );
                            if f.create {
                                ui.add(
                                    egui::TextEdit::singleline(&mut f.username)
                                        .hint_text("Username: 3 to 20 lowercase letters, numbers or _")
                                        .char_limit(20)
                                        .desired_width(300.0),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut f.display)
                                        .hint_text("Display name (optional)")
                                        .char_limit(40)
                                        .desired_width(300.0),
                                );
                            }
                            ui.checkbox(&mut f.show_password, "Show password");
                            ui.add_space(2.0);
                            let submit_label = if f.create { "Create account" } else { "Sign in" };
                            if ui.add_enabled(!busy, egui::Button::new(submit_label)).clicked() {
                                let email = f.email.trim().to_string();
                                let password = f.password.clone();
                                let username = f.username.trim().to_lowercase();
                                let display = f.display.trim().to_string();
                                let create = f.create;
                                f.password.clear();
                                action = Some(if create {
                                    UiAction::SignUp { email, password, username, display }
                                } else {
                                    UiAction::SignIn { email, password }
                                });
                            }
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if !f.create {
                                    if ui.small_button("Sign in with email code").clicked() {
                                        f.pending_email = f.email.trim().to_string();
                                        f.otp_code.clear();
                                        f.view = AuthView::LoginOtpSend;
                                    }
                                    if ui.small_button("Forgot password?").clicked() {
                                        f.pending_email = f.email.trim().to_string();
                                        f.otp_code.clear();
                                        f.view = AuthView::ResetSend;
                                    }
                                }
                                if ui.small_button("Verify signup code").clicked() {
                                    f.pending_email = f.email.trim().to_string();
                                    f.otp_code.clear();
                                    f.view = AuthView::VerifySignup;
                                }
                            });
                        }
                        AuthView::VerifySignup => {
                            ui.label(RichText::new("Verify your email").strong().color(th.text));
                            ui.label(
                                RichText::new("Enter the code sent to your email address to activate your account.")
                                    .small()
                                    .color(th.muted),
                            );
                            ui.add_space(4.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut f.pending_email)
                                    .hint_text("Email")
                                    .desired_width(300.0),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut f.otp_code)
                                    .hint_text("Verification code from email")
                                    .char_limit(12)
                                    .desired_width(220.0),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.add_enabled(!busy, egui::Button::new("Verify code")).clicked() {
                                    action = Some(UiAction::VerifySignupOtp {
                                        email: f.pending_email.trim().to_string(),
                                        code: f.otp_code.clone(),
                                    });
                                }
                                if ui.add_enabled(!busy && cooldown == 0, egui::Button::new(&resend_label)).clicked() {
                                    action = Some(UiAction::ResendSignupOtp {
                                        email: f.pending_email.trim().to_string(),
                                    });
                                }
                                if ui.add_enabled(!busy, egui::Button::new("Back")).clicked() {
                                    f.view = AuthView::Auth;
                                    f.otp_code.clear();
                                }
                            });
                        }
                        AuthView::LoginOtpSend => {
                            ui.label(RichText::new("Sign in with email code").strong().color(th.text));
                            ui.label(
                                RichText::new("We will email a one-time code to your existing account.")
                                    .small()
                                    .color(th.muted),
                            );
                            ui.add_space(4.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut f.pending_email)
                                    .hint_text("Email")
                                    .desired_width(300.0),
                            );
                            ui.add_space(4.0);
                            let send_label = if cooldown > 0 {
                                format!("Send sign-in code ({cooldown}s)")
                            } else {
                                "Send sign-in code".to_string()
                            };
                            ui.horizontal_wrapped(|ui| {
                                if ui.add_enabled(!busy && cooldown == 0, egui::Button::new(send_label)).clicked() {
                                    action = Some(UiAction::SendLoginOtp {
                                        email: f.pending_email.trim().to_string(),
                                    });
                                }
                                if ui.add_enabled(!busy, egui::Button::new("I have a code")).clicked() {
                                    f.otp_code.clear();
                                    f.view = AuthView::LoginOtpVerify;
                                }
                                if ui.add_enabled(!busy, egui::Button::new("Back")).clicked() {
                                    f.view = AuthView::Auth;
                                }
                            });
                        }
                        AuthView::LoginOtpVerify => {
                            ui.label(RichText::new("Enter sign-in code").strong().color(th.text));
                            ui.add_space(4.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut f.pending_email)
                                    .hint_text("Email")
                                    .desired_width(300.0),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut f.otp_code)
                                    .hint_text("One-time code from email")
                                    .char_limit(12)
                                    .desired_width(220.0),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.add_enabled(!busy, egui::Button::new("Sign in with code")).clicked() {
                                    action = Some(UiAction::VerifyLoginOtp {
                                        email: f.pending_email.trim().to_string(),
                                        code: f.otp_code.clone(),
                                    });
                                }
                                if ui.add_enabled(!busy && cooldown == 0, egui::Button::new(&resend_label)).clicked() {
                                    action = Some(UiAction::SendLoginOtp {
                                        email: f.pending_email.trim().to_string(),
                                    });
                                }
                                if ui.add_enabled(!busy, egui::Button::new("Back")).clicked() {
                                    f.view = AuthView::Auth;
                                    f.otp_code.clear();
                                }
                            });
                        }
                        AuthView::ResetSend => {
                            ui.label(RichText::new("Reset your password").strong().color(th.text));
                            ui.label(
                                RichText::new("Enter your account email and we will send a recovery code.")
                                    .small()
                                    .color(th.muted),
                            );
                            ui.add_space(4.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut f.pending_email)
                                    .hint_text("Email")
                                    .desired_width(300.0),
                            );
                            ui.add_space(4.0);
                            let send_label = if cooldown > 0 {
                                format!("Send recovery code ({cooldown}s)")
                            } else {
                                "Send recovery code".to_string()
                            };
                            ui.horizontal_wrapped(|ui| {
                                if ui.add_enabled(!busy && cooldown == 0, egui::Button::new(send_label)).clicked() {
                                    action = Some(UiAction::SendPasswordReset {
                                        email: f.pending_email.trim().to_string(),
                                    });
                                }
                                if ui.add_enabled(!busy, egui::Button::new("I have a code")).clicked() {
                                    f.otp_code.clear();
                                    f.view = AuthView::ResetVerify;
                                }
                                if ui.add_enabled(!busy, egui::Button::new("Back")).clicked() {
                                    f.view = AuthView::Auth;
                                }
                            });
                        }
                        AuthView::ResetVerify => {
                            ui.label(RichText::new("Enter recovery code").strong().color(th.text));
                            ui.add_space(4.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut f.pending_email)
                                    .hint_text("Email")
                                    .desired_width(300.0),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut f.otp_code)
                                    .hint_text("Recovery code from email")
                                    .char_limit(12)
                                    .desired_width(220.0),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.add_enabled(!busy, egui::Button::new("Verify recovery code")).clicked() {
                                    action = Some(UiAction::VerifyRecoveryOtp {
                                        email: f.pending_email.trim().to_string(),
                                        code: f.otp_code.clone(),
                                    });
                                }
                                if ui.add_enabled(!busy && cooldown == 0, egui::Button::new(&resend_label)).clicked() {
                                    action = Some(UiAction::SendPasswordReset {
                                        email: f.pending_email.trim().to_string(),
                                    });
                                }
                                if ui.add_enabled(!busy, egui::Button::new("Back")).clicked() {
                                    f.view = AuthView::Auth;
                                    f.otp_code.clear();
                                }
                            });
                        }
                    }
                }
            }
        });

        // Execute deferred action with zero locks held.
        if let Some(act) = action {
            match act {
                UiAction::SignOut => run(&ctx, Job::SignOut),
                UiAction::SignIn { email, password } => {
                    submit(&ctx, email, password, String::new(), String::new(), false);
                }
                UiAction::SignUp { email, password, username, display } => {
                    submit(&ctx, email, password, username, display, true);
                }
                UiAction::VerifySignupOtp { email, code } => {
                    submit_otp_job(&ctx, email, code, "verify_signup");
                }
                UiAction::ResendSignupOtp { email } => {
                    submit_email_job(&ctx, email, "resend_signup");
                }
                UiAction::SendLoginOtp { email } => {
                    submit_email_job(&ctx, email, "login_otp");
                }
                UiAction::VerifyLoginOtp { email, code } => {
                    submit_otp_job(&ctx, email, code, "verify_login");
                }
                UiAction::SendPasswordReset { email } => {
                    submit_email_job(&ctx, email, "reset");
                }
                UiAction::VerifyRecoveryOtp { email, code } => {
                    submit_otp_job(&ctx, email, code, "verify_recovery");
                }
                UiAction::UpdatePassword { new_password, confirm } => {
                    submit_password_change(&ctx, new_password, confirm);
                }
                UiAction::RequestEmailChange { current_email, new_email } => {
                    if new_email.eq_ignore_ascii_case(&current_email) {
                        say("That is already your current email address.".to_string());
                        ctx.request_repaint();
                    } else {
                        submit_email_job(&ctx, new_email, "email_change");
                    }
                }
                UiAction::VerifyEmailChange { email, code } => {
                    submit_otp_job(&ctx, email, code, "verify_email_change");
                }
            }
        }

        ui.add_space(12.0);
        let mut nick_buf = {
            let mut f = form_slot();
            if f.nick_buf.is_none() {
                let initial = self
                    .db
                    .get_setting("device_nickname")
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| DEFAULT_NICK.to_string());
                f.nick_buf = Some(initial);
            }
            f.nick_buf.clone().unwrap_or_default()
        };
        let mut nick_changed = false;
        let mut save_nick = false;
        card(ui, &th, |ui| {
            section_title(ui, &th, "This PC");
            ui.label(
                RichText::new("Friends see this nickname, never your computer name.")
                    .small()
                    .color(th.muted),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut nick_buf)
                            .char_limit(32)
                            .desired_width(240.0)
                            .hint_text("Nickname"),
                    )
                    .changed()
                {
                    nick_changed = true;
                }
                if ui.button("Save nickname").clicked() {
                    save_nick = true;
                }
            });
        });
        if nick_changed {
            let mut f = form_slot();
            f.nick_buf = Some(nick_buf.clone());
        }
        if save_nick {
            let clean = nick_buf.trim().to_string();
            if clean.is_empty() {
                self.toast("A nickname cannot be empty.");
            } else {
                let _ = self.db.set_setting("device_nickname", &clean);
                let mut f = form_slot();
                f.nick_buf = Some(clean);
                drop(f);
                self.toast("Nickname saved.");
            }
        }
    }
}

// ------------------------------------------------------------ phase 3: authed REST/RPC layer

static REFRESH_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn is_signed_in() -> bool {
    session_slot().is_some()
}

pub(crate) fn signed_in_user_id() -> Option<String> {
    session_slot().as_ref().map(|s| s.user_id.clone())
}

pub(crate) fn notify(msg: impl Into<String>) {
    say(msg.into());
}

fn do_http_raw(
    cfg: &Config,
    method: &str,
    path: &str,
    bearer: &str,
    body: Option<&Value>,
    prefer: Option<&str>,
) -> Result<Value, HttpErr> {
    let url = format!("{}{}", cfg.project_url, path);
    let mut req = http_agent()
        .request(method, &url)
        .set("apikey", &cfg.publishable_key)
        .set("Authorization", &format!("Bearer {bearer}"));
    if let Some(p) = prefer {
        req = req.set("Prefer", p);
    }
    let result = match body {
        Some(v) => req.set("Content-Type", "application/json").send_string(&v.to_string()),
        None => req.call(),
    };
    match result {
        Ok(resp) => parse_response(resp),
        Err(e) => Err(map_http_error(e)),
    }
}

/// Authenticated request with single-flight token refresh on HTTP 401.
fn authed_request(
    method: &str,
    path: &str,
    body: Option<Value>,
    prefer: Option<&str>,
) -> Result<Value, String> {
    let cfg = load_config()?;
    let old_access = session_slot()
        .as_ref()
        .map(|s| s.access.clone())
        .ok_or("Sign in first.")?;
    match do_http_raw(&cfg, method, path, &old_access, body.as_ref(), prefer) {
        Ok(v) => Ok(v),
        Err(HttpErr::Status(401, _)) => {
            let fresh = {
                let _guard = REFRESH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let cur = session_slot().as_ref().map(|s| s.access.clone());
                if let Some(a) = cur {
                    if a != old_access {
                        a
                    } else {
                        refresh_access_once(&cfg)?
                    }
                } else {
                    return Err("Your session expired. Please sign in again.".to_string());
                }
            };
            do_http_raw(&cfg, method, path, &fresh, body.as_ref(), prefer).map_err(|e| e.message())
        }
        Err(e) => Err(e.message()),
    }
}

pub(crate) fn rpc(name: &str, body: Value) -> Result<Value, String> {
    authed_request("POST", &format!("/rest/v1/rpc/{name}"), Some(body), None)
}

pub(crate) fn rest_get(path: &str) -> Result<Value, String> {
    authed_request("GET", path, None, None)
}

pub(crate) fn rest_post(path: &str, body: Value, prefer: Option<&str>) -> Result<Value, String> {
    authed_request("POST", path, Some(body), prefer)
}

pub(crate) fn rest_patch(path: &str, body: Value) -> Result<Value, String> {
    authed_request("PATCH", path, Some(body), Some("return=minimal"))
}

pub(crate) fn rest_delete(path: &str) -> Result<(), String> {
    authed_request("DELETE", path, None, Some("return=minimal")).map(|_| ())
}

/// Fast best-effort offline presence push for app exit (capped at ~1.5s timeout).
pub(crate) fn send_offline_http(client_key: &str, dev_name: &str) {
    let Some(access) = session_slot().as_ref().map(|s| s.access.clone()) else {
        return;
    };
    let Ok(cfg) = load_config() else {
        return;
    };
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_millis(1200))
        .timeout_read(std::time::Duration::from_millis(1500))
        .timeout_write(std::time::Duration::from_millis(1500))
        .build();
    let url = format!("{}/rest/v1/rpc/upsert_presence", cfg.project_url);
    let body = json!({
        "p_client_key": client_key,
        "p_device_name": dev_name,
        "p_state": "offline"
    });
    let _ = agent
        .post(&url)
        .set("apikey", &cfg.publishable_key)
        .set("Authorization", &format!("Bearer {access}"))
        .set("Content-Type", "application/json")
        .send_string(&body.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn json_escapes_quotes_backslashes_and_controls() {
        assert_eq!(json_str("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
        assert_eq!(json_str("\u{1}"), "\"\\u0001\"");
    }

    #[test]
    fn payload_has_schema_one_and_seven_days() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let p = payload_v1(&db);
        assert!(p.contains("\"schema\": 1"));
        assert_eq!(p.matches("\"day\"").count(), 7);
    }

    #[test]
    fn device_name_defaults_to_my_pc_and_uses_the_nickname() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        assert_eq!(device_name(&db), "My PC");
        db.set_setting("device_nickname", "  Gaming rig  ").unwrap();
        assert_eq!(device_name(&db), "Gaming rig");
    }

    #[test]
    fn config_accepts_a_byte_order_mark_and_trims_the_values() {
        let text = "\u{feff}{\"project_url\": \"https://x.supabase.co/\", \"publishable_key\": \" sb_publishable_abc \"}";
        let c = parse_config(text).unwrap();
        assert_eq!(c.project_url, "https://x.supabase.co");
        assert_eq!(c.publishable_key, "sb_publishable_abc");
    }

    #[test]
    fn usernames_and_emails_are_checked() {
        assert!(valid_username("alpha_1"));
        assert!(!valid_username("Al"));
        assert!(!valid_username("has space"));
        assert!(!valid_username("UPPER"));
        assert!(valid_email("a@b.co"));
        assert!(!valid_email("no-at-sign"));
        assert!(!valid_email("a@b."));
    }
}
