//! Klien REST Discord API v10 sinkron (Fase 8 P2).
//!
//! Perilaku acuan `Http.cpp` plugin C++ Farhan: target `/api/v10` +
//! path, auth `Bot <token>` / `Bearer <token>` / tanpa auth (rute
//! webhook-token), `User-Agent: DiscordBot (...)`,
//! `X-Audit-Log-Reason` percent-encoded, validasi path/header/token
//! sebelum kirim, cap body JSON 2 MiB dan multipart 25 MiB,
//! rate-limit per bucket (hash `X-RateLimit-Bucket` + major parameter
//! channel/guild/webhook, Bearer terpisah dari Bot), preemptive
//! `Remaining: 0` + `Reset-After`, 429 di-retry maks 5x sesudah
//! `retry_after` (+100 ms), token bucket global 50 req/dtk, 5xx
//! hanya di-retry untuk metode idempotent, dan request
//! non-idempotent tidak pernah dikirim ulang sesudah tertulis
//! (error baca/5xx), hanya pada 429 atau error tulis/koneksi.
//!
//! Beda dari C++ (disengaja, slice ini sinkron): tidak ada antrean /
//! thread jaringan / keep-alive — pemanggil menjalankan request di
//! thread worker-nya sendiri, satu koneksi per attempt
//! (`Connection: close`, pola transport `plugin-payment/src/http.rs`:
//! HTTP/1.1 manual, rustls + webpki-roots, tanpa dependensi baru).
//! Base URL dapat diganti (`http://` untuk mock lokal, `https://`
//! produksi). Karena sinkron, menunggu rate-limit yang melebihi
//! [`RestConfig::rate_limit_max_wait`] mengembalikan
//! [`RestError::RateLimited`] alih-alih memarkir request di antrean,
//! dan kegagalan koneksi tidak di-retry selamanya seperti
//! `EnsureConnected` C++ (maks [`RestConfig::max_net_attempts`]).
//! Circuit breaker 401 C++ tidak diporting di slice ini.
//!
//! Semantik status mengikuti callback C++: [`RestClient::request`]
//! mengembalikan respons HTTP apa adanya (termasuk 4xx/5xx dan 429
//! yang retry-nya habis) sebagai `Ok`; `Err` hanya untuk request
//! tidak valid, kegagalan transport, atau penolakan menunggu
//! rate-limit. [`RestClient::request_json`] memetakan non-2xx ke
//! [`RestError::Api`] / [`RestError::RateLimited`].
//!
//! Token tidak pernah masuk pesan error, `Debug`, atau kunci bucket
//! (route key ditemplat, segmen token webhook/interaksi/invite
//! diganti `{token}`).

use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Base URL produksi Discord API v10.
pub const DEFAULT_BASE_URL: &str = "https://discord.com/api/v10";
/// User-Agent format Discord untuk bot, sama dengan C++ (`PLUGIN_VERSION`
/// diganti versi crate ini).
pub const DEFAULT_USER_AGENT: &str = concat!(
    "DiscordBot (https://github.com/NathanKanaeru/samp-discord-api, ",
    env!("CARGO_PKG_VERSION"),
    ")"
);

/// Cap body JSON, sama dengan `kMaxContentBytes` C++.
const MAX_JSON_BYTES: usize = 2 * 1024 * 1024;
/// Cap body multipart terakit, sama dengan `kMaxMultipartBytes` C++.
const MAX_MULTIPART_BYTES: usize = 25 * 1024 * 1024;
const MAX_EXTRA_HEADERS: usize = 32;
const MAX_HEADER_NAME_BYTES: usize = 128;
const MAX_HEADER_VALUE_BYTES: usize = 8192;
const MAX_MULTIPART_PARTS: usize = 64;
const MAX_PATH_BYTES: usize = 8192;
/// Cap body respons, sama dengan `kBodyLimitBytes` C++.
const MAX_RESPONSE_BODY_BYTES: usize = 8 * 1024 * 1024;
/// Cap header respons, sama dengan `kHeaderLimitBytes` C++.
const MAX_RESPONSE_HEADER_BYTES: usize = 64 * 1024;
const MAX_BUCKET_MAPPINGS: usize = 1024;

/// Metode HTTP yang diterima Discord REST (persis `ParseMethod` C++).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
        }
    }

    /// Parse persis huruf besar (`GET`/`POST`/`PUT`/`PATCH`/`DELETE`),
    /// seperti C++; selain itu [`RestError::InvalidRequest`].
    pub fn parse(text: &str) -> Result<Self, RestError> {
        match text {
            "GET" => Ok(Method::Get),
            "POST" => Ok(Method::Post),
            "PUT" => Ok(Method::Put),
            "PATCH" => Ok(Method::Patch),
            "DELETE" => Ok(Method::Delete),
            _ => Err(RestError::InvalidRequest("invalid method".to_string())),
        }
    }

    /// Idempotent menurut matriks retry C++ (GET/PUT/DELETE di antara
    /// metode yang didukung di sini).
    pub fn is_idempotent(self) -> bool {
        matches!(self, Method::Get | Method::Put | Method::Delete)
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Auth per request. Default [`Auth::Bot`] memakai token bot klien.
#[derive(Clone, PartialEq, Eq)]
pub enum Auth {
    /// `Authorization: Bot <token bot klien>`.
    Bot,
    /// `Authorization: Bearer <token OAuth2>` menggantikan token bot;
    /// bucket rate-limit-nya dipisah dari bucket Bot (paritas C++).
    Bearer(String),
    /// Tanpa header Authorization (rute webhook-token / publik;
    /// Discord menolak auth bot di rute webhook-token).
    None,
}

impl Default for Auth {
    fn default() -> Self {
        Auth::Bot
    }
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Auth::Bot => f.write_str("Bot"),
            // Token adalah kredensial: jangan pernah tercetak.
            Auth::Bearer(_) => f.write_str("Bearer(<redacted>)"),
            Auth::None => f.write_str("None"),
        }
    }
}

/// Opsi per request, padanan `Http::RequestOptions` C++.
#[derive(Clone, Debug, Default)]
pub struct RequestOptions {
    /// Alasan audit log mentah; dikirim sebagai `X-Audit-Log-Reason`
    /// percent-encoded persis sekali oleh klien ini.
    pub audit_reason: Option<String>,
    /// Header tambahan. Nama/nilai divalidasi (tanpa CRLF/kontrol)
    /// dan tidak boleh menimpa Authorization/Host/Content-Type/
    /// Content-Length/User-Agent/Connection/Transfer-Encoding/
    /// X-Audit-Log-Reason.
    pub headers: Vec<(String, String)>,
    pub auth: Auth,
}

impl RequestOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn audit_reason(mut self, reason: impl Into<String>) -> Self {
        self.audit_reason = Some(reason.into());
        self
    }

    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn bearer(mut self, token: impl Into<String>) -> Self {
        self.auth = Auth::Bearer(token.into());
        self
    }

    pub fn skip_auth(mut self) -> Self {
        self.auth = Auth::None;
        self
    }
}

/// Satu part multipart/form-data, padanan `Http::MultipartPart` C++.
/// `filename: None` = field form biasa; `content_type: None` =
/// `application/octet-stream` untuk part file, tanpa header
/// Content-Type untuk field biasa. `data` aman biner.
#[derive(Clone)]
pub struct MultipartPart {
    pub name: String,
    pub filename: Option<String>,
    pub content_type: Option<String>,
    pub data: Vec<u8>,
}

impl MultipartPart {
    pub fn file(
        name: impl Into<String>,
        filename: impl Into<String>,
        content_type: Option<String>,
        data: Vec<u8>,
    ) -> Self {
        Self {
            name: name.into(),
            filename: Some(filename.into()),
            content_type,
            data,
        }
    }

    pub fn field(name: impl Into<String>, data: Vec<u8>) -> Self {
        Self {
            name: name.into(),
            filename: None,
            content_type: None,
            data,
        }
    }
}

impl fmt::Debug for MultipartPart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MultipartPart")
            .field("name", &self.name)
            .field("filename", &self.filename)
            .field("content_type", &self.content_type)
            .field("data_len", &self.data.len())
            .finish()
    }
}

/// Respons HTTP mentah: status + body (semantik callback C++),
/// ditambah header untuk dibaca pemanggil (mis. bucket).
#[derive(Clone, Debug)]
pub struct RestResponse {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl RestResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Nilai header pertama dengan nama ini (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Parse body sebagai JSON. Body kosong (mis. 204) -> `Value::Null`.
    pub fn json(&self) -> Result<serde_json::Value, RestError> {
        if self.body.trim().is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_str(&self.body)
            .map_err(|e| RestError::Decode(format!("invalid JSON response body: {e}")))
    }

    /// Pemetaan error Discord untuk respons non-2xx; `None` bila 2xx.
    pub fn api_error(&self) -> Option<DiscordApiError> {
        if self.is_success() {
            None
        } else {
            Some(DiscordApiError::from_response(self))
        }
    }
}

/// Kategori error API Discord dari status HTTP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiErrorKind {
    Unauthorized,
    Forbidden,
    NotFound,
    RateLimited,
    Client,
    Server,
    Other,
}

/// Error terstruktur dari body error Discord (`{code, message, ...}`).
#[derive(Clone, Debug)]
pub struct DiscordApiError {
    pub status: u16,
    /// Kode error JSON Discord bila ada (mis. 10003 Unknown Channel).
    pub code: Option<i64>,
    pub message: Option<String>,
    pub body: String,
}

impl DiscordApiError {
    pub fn from_response(response: &RestResponse) -> Self {
        let parsed: Option<serde_json::Value> = serde_json::from_str(&response.body).ok();
        let code = parsed
            .as_ref()
            .and_then(|v| v.get("code"))
            .and_then(|v| v.as_i64());
        let message = parsed
            .as_ref()
            .and_then(|v| v.get("message"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        Self {
            status: response.status,
            code,
            message,
            body: response.body.clone(),
        }
    }

    pub fn kind(&self) -> ApiErrorKind {
        match self.status {
            401 => ApiErrorKind::Unauthorized,
            403 => ApiErrorKind::Forbidden,
            404 => ApiErrorKind::NotFound,
            429 => ApiErrorKind::RateLimited,
            400..=499 => ApiErrorKind::Client,
            500..=599 => ApiErrorKind::Server,
            _ => ApiErrorKind::Other,
        }
    }
}

impl fmt::Display for DiscordApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Discord API error {}", self.status)?;
        if let Some(code) = self.code {
            write!(f, " (code {code})")?;
        }
        if let Some(message) = &self.message {
            write!(f, ": {message}")?;
        }
        Ok(())
    }
}

/// Error klien REST. Pesan tidak pernah memuat token atau path mentah
/// (path dapat memuat token webhook/interaksi).
#[derive(Debug)]
pub enum RestError {
    /// Ditolak lokal sebelum kirim: metode/path/header/token tidak
    /// valid atau body melewati cap. Tidak ada yang terkirim.
    InvalidRequest(String),
    /// Kegagalan DNS/koneksi/TLS/kirim/terima atau respons bukan HTTP.
    /// Untuk metode non-idempotent sesudah request tertulis, hasil di
    /// server ambigu (request mungkin sudah diproses) dan tidak
    /// dikirim ulang — padanan status 0 C++.
    Transport(String),
    /// Rate-limit dan menunggu lebih lama dari
    /// [`RestConfig::rate_limit_max_wait`] ditolak, atau 429 pada
    /// [`RestClient::request_json`] sesudah retry habis.
    RateLimited {
        retry_after: Duration,
        global: bool,
        body: String,
    },
    /// Non-2xx pada [`RestClient::request_json`].
    Api(Box<DiscordApiError>),
    /// Body respons 2xx bukan JSON valid pada `request_json`/`json()`.
    Decode(String),
}

impl fmt::Display for RestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RestError::InvalidRequest(msg) => write!(f, "invalid request: {msg}"),
            RestError::Transport(msg) => write!(f, "transport error: {msg}"),
            RestError::RateLimited {
                retry_after,
                global,
                ..
            } => write!(
                f,
                "rate limited ({}), retry after {:?}",
                if *global { "global" } else { "bucket" },
                retry_after
            ),
            RestError::Api(err) => write!(f, "{err}"),
            RestError::Decode(msg) => write!(f, "decode error: {msg}"),
        }
    }
}

impl std::error::Error for RestError {}

/// Konfigurasi klien. Default mengikuti konstanta C++.
#[derive(Clone, Debug)]
pub struct RestConfig {
    /// `https://discord.com/api/v10` produksi; ganti ke
    /// `http://127.0.0.1:<port>` (boleh dengan prefix path) untuk mock.
    /// Tanpa query/fragment/userinfo.
    pub base_url: String,
    pub user_agent: String,
    /// Timeout koneksi + baca + tulis per attempt (C++ 15 dtk).
    pub timeout: Duration,
    /// Retry 429 maks (C++ 5). 0 = kembalikan respons 429 langsung.
    pub max_429_retries: u32,
    /// Retry 5xx maks untuk metode idempotent (C++ 2).
    pub max_5xx_retries: u32,
    /// Total attempt jaringan per request (C++ 3).
    pub max_net_attempts: u32,
    /// Batas tidur menunggu rate-limit (bucket/global/token) dalam
    /// satu request sinkron; melebihi ini -> [`RestError::RateLimited`].
    /// C++ mengantre tanpa batas; default di sini 60 dtk.
    pub rate_limit_max_wait: Duration,
    /// Token bucket global request/detik (C++ 50). `None` = mati.
    pub global_rps: Option<f64>,
}

impl Default for RestConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_string(),
            user_agent: DEFAULT_USER_AGENT.to_string(),
            timeout: Duration::from_secs(15),
            max_429_retries: 5,
            max_5xx_retries: 2,
            max_net_attempts: 3,
            rate_limit_max_wait: Duration::from_secs(60),
            global_rps: Some(50.0),
        }
    }
}

#[derive(Clone, Debug)]
struct BaseUrl {
    https: bool,
    host: String,
    port: u16,
    /// Prefix path tanpa trailing slash: `""` atau `"/api/v10"`.
    prefix: String,
}

fn parse_base_url(url: &str) -> Result<BaseUrl, RestError> {
    let invalid = || RestError::InvalidRequest("invalid base url".to_string());
    let (https, rest, default_port) = if let Some(r) = url.strip_prefix("https://") {
        (true, r, 443u16)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r, 80u16)
    } else {
        return Err(invalid());
    };
    if rest.contains('?') || rest.contains('#') {
        return Err(invalid());
    }
    let (authority, raw_prefix) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if authority.contains('@') {
        return Err(invalid()); // userinfo tidak didukung
    }
    let (host, port) = if let Some(rest6) = authority.strip_prefix('[') {
        let end = rest6.find(']').ok_or_else(invalid)?;
        let host = &rest6[..end];
        let port = match rest6[end + 1..].strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| invalid())?,
            None if rest6.len() == end + 1 => default_port,
            None => return Err(invalid()),
        };
        (host.to_string(), port)
    } else {
        match authority.rfind(':') {
            Some(i) => (
                authority[..i].to_string(),
                authority[i + 1..].parse::<u16>().map_err(|_| invalid())?,
            ),
            None => (authority.to_string(), default_port),
        }
    };
    if host.is_empty()
        || host
            .bytes()
            .any(|c| c <= 0x20 || c == 0x7f || c == b'/' || c == b'\\')
    {
        return Err(invalid());
    }
    let prefix = raw_prefix.trim_end_matches('/').to_string();
    if !prefix.is_empty() && !is_valid_path(&prefix) {
        return Err(invalid());
    }
    Ok(BaseUrl {
        https,
        host,
        port,
        prefix,
    })
}

/// State rate-limit bersama antar clone klien (padanan peta bucket +
/// token bucket thread jaringan C++, di sini di balik Mutex; tidur
/// menunggu dilakukan di luar lock).
struct RateState {
    /// RouteKey(+suffix bearer) -> hash bucket terakhir dari Discord.
    bucket_hashes: HashMap<String, String>,
    /// Kunci bucket efektif -> waktu boleh kirim lagi.
    bucket_until: HashMap<String, Instant>,
    global_until: Option<Instant>,
    tokens: f64,
    last_refill: Instant,
}

impl RateState {
    fn new(global_rps: Option<f64>) -> Self {
        Self {
            bucket_hashes: HashMap::new(),
            bucket_until: HashMap::new(),
            global_until: None,
            tokens: global_rps.unwrap_or(0.0),
            last_refill: Instant::now(),
        }
    }

    fn effective_bucket_key(&self, route_key: &str, major_key: &str, bearer: bool) -> String {
        let suffix = if bearer { "|bearer" } else { "" };
        match self.bucket_hashes.get(&format!("{route_key}{suffix}")) {
            Some(hash) => format!("{hash}|{major_key}{suffix}"),
            None => format!("{route_key}|{major_key}{suffix}"),
        }
    }

    /// `Ok(())` bila boleh kirim sekarang (satu token global terpakai),
    /// selain itu durasi tunggu dan apakah penyebabnya global.
    fn try_acquire(
        &mut self,
        bucket_key: &str,
        global_rps: Option<f64>,
    ) -> Result<(), (Duration, bool)> {
        let now = Instant::now();
        let mut ready_at = now;
        let mut global = false;
        if let Some(until) = self.global_until {
            if until > ready_at {
                ready_at = until;
                global = true;
            }
        }
        if let Some(until) = self.bucket_until.get(bucket_key) {
            if *until > ready_at {
                ready_at = *until;
                global = false;
            }
        }
        if let Some(rps) = global_rps {
            let elapsed = now.duration_since(self.last_refill).as_secs_f64();
            self.last_refill = now;
            self.tokens = (self.tokens + elapsed * rps).min(rps);
            if self.tokens < 1.0 {
                let token_ready =
                    now + Duration::from_secs_f64(((1.0 - self.tokens) / rps).max(0.0))
                        + Duration::from_millis(1);
                if token_ready > ready_at {
                    ready_at = token_ready;
                    global = true;
                }
            }
        }
        if ready_at > now {
            return Err((ready_at - now, global));
        }
        if global_rps.is_some() {
            self.tokens -= 1.0;
        }
        if let Some(until) = self.bucket_until.get(bucket_key) {
            if *until <= now {
                self.bucket_until.remove(bucket_key);
            }
        }
        Ok(())
    }
}

/// Klien REST Discord. `Clone` berbagi state rate-limit yang sama;
/// aman dipakai bersama dari banyak thread (`&self`).
#[derive(Clone)]
pub struct RestClient {
    config: RestConfig,
    base: BaseUrl,
    bot_token: String,
    state: Arc<Mutex<RateState>>,
}

impl fmt::Debug for RestClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RestClient")
            .field("base_url", &self.config.base_url)
            .field("user_agent", &self.config.user_agent)
            .field("bot_token", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl RestClient {
    /// Klien produksi (`https://discord.com/api/v10`) dengan token bot.
    /// Token kosong diterima di sini (klien khusus webhook); request
    /// ber-auth Bot dengan token kosong/tidak valid ditolak lokal.
    pub fn new(bot_token: impl Into<String>) -> Self {
        // Default config selalu valid.
        Self::from_config(RestConfig::default(), bot_token)
            .expect("default RestConfig must be valid")
    }

    /// Klien dengan base URL lain (mock lokal `http://...`).
    pub fn with_base_url(
        base_url: impl Into<String>,
        bot_token: impl Into<String>,
    ) -> Result<Self, RestError> {
        Self::from_config(
            RestConfig {
                base_url: base_url.into(),
                ..RestConfig::default()
            },
            bot_token,
        )
    }

    pub fn from_config(
        config: RestConfig,
        bot_token: impl Into<String>,
    ) -> Result<Self, RestError> {
        let base = parse_base_url(&config.base_url)?;
        if config.user_agent.is_empty() || !is_valid_header_value(&config.user_agent) {
            return Err(RestError::InvalidRequest(
                "invalid user agent".to_string(),
            ));
        }
        if config.timeout.is_zero() {
            return Err(RestError::InvalidRequest("invalid timeout".to_string()));
        }
        if let Some(rps) = config.global_rps {
            if !rps.is_finite() || rps <= 0.0 {
                return Err(RestError::InvalidRequest(
                    "invalid global_rps".to_string(),
                ));
            }
        }
        let state = Arc::new(Mutex::new(RateState::new(config.global_rps)));
        Ok(Self {
            config,
            base,
            bot_token: bot_token.into(),
            state,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.config.base_url
    }

    pub fn user_agent(&self) -> &str {
        &self.config.user_agent
    }

    /// Request generik JSON: `method` + `path` (mis.
    /// `/channels/{id}/messages`) + body JSON opsional ->
    /// (status, body) di dalam [`RestResponse`].
    pub fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<RestResponse, RestError> {
        self.request_with_options(method, path, body, &RequestOptions::default())
    }

    pub fn request_with_options(
        &self,
        method: Method,
        path: &str,
        body: Option<&serde_json::Value>,
        options: &RequestOptions,
    ) -> Result<RestResponse, RestError> {
        let body_text = match body {
            Some(value) => Some(
                serde_json::to_string(value)
                    .map_err(|e| RestError::InvalidRequest(format!("invalid JSON body: {e}")))?,
            ),
            None => None,
        };
        self.request_raw(method, path, body_text.as_deref().unwrap_or(""), options)
    }

    /// Seperti [`Self::request_with_options`] tetapi body JSON mentah
    /// (string kosong = tanpa body). Body non-kosong dikirim dengan
    /// `Content-Type: application/json`, cap 2 MiB.
    pub fn request_raw(
        &self,
        method: Method,
        path: &str,
        body: &str,
        options: &RequestOptions,
    ) -> Result<RestResponse, RestError> {
        if body.len() > MAX_JSON_BYTES {
            return Err(RestError::InvalidRequest(
                "request body over limit".to_string(),
            ));
        }
        let content_type = if body.is_empty() {
            None
        } else {
            Some("application/json".to_string())
        };
        self.send(method, path, body.as_bytes(), content_type, options)
    }

    /// Request JSON dengan pemetaan error: 2xx -> body JSON terparse
    /// (kosong -> `Null`), 429 sesudah retry habis ->
    /// [`RestError::RateLimited`], non-2xx lain -> [`RestError::Api`].
    pub fn request_json(
        &self,
        method: Method,
        path: &str,
        body: Option<&serde_json::Value>,
        options: &RequestOptions,
    ) -> Result<serde_json::Value, RestError> {
        let response = self.request_with_options(method, path, body, options)?;
        if response.is_success() {
            return response.json();
        }
        if response.status == 429 {
            let (retry_after, global) = parse_429(&response);
            return Err(RestError::RateLimited {
                retry_after,
                global,
                body: response.body,
            });
        }
        Err(RestError::Api(Box::new(DiscordApiError::from_response(
            &response,
        ))))
    }

    /// Upload multipart: `payload_json` (bila ada) menjadi part
    /// `payload_json`, lalu `parts` berurutan. Total terakit cap
    /// 25 MiB, payload cap 2 MiB, parts maks 64 (paritas C++).
    pub fn request_multipart(
        &self,
        method: Method,
        path: &str,
        payload_json: Option<&serde_json::Value>,
        parts: &[MultipartPart],
        options: &RequestOptions,
    ) -> Result<RestResponse, RestError> {
        let payload_text = match payload_json {
            Some(value) => Some(serde_json::to_string(value).map_err(|e| {
                RestError::InvalidRequest(format!("invalid JSON body: {e}"))
            })?),
            None => None,
        };
        self.request_multipart_raw(method, path, payload_text.as_deref(), parts, options)
    }

    /// Varian [`Self::request_multipart`] dengan payload JSON mentah.
    pub fn request_multipart_raw(
        &self,
        method: Method,
        path: &str,
        payload_json: Option<&str>,
        parts: &[MultipartPart],
        options: &RequestOptions,
    ) -> Result<RestResponse, RestError> {
        let payload = payload_json.unwrap_or("");
        let invalid = || RestError::InvalidRequest("invalid multipart request".to_string());
        if payload.len() > MAX_JSON_BYTES
            || parts.len() > MAX_MULTIPART_PARTS
            || (payload.is_empty() && parts.is_empty())
        {
            return Err(invalid());
        }
        // Validasi + hitung total sebelum merakit (paritas C++), agar
        // upload oversize/tidak valid tidak mengalokasikan body.
        let mut total = payload.len() + 256;
        for part in parts {
            let valid = is_valid_disposition_value(&part.name)
                && part
                    .filename
                    .as_deref()
                    .map_or(true, is_valid_disposition_value)
                && part
                    .content_type
                    .as_deref()
                    .map_or(true, is_valid_content_type)
                && (payload.is_empty() || part.name != "payload_json");
            if !valid || part.data.len() > MAX_MULTIPART_BYTES {
                return Err(invalid());
            }
            total = total
                .checked_add(part.data.len() + part.name.len() + 256)
                .and_then(|t| {
                    t.checked_add(part.filename.as_deref().map_or(0, str::len))
                })
                .and_then(|t| {
                    t.checked_add(part.content_type.as_deref().map_or(0, str::len))
                })
                .ok_or_else(invalid)?;
            if total > MAX_MULTIPART_BYTES {
                return Err(invalid());
            }
        }
        // Boundary tidak boleh muncul di part mana pun; tabrakan pada
        // 128 bit acak berarti input hostile, re-roll beberapa kali.
        let mut boundary = String::new();
        for _ in 0..8 {
            let candidate = make_multipart_boundary();
            let collides = payload.contains(&candidate)
                || parts
                    .iter()
                    .any(|p| contains_bytes(&p.data, candidate.as_bytes()));
            if !collides {
                boundary = candidate;
                break;
            }
        }
        if boundary.is_empty() {
            return Err(invalid());
        }
        let mut body: Vec<u8> = Vec::with_capacity(total);
        if !payload.is_empty() {
            body.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; \
                     name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n"
                )
                .as_bytes(),
            );
            body.extend_from_slice(payload.as_bytes());
            body.extend_from_slice(b"\r\n");
        }
        for part in parts {
            let mut head = format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"",
                part.name
            );
            if let Some(filename) = &part.filename {
                head += &format!("; filename=\"{filename}\"");
            }
            head += "\r\n";
            if let Some(content_type) = &part.content_type {
                head += &format!("Content-Type: {content_type}\r\n");
            } else if part.filename.is_some() {
                head += "Content-Type: application/octet-stream\r\n";
            }
            head += "\r\n";
            body.extend_from_slice(head.as_bytes());
            body.extend_from_slice(&part.data);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        if body.len() > MAX_MULTIPART_BYTES {
            return Err(invalid());
        }
        let content_type = format!("multipart/form-data; boundary={boundary}");
        self.send(method, path, &body, Some(content_type), options)
    }

    /// Jalur kirim tunggal: validasi, tunggu rate-limit, attempt
    /// jaringan dengan matriks retry C++ (429 semua metode; 5xx dan
    /// error baca hanya idempotent; error koneksi/tulis semua metode).
    fn send(
        &self,
        method: Method,
        path: &str,
        body: &[u8],
        content_type: Option<String>,
        options: &RequestOptions,
    ) -> Result<RestResponse, RestError> {
        if !is_valid_path(path) {
            return Err(RestError::InvalidRequest("invalid path".to_string()));
        }
        validate_options(options)?;
        let authorization = match &options.auth {
            Auth::Bot => {
                if !is_valid_token(&self.bot_token) {
                    return Err(RestError::InvalidRequest(
                        "invalid bot token".to_string(),
                    ));
                }
                Some(format!("Bot {}", self.bot_token))
            }
            Auth::Bearer(token) => Some(format!("Bearer {token}")),
            Auth::None => None,
        };
        let bearer = matches!(options.auth, Auth::Bearer(_));
        let target = format!("{}{}", self.base.prefix, path);
        let (route_key, major_key) = route_info(method, &target);
        let request_bytes = self.build_request(
            method,
            &target,
            body,
            content_type.as_deref(),
            authorization.as_deref(),
            options,
        );

        let mut attempts_429: u32 = 0;
        let mut attempts_5xx: u32 = 0;
        let mut attempts_net: u32 = 0;
        // Body/global 429 terakhir, untuk error bila menunggu ditolak.
        let mut last_429: Option<(bool, String)> = None;

        loop {
            // Tunggu bucket/global/token di luar lock.
            loop {
                let wait = {
                    let mut state = self.state.lock().unwrap();
                    let bucket_key = state.effective_bucket_key(&route_key, &major_key, bearer);
                    state.try_acquire(&bucket_key, self.config.global_rps)
                };
                match wait {
                    Ok(()) => break,
                    Err((duration, global)) => {
                        if duration > self.config.rate_limit_max_wait {
                            let (global, body) = match &last_429 {
                                Some((g, b)) => (*g, b.clone()),
                                None => (global, String::new()),
                            };
                            return Err(RestError::RateLimited {
                                retry_after: duration,
                                global,
                                body,
                            });
                        }
                        std::thread::sleep(duration);
                    }
                }
            }

            let response = match self.attempt(&request_bytes) {
                Ok(response) => response,
                Err(err) => {
                    // Error sebelum request tertulis utuh aman di-retry
                    // untuk semua metode; error baca sesudah tertulis
                    // hanya untuk idempotent (paritas K-4 C++).
                    let retryable = match err.kind {
                        AttemptErrorKind::BeforeWrite => true,
                        AttemptErrorKind::AfterWrite => method.is_idempotent(),
                    };
                    attempts_net += 1;
                    if retryable && attempts_net < self.config.max_net_attempts.max(1) {
                        std::thread::sleep(
                            Duration::from_millis(250u64 << attempts_net.min(4))
                                + jitter_ms(250),
                        );
                        continue;
                    }
                    return Err(RestError::Transport(err.message));
                }
            };

            // Pelajari hash bucket rute ini, lalu kunci efektifnya.
            let bucket_key = {
                let mut state = self.state.lock().unwrap();
                if let Some(hash) = response.header("x-ratelimit-bucket") {
                    if !hash.is_empty() {
                        let map_key = format!(
                            "{route_key}{}",
                            if bearer { "|bearer" } else { "" }
                        );
                        if state.bucket_hashes.len() >= MAX_BUCKET_MAPPINGS
                            && !state.bucket_hashes.contains_key(&map_key)
                        {
                            state.bucket_hashes.clear();
                        }
                        state.bucket_hashes.insert(map_key, hash.to_string());
                    }
                }
                state.effective_bucket_key(&route_key, &major_key, bearer)
            };

            // Preemptive: Remaining 0 + Reset-After menahan request
            // berikutnya di bucket yang sama; respons ini sendiri
            // tidak pernah diantre ulang.
            if response.header("x-ratelimit-remaining") == Some("0") {
                if let Some(delay) = response
                    .header("x-ratelimit-reset-after")
                    .and_then(|v| parse_seconds_clamped(v, 60.0))
                {
                    let until = Instant::now() + delay + Duration::from_millis(100);
                    let mut state = self.state.lock().unwrap();
                    state.bucket_until.insert(bucket_key.clone(), until);
                    prune_bucket_until(&mut state);
                }
            }

            if response.status == 429 {
                let (delay, global) = parse_429(&response);
                let until = Instant::now() + delay + Duration::from_millis(100);
                {
                    let mut state = self.state.lock().unwrap();
                    if global {
                        state.global_until = Some(match state.global_until {
                            Some(prev) => prev.max(until),
                            None => until,
                        });
                    }
                    let entry = state
                        .bucket_until
                        .entry(bucket_key.clone())
                        .or_insert(until);
                    if until > *entry {
                        *entry = until;
                    }
                    prune_bucket_until(&mut state);
                }
                if attempts_429 < self.config.max_429_retries {
                    attempts_429 += 1;
                    last_429 = Some((global, response.body.clone()));
                    continue; // tunggu di awal loop, lalu kirim ulang
                }
                return Ok(response);
            }

            if matches!(response.status, 500 | 502 | 503 | 504)
                && method.is_idempotent()
                && attempts_5xx < self.config.max_5xx_retries
            {
                attempts_5xx += 1;
                let mut delay =
                    Duration::from_millis(500u64 << attempts_5xx.min(4)) + jitter_ms(500);
                if let Some(retry_after) = response
                    .header("retry-after")
                    .and_then(|v| parse_seconds_clamped(v, 60.0))
                {
                    delay = delay.max(retry_after);
                }
                std::thread::sleep(delay);
                continue;
            }

            return Ok(response);
        }
    }

    fn build_request(
        &self,
        method: Method,
        target: &str,
        body: &[u8],
        content_type: Option<&str>,
        authorization: Option<&str>,
        options: &RequestOptions,
    ) -> Vec<u8> {
        let host_header = if self.base.host.contains(':') {
            format!("[{}]", self.base.host)
        } else {
            self.base.host.clone()
        };
        let default_port = if self.base.https { 443 } else { 80 };
        let host_header = if self.base.port != default_port {
            format!("{host_header}:{}", self.base.port)
        } else {
            host_header
        };
        let mut head = format!("{} {} HTTP/1.1\r\n", method.as_str(), target);
        head += &format!("Host: {host_header}\r\n");
        head += "Connection: close\r\n";
        head += &format!("User-Agent: {}\r\n", self.config.user_agent);
        if let Some(content_type) = content_type {
            head += &format!("Content-Type: {content_type}\r\n");
        }
        if let Some(authorization) = authorization {
            head += &format!("Authorization: {authorization}\r\n");
        }
        if let Some(reason) = &options.audit_reason {
            if !reason.is_empty() {
                head += &format!("X-Audit-Log-Reason: {}\r\n", url_encode(reason));
            }
        }
        for (name, value) in &options.headers {
            head += &format!("{name}: {}\r\n", value.trim_matches([' ', '\t']));
        }
        head += &format!("Content-Length: {}\r\n", body.len());
        head += "\r\n";
        let mut request = head.into_bytes();
        request.extend_from_slice(body);
        request
    }

    /// Satu attempt jaringan: koneksi baru, tulis request, baca
    /// respons sampai lengkap/tutup. Redirect tidak diikuti.
    fn attempt(&self, request: &[u8]) -> Result<RestResponse, AttemptError> {
        let mut stream = self.connect()?;
        stream.write_all(request).map_err(|e| AttemptError {
            kind: AttemptErrorKind::BeforeWrite,
            message: format!("send failed: {e}"),
        })?;
        let mut raw: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            if response_complete(&raw) {
                break;
            }
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    raw.extend_from_slice(&buf[..n]);
                    if raw.len() > MAX_RESPONSE_HEADER_BYTES + MAX_RESPONSE_BODY_BYTES {
                        return Err(AttemptError {
                            kind: AttemptErrorKind::AfterWrite,
                            message: "response too large".to_string(),
                        });
                    }
                }
                // close_notify TLS yang hilang sering muncul sebagai
                // error sesudah body utuh; raw yang ada di-parse.
                Err(_) if response_complete(&raw) => break,
                Err(e) => {
                    return Err(AttemptError {
                        kind: AttemptErrorKind::AfterWrite,
                        message: format!("recv failed: {e}"),
                    })
                }
            }
        }
        parse_response(&raw).map_err(|message| AttemptError {
            kind: AttemptErrorKind::AfterWrite,
            message,
        })
    }

    fn connect(&self) -> Result<Box<dyn ReadWrite>, AttemptError> {
        let before = |message: String| AttemptError {
            kind: AttemptErrorKind::BeforeWrite,
            message,
        };
        let addrs: Vec<_> = (self.base.host.as_str(), self.base.port)
            .to_socket_addrs()
            .map_err(|e| before(format!("dns failed: {e}")))?
            .collect();
        if addrs.is_empty() {
            return Err(before("dns failed".to_string()));
        }
        let mut last_err = String::new();
        let mut tcp = None;
        for addr in &addrs {
            match TcpStream::connect_timeout(addr, self.config.timeout) {
                Ok(s) => {
                    tcp = Some(s);
                    break;
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        let tcp = tcp.ok_or_else(|| before(format!("connect failed: {last_err}")))?;
        let _ = tcp.set_read_timeout(Some(self.config.timeout));
        let _ = tcp.set_write_timeout(Some(self.config.timeout));
        let _ = tcp.set_nodelay(true);
        if !self.base.https {
            return Ok(Box::new(tcp));
        }
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let config = rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let server_name = rustls::pki_types::ServerName::try_from(self.base.host.clone())
            .map_err(|_| before("invalid tls server name".to_string()))?;
        let conn = rustls::ClientConnection::new(Arc::new(config), server_name)
            .map_err(|e| before(format!("tls handshake failed: {e}")))?;
        Ok(Box::new(rustls::StreamOwned::new(conn, tcp)))
    }
}

trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttemptErrorKind {
    /// Koneksi/TLS/tulis gagal: request belum tertulis utuh.
    BeforeWrite,
    /// Baca/parse gagal sesudah request tertulis: hasil ambigu
    /// untuk metode non-idempotent.
    AfterWrite,
}

struct AttemptError {
    kind: AttemptErrorKind,
    message: String,
}

fn prune_bucket_until(state: &mut RateState) {
    if state.bucket_until.len() > 4096 {
        let now = Instant::now();
        state.bucket_until.retain(|_, until| *until > now);
        if state.bucket_until.len() > 4096 {
            state.bucket_until.clear();
        }
    }
}

/// Template route rate-limit untuk target (paritas `MakeRouteInfo`
/// C++): major parameter channel/guild/webhook mempertahankan nilai
/// di major key; id lain jadi `{id}`; segmen token
/// webhook/interaksi/invite dan segmen opak panjang jadi `{token}`
/// agar rahasia tidak masuk kunci/log. Query diabaikan, prefix
/// `/api/v10` dibuang. Kembalikan (route_key, major_key).
pub fn rate_limit_route_key(method: Method, target: &str) -> String {
    route_info(method, target).0
}

fn route_info(method: Method, target: &str) -> (String, String) {
    let path = target.split('?').next().unwrap_or("");
    let mut segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.len() >= 2
        && segments[0] == "api"
        && segments[1].len() > 1
        && segments[1].starts_with('v')
        && segments[1][1..].bytes().all(|c| c.is_ascii_digit())
    {
        segments.drain(..2);
    }
    // Format kunci "METHOD /path": spasi pemisah, segmen menambah '/'.
    let mut route_key = format!("{} ", method.as_str());
    let mut major_key = String::new();
    for (i, segment) in segments.iter().enumerate() {
        let prev = if i > 0 { segments[i - 1] } else { "" };
        let major_name = match prev {
            "channels" => Some("channel_id"),
            "guilds" => Some("guild_id"),
            "webhooks" => Some("webhook_id"),
            _ => None,
        };
        route_key.push('/');
        if let Some(name) = major_name {
            if segment.bytes().all(|c| c.is_ascii_digit()) && !segment.is_empty() {
                route_key += &format!("{{{name}}}");
                if !major_key.is_empty() {
                    major_key.push('&');
                }
                major_key += &format!("{name}={segment}");
                continue;
            }
        }
        if !segment.is_empty() && segment.bytes().all(|c| c.is_ascii_digit()) {
            route_key += "{id}";
        } else if prev == "invites"
            || (i >= 2 && matches!(segments[i - 2], "webhooks" | "interactions"))
        {
            route_key += "{token}";
        } else if segment.len() > 32
            && segment
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        {
            route_key += "{token}";
        } else if segment
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~' | b'@' | b'%' | b'+'))
        {
            route_key += segment;
        } else {
            route_key += "{segment}";
        }
    }
    if segments.is_empty() {
        route_key.push('/');
    }
    (route_key, major_key)
}

/// Parse body/header 429: `retry_after` JSON (detik float, clamp
/// 0..900) didahulukan, lalu header `Retry-After`, default 1 dtk;
/// global dari body `global: true`, header `X-RateLimit-Global:
/// true`, atau `X-RateLimit-Scope: global` (paritas C++).
fn parse_429(response: &RestResponse) -> (Duration, bool) {
    let parsed: Option<serde_json::Value> = serde_json::from_str(&response.body).ok();
    let mut global = parsed
        .as_ref()
        .and_then(|v| v.get("global"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if response
        .header("x-ratelimit-global")
        .map_or(false, |v| v.eq_ignore_ascii_case("true"))
    {
        global = true;
    }
    if response
        .header("x-ratelimit-scope")
        .map_or(false, |v| v.eq_ignore_ascii_case("global"))
    {
        global = true;
    }
    let delay = parsed
        .as_ref()
        .and_then(|v| v.get("retry_after"))
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite())
        .map(|v| Duration::from_secs_f64(v.clamp(0.0, 900.0)))
        .or_else(|| {
            response
                .header("retry-after")
                .and_then(|v| parse_seconds_clamped(v, 900.0))
        })
        .unwrap_or(Duration::from_secs(1));
    (delay, global)
}

/// Parse detik (boleh float) ter-clamp; tolak sampah di belakang
/// selain whitespace. `"0.5"` -> 500 ms (paritas C++).
fn parse_seconds_clamped(text: &str, max_seconds: f64) -> Option<Duration> {
    let value: f64 = text.trim().parse().ok()?;
    if !value.is_finite() {
        return None;
    }
    Some(Duration::from_secs_f64(value.clamp(0.0, max_seconds)))
}

fn jitter_ms(max_ms: u64) -> Duration {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    Duration::from_millis(nanos % (max_ms + 1))
}

/// Target absolut saja, tanpa spasi/CRLF/kontrol, tanpa fragment
/// atau backslash (paritas `IsValidPath` C++).
fn is_valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH_BYTES
        && path.starts_with('/')
        && path
            .bytes()
            .all(|c| c > 0x20 && c != 0x7f && c != b'#' && c != b'\\')
}

fn is_token_char(c: u8) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^'
                | b'_' | b'`' | b'|' | b'~'
        )
}

fn is_valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_HEADER_NAME_BYTES
        && name.bytes().all(is_token_char)
}

/// Tanpa CRLF (injeksi header) dan kontrol lain selain HTAB.
fn is_valid_header_value(value: &str) -> bool {
    value.len() <= MAX_HEADER_VALUE_BYTES
        && value
            .bytes()
            .all(|c| (c >= 0x20 || c == b'\t') && c != 0x7f)
}

/// Charset token Discord/OAuth2: b64token RFC 6750 + '.'; maks 512.
fn is_valid_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 512
        && token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'='))
}

fn validate_options(options: &RequestOptions) -> Result<(), RestError> {
    let invalid = || RestError::InvalidRequest("invalid request options".to_string());
    if let Auth::Bearer(token) = &options.auth {
        if !is_valid_token(token) {
            return Err(invalid());
        }
    }
    if let Some(reason) = &options.audit_reason {
        // Reason ter-encode harus tetap nilai header yang waras
        // (byte non-unreserved menjadi tiga byte).
        let mut encoded = 0usize;
        for c in reason.bytes() {
            encoded += if is_unreserved(c) { 1 } else { 3 };
            if encoded > MAX_HEADER_VALUE_BYTES {
                return Err(invalid());
            }
        }
    }
    if options.headers.len() > MAX_EXTRA_HEADERS {
        return Err(invalid());
    }
    for (name, value) in &options.headers {
        if !is_valid_header_name(name) || !is_valid_header_value(value) {
            return Err(invalid());
        }
        // Header pemanggil tidak boleh menimpa milik klien ini.
        if [
            "authorization",
            "host",
            "content-type",
            "content-length",
            "user-agent",
            "connection",
            "transfer-encoding",
            "x-audit-log-reason",
        ]
        .iter()
        .any(|owned| name.eq_ignore_ascii_case(owned))
        {
            return Err(invalid());
        }
    }
    Ok(())
}

fn is_unreserved(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_' | b'~')
}

/// Percent-encoding RFC 3986 untuk X-Audit-Log-Reason: semua selain
/// unreserved di-encode (spasi `%20`, tidak pernah `+`).
fn url_encode(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len());
    for c in text.bytes() {
        if is_unreserved(c) {
            out.push(c as char);
        } else {
            out.push('%');
            out.push(HEX[(c >> 4) as usize] as char);
            out.push(HEX[(c & 0x0f) as usize] as char);
        }
    }
    out
}

/// Nama/filename Content-Disposition: quoted-string di wire, jadi
/// kutip/backslash/kontrol ditolak, bukan di-escape (paritas C++).
fn is_valid_disposition_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 1024
        && value
            .bytes()
            .all(|c| c >= 0x20 && c != 0x7f && c != b'"' && c != b'\\')
}

/// `"type/subtype"` dengan ekor `"; param=value"` opsional.
fn is_valid_content_type(value: &str) -> bool {
    if value.is_empty() || value.len() > 256 || !is_valid_header_value(value) {
        return false;
    }
    let Some(slash) = value.find('/') else {
        return false;
    };
    if slash == 0 {
        return false;
    }
    let subtype_end = value[slash..]
        .find(';')
        .map(|i| slash + i)
        .unwrap_or(value.len());
    if subtype_end == slash + 1 {
        return false;
    }
    value[..subtype_end]
        .bytes()
        .enumerate()
        .all(|(i, c)| i == slash || is_token_char(c))
}

/// Boundary 128 bit acak hex, prefix sama dengan C++. Sumber acak
/// `/dev/urandom` bila tersedia; fallback waktu+pid+counter
/// (boundary hanya perlu unik/tidak bertabrakan, bukan rahasia).
fn make_multipart_boundary() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; 16];
    let filled = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    if !filled {
        let mut state = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
            ^ ((std::process::id() as u64) << 32)
            ^ COUNTER.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed);
        for chunk in bytes.chunks_mut(8) {
            // xorshift64*
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let word = state.wrapping_mul(0x2545_f491_4f6c_dd1d);
            chunk.copy_from_slice(&word.to_le_bytes()[..chunk.len()]);
        }
    }
    let mut boundary = String::from("----samp-discord-");
    for byte in bytes {
        boundary += &format!("{byte:02x}");
    }
    boundary
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack.len() >= needle.len()
        && haystack.windows(needle.len()).any(|w| w == needle)
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Apakah raw respons sudah utuh menurut framing-nya (content-length
/// terpenuhi / chunk terminal terlihat / status tanpa body), agar
/// tidak menunggu tutup koneksi dari server keep-alive.
fn response_complete(raw: &[u8]) -> bool {
    let Some(head_end) = find_bytes(raw, b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&raw[..head_end]);
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if status == 204 || status == 304 {
        return true;
    }
    let body = &raw[head_end + 4..];
    let mut chunked = false;
    let mut content_length: Option<usize> = None;
    for line in head.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':') {
            let (name, value) = (name.trim(), value.trim());
            if name.eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            } else if name.eq_ignore_ascii_case("content-length") {
                content_length = value.parse().ok();
            }
        }
    }
    if chunked {
        return decode_chunked(body).is_some();
    }
    match content_length {
        Some(n) => body.len() >= n,
        None => false, // baca sampai tutup
    }
}

/// Decode body chunked; `None` bila belum utuh. Ekstensi `;...` dan
/// trailer diabaikan.
fn decode_chunked(body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        let eol = find_bytes(&body[pos..], b"\r\n")?;
        let line = String::from_utf8_lossy(&body[pos..pos + eol]);
        let size_str = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_str, 16).ok()?;
        let start = pos + eol + 2;
        if size == 0 {
            return Some(out);
        }
        if body.len() < start + size + 2 {
            return None;
        }
        out.extend_from_slice(&body[start..start + size]);
        pos = start + size + 2;
    }
}

/// Parse raw response: status line, header (dipertahankan), body
/// menurut chunked / content-length / sisa byte. Body teks lossy
/// (JSON Discord); unduhan biner di luar cakupan slice ini.
fn parse_response(raw: &[u8]) -> Result<RestResponse, String> {
    if raw.is_empty() {
        return Err("empty response".to_string());
    }
    let head_end = find_bytes(raw, b"\r\n\r\n");
    let head_bytes = match head_end {
        Some(i) => &raw[..i],
        None => raw,
    };
    if head_bytes.len() > MAX_RESPONSE_HEADER_BYTES {
        return Err("response headers too large".to_string());
    }
    let head = String::from_utf8_lossy(head_bytes);
    if !head.starts_with("HTTP/") {
        return Err("bad http response".to_string());
    }
    let mut status_parts = head.lines().next().unwrap_or("").splitn(3, ' ');
    let _version = status_parts.next();
    let status: u16 = status_parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or("bad http response")?;
    let reason = status_parts.next().unwrap_or("").trim().to_string();
    let mut headers = Vec::new();
    let mut chunked = false;
    let mut content_length: Option<usize> = None;
    for line in head.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':') {
            let (name, value) = (name.trim().to_string(), value.trim().to_string());
            if name.eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            } else if name.eq_ignore_ascii_case("content-length") {
                content_length = value.parse().ok();
            }
            headers.push((name, value));
        }
    }
    let body_bytes: &[u8] = match head_end {
        Some(i) => &raw[i + 4..],
        None => &[],
    };
    let body = if status == 204 || status == 304 {
        Vec::new()
    } else if chunked {
        decode_chunked(body_bytes).unwrap_or_else(|| body_bytes.to_vec())
    } else if let Some(n) = content_length {
        body_bytes[..n.min(body_bytes.len())].to_vec()
    } else {
        body_bytes.to_vec()
    };
    if body.len() > MAX_RESPONSE_BODY_BYTES {
        return Err("response body too large".to_string());
    }
    Ok(RestResponse {
        status,
        reason,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    type Recorded = Arc<Mutex<Vec<Vec<u8>>>>;

    /// Mock TCP lokal: terima `responses.len()` koneksi berurutan,
    /// catat request mentah tiap koneksi, balas respons antrean.
    fn mock(responses: Vec<String>) -> (String, Recorded) {
        mock_with_timeout(responses, Duration::from_secs(5))
    }

    fn mock_with_timeout(responses: Vec<String>, read_timeout: Duration) -> (String, Recorded) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let recorded: Recorded = Arc::new(Mutex::new(Vec::new()));
        let sink = recorded.clone();
        thread::spawn(move || {
            for response in responses {
                let Ok((mut sock, _)) = listener.accept() else {
                    return;
                };
                let _ = sock.set_read_timeout(Some(read_timeout));
                let mut raw = Vec::new();
                let mut buf = [0u8; 8192];
                loop {
                    match sock.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            raw.extend_from_slice(&buf[..n]);
                            if request_complete(&raw) {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                sink.lock().unwrap().push(raw);
                let _ = sock.write_all(response.as_bytes());
                // drop sock: tutup koneksi (Connection: close)
            }
        });
        (format!("http://{addr}"), recorded)
    }

    fn request_complete(raw: &[u8]) -> bool {
        let Some(i) = find_bytes(raw, b"\r\n\r\n") else {
            return false;
        };
        let head = String::from_utf8_lossy(&raw[..i]).into_owned();
        let want: usize = head
            .lines()
            .find_map(|l| {
                let (n, v) = l.split_once(':')?;
                n.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse().ok())?
            })
            .unwrap_or(0);
        raw.len() - (i + 4) >= want
    }

    fn json_response(status: u16, reason: &str, extra_headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n\
             {extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn client(base: &str) -> RestClient {
        RestClient::with_base_url(base, "BotToken.abc-123_~").unwrap()
    }

    fn recorded_text(recorded: &Recorded, index: usize) -> String {
        String::from_utf8_lossy(&recorded.lock().unwrap()[index]).into_owned()
    }

    #[test]
    fn get_bot_auth_user_agent_and_audit_reason() {
        let (base, recorded) = mock(vec![json_response(
            200,
            "OK",
            "X-RateLimit-Bucket: hash123\r\n",
            "{\"id\":\"42\"}",
        )]);
        // Base dengan prefix + trailing slash dinormalisasi.
        let client = client(&format!("{base}/api/v10/"));
        let options = RequestOptions::new().audit_reason("alasan spasi/ü");
        let response = client
            .request_with_options(Method::Get, "/users/@me", None, &options)
            .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.body, "{\"id\":\"42\"}");
        assert_eq!(response.json().unwrap()["id"], "42");
        assert_eq!(response.header("x-ratelimit-bucket"), Some("hash123"));
        let req = recorded_text(&recorded, 0);
        assert!(req.starts_with("GET /api/v10/users/@me HTTP/1.1\r\n"), "{req}");
        assert!(req.contains("Authorization: Bot BotToken.abc-123_~\r\n"), "{req}");
        assert!(
            req.contains(&format!("User-Agent: {DEFAULT_USER_AGENT}\r\n")),
            "{req}"
        );
        assert!(DEFAULT_USER_AGENT.starts_with("DiscordBot (https://github.com/"));
        // Spasi %20, '/' %2F, ü UTF-8 %C3%BC.
        assert!(
            req.contains("X-Audit-Log-Reason: alasan%20spasi%2F%C3%BC\r\n"),
            "{req}"
        );
        assert!(req.contains("Content-Length: 0\r\n"), "{req}");
        assert!(!req.contains("Content-Type:"), "{req}");
    }

    #[test]
    fn post_json_bearer_auth_and_extra_header() {
        let (base, recorded) = mock(vec![json_response(201, "Created", "", "{\"id\":\"7\"}")]);
        let client = client(&base);
        let body = serde_json::json!({"content": "halo"});
        let options = RequestOptions::new()
            .bearer("oauth-token.123")
            .header("X-Custom", " nilai ");
        let response = client
            .request_with_options(
                Method::Post,
                "/channels/111/messages",
                Some(&body),
                &options,
            )
            .unwrap();
        assert_eq!(response.status, 201);
        let req = recorded_text(&recorded, 0);
        assert!(req.starts_with("POST /channels/111/messages HTTP/1.1\r\n"), "{req}");
        assert!(req.contains("Authorization: Bearer oauth-token.123\r\n"), "{req}");
        assert!(!req.contains("Bot BotToken"), "{req}");
        assert!(req.contains("Content-Type: application/json\r\n"), "{req}");
        assert!(req.contains("X-Custom: nilai\r\n"), "{req}");
        assert!(req.ends_with("\r\n\r\n{\"content\":\"halo\"}"), "{req}");
    }

    #[test]
    fn skip_auth_sends_no_authorization() {
        let (base, recorded) = mock(vec![json_response(204, "No Content", "", "")]);
        let client = RestClient::with_base_url(&base, "").unwrap();
        let options = RequestOptions::new().skip_auth();
        let response = client
            .request_with_options(
                Method::Post,
                "/webhooks/222/secret-token",
                Some(&serde_json::json!({"content": "x"})),
                &options,
            )
            .unwrap();
        assert_eq!(response.status, 204);
        assert_eq!(response.body, "");
        let req = recorded_text(&recorded, 0);
        assert!(!req.contains("Authorization:"), "{req}");
    }

    #[test]
    fn invalid_requests_rejected_locally() {
        // Port 1 tidak terhubung: error harus InvalidRequest, bukan
        // Transport, membuktikan penolakan sebelum jaringan.
        let client = client("http://127.0.0.1:1");
        for path in ["users/@me", "/users/@me x", "/a#frag", "/a\\b", ""] {
            let err = client.request(Method::Get, path, None).unwrap_err();
            assert!(matches!(err, RestError::InvalidRequest(_)), "{path}: {err}");
        }
        let bad_bearer = RequestOptions::new().bearer("token dengan spasi");
        assert!(matches!(
            client
                .request_with_options(Method::Get, "/users/@me", None, &bad_bearer)
                .unwrap_err(),
            RestError::InvalidRequest(_)
        ));
        let override_header = RequestOptions::new().header("Authorization", "Bot lain");
        assert!(matches!(
            client
                .request_with_options(Method::Get, "/users/@me", None, &override_header)
                .unwrap_err(),
            RestError::InvalidRequest(_)
        ));
        let crlf_header = RequestOptions::new().header("X-Test", "a\r\nInjected: 1");
        assert!(matches!(
            client
                .request_with_options(Method::Get, "/users/@me", None, &crlf_header)
                .unwrap_err(),
            RestError::InvalidRequest(_)
        ));
        assert!(matches!(
            Method::parse("get").unwrap_err(),
            RestError::InvalidRequest(_)
        ));
        assert_eq!(Method::parse("PATCH").unwrap(), Method::Patch);
        // Token bot kosong + auth Bot ditolak; base URL buruk ditolak.
        let no_token = RestClient::with_base_url("http://127.0.0.1:1", "").unwrap();
        assert!(matches!(
            no_token.request(Method::Get, "/users/@me", None).unwrap_err(),
            RestError::InvalidRequest(_)
        ));
        for base in ["ftp://example.com", "http://", "http://h/?q=1", "example.com"] {
            assert!(
                RestClient::with_base_url(base, "tok").is_err(),
                "{base}"
            );
        }
    }

    #[test]
    fn rate_limit_429_retry_after_then_success() {
        let (base, recorded) = mock(vec![
            json_response(
                429,
                "Too Many Requests",
                "X-RateLimit-Bucket: hash123\r\nX-RateLimit-Scope: user\r\n",
                "{\"message\":\"rate limited\",\"retry_after\":0.01,\"global\":false}",
            ),
            json_response(200, "OK", "X-RateLimit-Bucket: hash123\r\n", "{\"ok\":true}"),
        ]);
        let client = client(&base);
        let started = Instant::now();
        let response = client
            .request(Method::Post, "/channels/111/messages", Some(&serde_json::json!({"content":"x"})))
            .unwrap();
        assert_eq!(response.status, 200);
        // retry_after 10 ms + buffer 100 ms paritas C++.
        assert!(started.elapsed() >= Duration::from_millis(90), "{:?}", started.elapsed());
        // Satu guard saja: lock() kedua dalam ekspresi yang sama
        // deadlock (Mutex tidak reentrant, guard pertama hidup
        // sampai akhir statement).
        let recorded = recorded.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        // Request diulang persis sama.
        assert_eq!(recorded[0], recorded[1]);
    }

    #[test]
    fn rate_limit_429_retry_after_header_fallback() {
        let (base, recorded) = mock(vec![
            json_response(
                429,
                "Too Many Requests",
                "Retry-After: 0.01\r\n",
                "{\"message\":\"rate limited\"}",
            ),
            json_response(200, "OK", "", "{\"ok\":true}"),
        ]);
        let client = client(&base);
        let response = client.request(Method::Get, "/users/@me", None).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(recorded.lock().unwrap().len(), 2);
    }

    #[test]
    fn rate_limit_429_exhausted_returns_response_and_maps_error() {
        let body = "{\"message\":\"rate limited\",\"retry_after\":0.01,\"global\":true}";
        let (base, recorded) = mock(vec![
            json_response(429, "Too Many Requests", "", body),
            json_response(429, "Too Many Requests", "", body),
        ]);
        let client = RestClient::from_config(
            RestConfig {
                base_url: base,
                max_429_retries: 1,
                ..RestConfig::default()
            },
            "BotToken.abc",
        )
        .unwrap();
        // Semantik C++: 429 sesudah retry habis sampai ke pemanggil.
        let response = client.request(Method::Get, "/users/@me", None).unwrap();
        assert_eq!(response.status, 429);
        assert_eq!(recorded.lock().unwrap().len(), 2);
        assert_eq!(
            response.api_error().unwrap().kind(),
            ApiErrorKind::RateLimited
        );

        // request_json memetakannya ke RestError::RateLimited.
        let (base, _recorded) = mock(vec![json_response(
            429,
            "Too Many Requests",
            "",
            body,
        )]);
        let client = RestClient::from_config(
            RestConfig {
                base_url: base,
                max_429_retries: 0,
                ..RestConfig::default()
            },
            "BotToken.abc",
        )
        .unwrap();
        let err = client
            .request_json(Method::Get, "/users/@me", None, &RequestOptions::default())
            .unwrap_err();
        match err {
            RestError::RateLimited {
                retry_after,
                global,
                ..
            } => {
                assert!(global);
                assert_eq!(retry_after, Duration::from_millis(10));
            }
            other => panic!("expected RateLimited, got {other:?}"),
        }
    }

    #[test]
    fn rate_limit_wait_cap_returns_error_without_resend() {
        let (base, recorded) = mock(vec![json_response(
            429,
            "Too Many Requests",
            "",
            "{\"retry_after\":30.0,\"global\":false}",
        )]);
        let client = RestClient::from_config(
            RestConfig {
                base_url: base,
                rate_limit_max_wait: Duration::from_millis(50),
                ..RestConfig::default()
            },
            "BotToken.abc",
        )
        .unwrap();
        let err = client.request(Method::Get, "/users/@me", None).unwrap_err();
        assert!(matches!(err, RestError::RateLimited { .. }), "{err}");
        assert_eq!(recorded.lock().unwrap().len(), 1);
    }

    #[test]
    fn bucket_preemptive_remaining_zero_delays_same_major_only() {
        let (base, recorded) = mock(vec![
            json_response(
                200,
                "OK",
                "X-RateLimit-Bucket: hash123\r\nX-RateLimit-Remaining: 0\r\n\
                 X-RateLimit-Reset-After: 0.05\r\n",
                "{}",
            ),
            json_response(200, "OK", "X-RateLimit-Bucket: hash123\r\n", "{}"),
            json_response(200, "OK", "X-RateLimit-Bucket: hash123\r\n", "{}"),
        ]);
        let client = client(&base);
        client
            .request(Method::Post, "/channels/111/messages", Some(&serde_json::json!({})))
            .unwrap();
        // Channel lain (major beda, bucket hash sama) tidak tertahan.
        let started = Instant::now();
        client
            .request(Method::Post, "/channels/222/messages", Some(&serde_json::json!({})))
            .unwrap();
        assert!(started.elapsed() < Duration::from_millis(100), "{:?}", started.elapsed());
        // Channel yang sama tertahan Reset-After 50 ms + buffer 100 ms.
        let started = Instant::now();
        client
            .request(Method::Post, "/channels/111/messages", Some(&serde_json::json!({})))
            .unwrap();
        assert!(started.elapsed() >= Duration::from_millis(120), "{:?}", started.elapsed());
        assert_eq!(recorded.lock().unwrap().len(), 3);
    }

    #[test]
    fn multipart_upload_with_payload_and_binary_file() {
        let (base, recorded) = mock(vec![json_response(200, "OK", "", "{\"id\":\"9\"}")]);
        let client = client(&base);
        let payload = serde_json::json!({"content": "dengan file"});
        let file_data: Vec<u8> = b"PNG\r\n\x00\x01binary----samp-discord-bukan-boundary".to_vec();
        let parts = vec![MultipartPart::file(
            "files[0]",
            "gambar.png",
            Some("image/png".to_string()),
            file_data.clone(),
        )];
        let response = client
            .request_multipart(
                Method::Post,
                "/channels/111/messages",
                Some(&payload),
                &parts,
                &RequestOptions::default(),
            )
            .unwrap();
        assert_eq!(response.status, 200);
        let raw = recorded.lock().unwrap()[0].clone();
        let head_end = find_bytes(&raw, b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
        let body = &raw[head_end + 4..];
        let boundary = head
            .lines()
            .find_map(|l| l.strip_prefix("Content-Type: multipart/form-data; boundary="))
            .expect("multipart content-type")
            .trim()
            .to_string();
        assert!(boundary.starts_with("----samp-discord-"), "{boundary}");
        assert!(head.contains("Authorization: Bot BotToken.abc-123_~\r\n"), "{head}");
        let body_text = String::from_utf8_lossy(body).into_owned();
        assert!(
            body_text.contains(&format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\n\
                 Content-Type: application/json\r\n\r\n{{\"content\":\"dengan file\"}}\r\n"
            )),
            "{body_text}"
        );
        assert!(
            body_text.contains(
                "Content-Disposition: form-data; name=\"files[0]\"; filename=\"gambar.png\"\r\n\
                 Content-Type: image/png\r\n\r\n"
            ),
            "{body_text}"
        );
        assert!(contains_bytes(body, &file_data));
        assert!(body_text.ends_with(&format!("\r\n--{boundary}--\r\n")), "{body_text}");
        // Content-Length persis panjang body (mock membaca
        // berdasarkannya). Header terakhir di slice head: CRLF
        // penutupnya bagian dari delimiter \r\n\r\n yang dibuang,
        // jadi tanpa \r\n di akhir.
        assert!(
            head.ends_with(&format!("Content-Length: {}", body.len())),
            "{head}"
        );
    }

    #[test]
    fn multipart_invalid_rejected_locally() {
        let client = client("http://127.0.0.1:1");
        let bad_name = vec![MultipartPart::file("files[0]\"", "a.png", None, vec![1])];
        assert!(matches!(
            client
                .request_multipart(Method::Post, "/channels/1/messages", None, &bad_name, &RequestOptions::default())
                .unwrap_err(),
            RestError::InvalidRequest(_)
        ));
        // payload_json ganda ambigu.
        let dup = vec![MultipartPart::field("payload_json", b"{}".to_vec())];
        assert!(matches!(
            client
                .request_multipart(
                    Method::Post,
                    "/channels/1/messages",
                    Some(&serde_json::json!({})),
                    &dup,
                    &RequestOptions::default()
                )
                .unwrap_err(),
            RestError::InvalidRequest(_)
        ));
        // Tanpa payload dan tanpa part.
        assert!(matches!(
            client
                .request_multipart(Method::Post, "/channels/1/messages", None, &[], &RequestOptions::default())
                .unwrap_err(),
            RestError::InvalidRequest(_)
        ));
    }

    #[test]
    fn error_mapping_status_code_message() {
        let body = "{\"code\":10003,\"message\":\"Unknown Channel\"}";
        let (base, _recorded) = mock(vec![
            json_response(404, "Not Found", "", body),
            json_response(404, "Not Found", "", body),
        ]);
        let client = client(&base);
        // request(): status+body apa adanya.
        let response = client
            .request(Method::Get, "/channels/999", None)
            .unwrap();
        assert_eq!(response.status, 404);
        let api_err = response.api_error().unwrap();
        assert_eq!(api_err.kind(), ApiErrorKind::NotFound);
        assert_eq!(api_err.code, Some(10003));
        assert_eq!(api_err.message.as_deref(), Some("Unknown Channel"));
        // request_json(): Err Api terstruktur.
        let err = client
            .request_json(Method::Get, "/channels/999", None, &RequestOptions::default())
            .unwrap_err();
        match err {
            RestError::Api(api) => {
                assert_eq!(api.status, 404);
                assert_eq!(api.code, Some(10003));
            }
            other => panic!("expected Api, got {other:?}"),
        }
        // Kategori lain dari status saja.
        for (status, kind) in [
            (401, ApiErrorKind::Unauthorized),
            (403, ApiErrorKind::Forbidden),
            (400, ApiErrorKind::Client),
            (503, ApiErrorKind::Server),
            (302, ApiErrorKind::Other),
        ] {
            let response = RestResponse {
                status,
                reason: String::new(),
                headers: vec![],
                body: String::new(),
            };
            assert_eq!(response.api_error().unwrap().kind(), kind, "{status}");
        }
    }

    #[test]
    fn chunked_response_decoded_and_redirect_not_followed() {
        let (base, _recorded) = mock(vec![
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
             5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\nX-Trailer: t\r\n\r\n"
                .to_string(),
            "HTTP/1.1 302 Found\r\nLocation: https://example.com/\r\n\
             Content-Length: 0\r\n\r\n"
                .to_string(),
        ]);
        let client = client(&base);
        let response = client.request(Method::Get, "/users/@me", None).unwrap();
        assert_eq!(response.body, "hello world");
        let response = client.request(Method::Get, "/users/@me", None).unwrap();
        assert_eq!(response.status, 302);
        assert_eq!(response.header("location"), Some("https://example.com/"));
    }

    #[test]
    fn server_error_retry_only_idempotent() {
        // GET 503 -> retry -> 200 (backoff C++ 1 dtk + jitter).
        let (base, recorded) = mock(vec![
            json_response(503, "Service Unavailable", "", "{\"message\":\"x\"}"),
            json_response(200, "OK", "", "{}"),
        ]);
        let client = client(&base);
        let response = client.request(Method::Get, "/users/@me", None).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(recorded.lock().unwrap().len(), 2);
        // POST 503 tidak dikirim ulang.
        let (base, recorded) = mock(vec![json_response(
            503,
            "Service Unavailable",
            "",
            "{\"message\":\"x\"}",
        )]);
        let client = self::client(&base);
        let response = client
            .request(Method::Post, "/channels/111/messages", Some(&serde_json::json!({})))
            .unwrap();
        assert_eq!(response.status, 503);
        assert_eq!(recorded.lock().unwrap().len(), 1);
    }

    #[test]
    fn transport_errors() {
        let client = RestClient::from_config(
            RestConfig {
                base_url: "http://127.0.0.1:1".to_string(),
                max_net_attempts: 1,
                ..RestConfig::default()
            },
            "BotToken.abc",
        )
        .unwrap();
        let err = client.request(Method::Get, "/users/@me", None).unwrap_err();
        assert!(matches!(err, RestError::Transport(_)), "{err}");

        // https ke server plain harus gagal TLS, bukan diam-diam turun.
        let (base, _recorded) = mock_with_timeout(
            vec![json_response(200, "OK", "", "{}")],
            Duration::from_millis(500),
        );
        let https = base.replacen("http://", "https://", 1);
        let client = RestClient::from_config(
            RestConfig {
                base_url: https,
                max_net_attempts: 1,
                timeout: Duration::from_secs(3),
                ..RestConfig::default()
            },
            "BotToken.abc",
        )
        .unwrap();
        let err = client.request(Method::Get, "/users/@me", None).unwrap_err();
        assert!(matches!(err, RestError::Transport(_)), "{err}");
    }

    #[test]
    fn route_key_templates_ids_and_tokens() {
        assert_eq!(
            rate_limit_route_key(Method::Post, "/api/v10/channels/111/messages/222?x=1"),
            "POST /channels/{channel_id}/messages/{id}"
        );
        assert_eq!(
            rate_limit_route_key(Method::Post, "/webhooks/333/rahasia-token/pesan"),
            "POST /webhooks/{webhook_id}/{token}/pesan"
        );
        assert_eq!(
            rate_limit_route_key(Method::Get, "/invites/kodeundangan"),
            "GET /invites/{token}"
        );
        assert_eq!(
            rate_limit_route_key(Method::Get, "/guilds/444/members/555"),
            "GET /guilds/{guild_id}/members/{id}"
        );
        let key = rate_limit_route_key(
            Method::Post,
            "/interactions/666/abcdefghijklmnopqrstuvwxyz0123456789/callback",
        );
        assert!(!key.contains("abcdefghijklmnopqrstuvwxyz"), "{key}");
        let (_, major) = route_info(Method::Post, "/channels/111/messages");
        assert_eq!(major, "channel_id=111");
    }

    #[test]
    fn parse_429_and_seconds_units() {
        let response = RestResponse {
            status: 429,
            reason: String::new(),
            headers: vec![("Retry-After".to_string(), "2".to_string())],
            body: "{\"retry_after\":0.25,\"global\":true}".to_string(),
        };
        // Body didahulukan atas header.
        assert_eq!(parse_429(&response), (Duration::from_millis(250), true));
        let response = RestResponse {
            status: 429,
            reason: String::new(),
            headers: vec![("X-RateLimit-Scope".to_string(), "global".to_string())],
            body: "bukan json".to_string(),
        };
        assert_eq!(parse_429(&response), (Duration::from_secs(1), true));
        assert_eq!(parse_seconds_clamped("0.5", 60.0), Some(Duration::from_millis(500)));
        assert_eq!(parse_seconds_clamped("999", 60.0), Some(Duration::from_secs(60)));
        assert_eq!(parse_seconds_clamped("1 detik", 60.0), None);
        assert_eq!(url_encode("a b~c/d"), "a%20b~c%2Fd");
    }
}
