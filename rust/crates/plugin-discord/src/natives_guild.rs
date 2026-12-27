//! Native domain guild (96) + member (45) + role (36) = 177 native
//! `DCC_`, port 1:1 dari plugin C++ Farhan (`natives.cpp`,
//! `natives_guild.cpp`, `natives_member.cpp`, scheduled-event di
//! `natives_automod.cpp`, `DCC_UpdateVoiceState` di
//! `natives_emoji.cpp`, `DCC_RequestGuildMembers` di
//! `natives_interaction.cpp`, `DCC_FetchGuildWidgetPng` di
//! `natives_message.cpp`, logika legacy di `Guild.cpp`).
//! Signature Pawn persis `.inc` 0.3.9 (QA-LEDGER domain
//! guild/member/role); token sig ABI: `i` cell, `s` string masuk,
//! `S` string keluar (mengonsumsi dest+max_size), `A` array keluar
//! (dest+max_size), `r` reference, `v` variadic callback.
//!
//! Kontrak `crate::ctx` yang dipakai file ini (integrator yang
//! menyediakan `ctx.rs`):
//! - `Shared = Arc<Mutex<Inner>>`, `Inner { cache: Cache, .. }`
//!   (field lain: rest/token/intents/ready/bot_id/application_id/
//!   gateway_url/presence_status/activity/embeds/components/
//!   modals/commands — tidak disentuh file ini selain `cache`).
//! - `reg(host: &Host, name: &str, sig: &str, state: &Shared,
//!   closure: impl Fn(&mut NativeCall, &Shared) -> i32 + Send +
//!   Sync + 'static)` — mendaftarkan satu native.
//! - `write_str(call: &mut NativeCall, idx: usize, s: &str)` —
//!   tulis string keluar di indeks token `idx` (return diabaikan).
//! - `snowflake_ok(s: &str) -> bool`.
//! - `rest_async(host: Host, state: &Shared, method: &str,
//!   path: String, body: Option<serde_json::Value>,
//!   callback: &str, format: &str, extra: Vec<Value>,
//!   on_done: impl Fn(&mut Inner, i32, &str) + Send + 'static)
//!   -> i32` — antre request REST; `1` = ter-antre, `0` = argumen
//!   invalid/tidak ter-antre (tanpa callback). Callback Pawn
//!   dipanggil `(status, body, extra...)` sesuai `format`;
//!   `on_done(inner, status, body)` jalan di main thread sebelum
//!   callback (untuk update cache, sama seperti hook C++).
//!
//! Catatan batas kontrak saat ini:
//! - `audit_reason` divalidasi seperti C++ tapi TIDAK diteruskan:
//!   `rest_async` tidak punya parameter audit/header. Integrator
//!   perlu menambahkannya agar `X-Audit-Log-Reason` terkirim.
//! - Varargs callback `s`/`a` (string/array) tidak bisa dibaca
//!   dari `NativeCall` ABI v1 (variadic datang sebagai cell alamat
//!   Pawn); yang diteruskan cell/float/bool apa adanya, `s`/`a`
//!   jadi string/array kosong. Butuh dukungan host/ctx.
//! - `DCC_UpdateVoiceState` + `DCC_RequestGuildMembers` mengirim
//!   payload gateway op 4/op 8 (lihat `voice_state_payload` /
//!   `request_members_payload`) lewat
//!   `crate::transport::send_gateway_payload`; return 1 bila
//!   terantre ke transport, 0 bila argumen invalid / gateway
//!   belum jalan (C++ `QueueNormalPayload` mengembalikan true
//!   sesudah antre walau belum Ready lalu membuangnya; di sini
//!   transport yang belum jalan = 0, tidak pura-pura terkirim).
//! - Alias `DCC_GetRoleColour` didaftarkan ke implementasi yang
//!   sama dengan `DCC_GetRoleColor` agar hitungan registrasi 177
//!   (di `.inc` alias memang menumpang native target).

use crate::cache::{Cache, Guild, Member, Role};
use crate::ctx::{reg, rest_async, snowflake_ok, write_str, Inner, Shared};
use samp_plugin_sdk::{Host, NativeCall, Value};
use serde_json::{json, Map, Value as Json};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::MutexGuard;

/// Handle role hasil `DCC_CreateGuildRole` terakhir yang selesai
/// (C++ `GuildManager::m_CreatedRoleId`, di-set selama callback
/// create jalan; di sini disimpan sampai create berikutnya).
/// `Inner` kontrak tidak punya field ini, jadi slot statis file.
static CREATED_ROLE: AtomicI32 = AtomicI32::new(0);

const MAX_GUILD_OPTIONS: usize = 256 * 1024; // kMaxOptionsJson C++
const MAX_MEMBER_OPTIONS: usize = 1024 * 1024; // kMaxOptionsLength C++
const MAX_AUDIT_REASON: usize = 512;

// ---------------------------------------------------------------------------
// Helper dasar
// ---------------------------------------------------------------------------

fn lock(state: &Shared) -> MutexGuard<'_, Inner> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn has_control(s: &str) -> bool {
    s.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f)
}

/// `ValidText` C++: panjang byte <= max, tanpa control char.
fn text_ok(s: &str, max: usize, allow_empty: bool) -> bool {
    (allow_empty || !s.is_empty()) && s.len() <= max && !has_control(s)
}

fn audit_ok(s: &str) -> bool {
    s.len() <= MAX_AUDIT_REASON && !has_control(s)
}

/// Kode template/invite C++ `ValidCode`: 1..=64, [A-Za-z0-9_-].
fn code_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `ValidTimestamp` C++ (incident actions): bentuk longgar 20..=35.
fn timestamp_ok(s: &str) -> bool {
    (20..=35).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b':' | b'.' | b'+' | b'T' | b'Z'))
}

/// ISO8601 ketat bentuk `YYYY-MM-DDTHH:MM:SS(.fff)?(Z|+HH:MM)`
/// (helper member/automod C++).
fn iso8601_ok(s: &str) -> bool {
    let b = s.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(|c| c.is_ascii_digit());
    if s.len() < 20
        || !(0..4).all(digit)
        || b[4] != b'-'
        || !digit(5)
        || !digit(6)
        || b[7] != b'-'
        || !digit(8)
        || !digit(9)
        || b[10] != b'T'
        || !digit(11)
        || !digit(12)
        || b[13] != b':'
        || !digit(14)
        || !digit(15)
        || b[16] != b':'
        || !digit(17)
        || !digit(18)
    {
        return false;
    }
    let mut i = 19;
    if b.get(i) == Some(&b'.') {
        i += 1;
        if !digit(i) {
            return false;
        }
        while digit(i) {
            i += 1;
        }
    }
    if b.get(i) == Some(&b'Z') {
        return i + 1 == s.len();
    }
    i + 6 == s.len()
        && matches!(b.get(i), Some(b'+') | Some(b'-'))
        && digit(i + 1)
        && digit(i + 2)
        && b[i + 3] == b':'
        && digit(i + 4)
        && digit(i + 5)
}

fn data_uri_ok(s: &str) -> bool {
    let prefixes = [
        "data:image/png;base64,",
        "data:image/jpeg;base64,",
        "data:image/gif;base64,",
        "data:image/webp;base64,",
    ];
    let Some(prefix) = prefixes.iter().find(|p| s.starts_with(**p)) else {
        return false;
    };
    let rest = &s[prefix.len()..];
    !rest.is_empty()
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

fn opt_snowflake_ok(s: &str) -> bool {
    s.is_empty() || snowflake_ok(s)
}

/// Daftar role prune: CSV snowflake, maks 100 (C++ `ValidRoleList`).
fn parse_role_list(s: &str) -> Option<Vec<String>> {
    if s.is_empty() {
        return Some(Vec::new());
    }
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() > 100 || !parts.iter().all(|p| snowflake_ok(p)) {
        return None;
    }
    Some(parts.iter().map(|p| p.to_string()).collect())
}

/// Percent-encode nilai query (RFC 3986 unreserved dibiarkan).
fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn query(pairs: &[(&str, String)]) -> String {
    let mut out = String::new();
    for (k, v) in pairs {
        out.push(if out.is_empty() { '?' } else { '&' });
        out.push_str(k);
        out.push('=');
        out.push_str(&url_encode(v));
    }
    out
}

fn split_u64(v: u64) -> (i32, i32) {
    ((v & 0xffff_ffff) as u32 as i32, (v >> 32) as u32 as i32)
}

// ---------------------------------------------------------------------------
// CDN URL (dcc_cdn di Guild.cpp)
// ---------------------------------------------------------------------------

fn image_hash_ok(hash: &str) -> bool {
    !hash.is_empty()
        && hash.len() <= 128
        && hash.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// `BuildImageUrl` C++: format "" = gif bila hash animasi (`a_`),
/// selain itu png; size 0 atau pangkat dua 16..=4096; webp animasi
/// menambah `animated=true`.
fn cdn_url(path: &str, hash: &str, format: &str, size: i32) -> Option<String> {
    if path.is_empty()
        || !image_hash_ok(hash)
        || !(size == 0 || (16..=4096).contains(&size) && (size & (size - 1)) == 0)
    {
        return None;
    }
    let animated = hash.len() > 2 && hash.starts_with("a_");
    let ext = if format.is_empty() {
        if animated {
            "gif"
        } else {
            "png"
        }
    } else if matches!(format, "png" | "jpg" | "webp" | "gif") {
        format
    } else {
        return None;
    };
    let mut url = format!("https://cdn.discordapp.com/{path}.{ext}");
    let mut sep = '?';
    if size != 0 {
        url.push_str(&format!("?size={size}"));
        sep = '&';
    }
    if ext == "webp" && animated {
        url.push_str(&format!("{sep}animated=true"));
    }
    Some(url)
}

/// Avatar default: akun migrasi `(id >> 22) % 6`, legacy
/// `discriminator % 5` (Guild.cpp `DefaultAvatarIndex`).
fn default_avatar_url(user_id: &str, discriminator: &str) -> Option<String> {
    let id: u64 = user_id.parse().ok().filter(|v| *v != 0)?;
    let index = if discriminator.is_empty() || discriminator == "0" {
        (id >> 22) % 6
    } else {
        discriminator.parse::<u64>().ok()? % 5
    };
    Some(format!(
        "https://cdn.discordapp.com/embed/avatars/{index}.png"
    ))
}

fn widget_png_url(guild_id: &str, style: &str) -> Option<String> {
    if !snowflake_ok(guild_id)
        || !(style.is_empty()
            || matches!(
                style,
                "shield" | "banner1" | "banner2" | "banner3" | "banner4"
            ))
    {
        return None;
    }
    let mut url = format!("https://discord.com/api/guilds/{guild_id}/widget.png");
    if !style.is_empty() {
        url.push_str(&format!("?style={style}"));
    }
    Some(url)
}

// ---------------------------------------------------------------------------
// options_json (whitelist field, seperti ParseOptions C++)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// String guild-flavor: hanya tipe (tanpa cek isi).
    GStr,
    /// String-or-null guild-flavor: hanya tipe.
    GNullable,
    /// String member-flavor: tanpa control, maks `max` byte (0 = bebas).
    Str,
    StrNull,
    Bool,
    Int,
    UInt,
    SnowNull,
    SnowArray,
    Permissions,
    DataUriNull,
    IsoNull,
    Array,
}

fn kind_ok(kind: Kind, max: usize, v: &Json) -> bool {
    match kind {
        Kind::GStr => v.is_string(),
        Kind::GNullable => v.is_string() || v.is_null(),
        Kind::Str => v
            .as_str()
            .is_some_and(|s| !has_control(s) && (max == 0 || s.len() <= max)),
        Kind::StrNull => {
            v.is_null()
                || v.as_str()
                    .is_some_and(|s| !has_control(s) && (max == 0 || s.len() <= max))
        }
        Kind::Bool => v.is_boolean(),
        Kind::Int => v.is_i64() || v.is_u64(),
        Kind::UInt => v.as_u64().is_some() || v.as_i64().is_some_and(|n| n >= 0),
        Kind::SnowNull => v.is_null() || v.as_str().is_some_and(snowflake_ok),
        Kind::SnowArray => v.as_array().is_some_and(|a| {
            a.len() <= 250 && a.iter().all(|e| e.as_str().is_some_and(snowflake_ok))
        }),
        Kind::Permissions => v.as_str().is_some_and(|s| {
            !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u64>().is_ok()
        }),
        Kind::DataUriNull => v.is_null() || v.as_str().is_some_and(data_uri_ok),
        Kind::IsoNull => v.is_null() || v.as_str().is_some_and(iso8601_ok),
        Kind::Array => v.is_array(),
    }
}

/// Parse + validasi options_json. `""` = `{}` bila `allow_empty`;
/// key tak dikenal / tipe salah / objek kosong (bila tidak
/// allow_empty) ditolak, persis C++.
fn parse_options(
    text: &str,
    specs: &[(&str, Kind, usize)],
    allow_empty: bool,
    max_bytes: usize,
) -> Option<Json> {
    if text.is_empty() {
        return allow_empty.then(|| Json::Object(Map::new()));
    }
    if text.len() > max_bytes {
        return None;
    }
    let parsed: Json = serde_json::from_str(text).ok()?;
    let obj = parsed.as_object()?;
    if obj.is_empty() && !allow_empty {
        return None;
    }
    for (key, value) in obj {
        let spec = specs.iter().find(|(name, _, _)| name == key)?;
        if !kind_ok(spec.1, spec.2, value) {
            return None;
        }
    }
    Some(parsed)
}

/// `ParseRoleOptions` C++ (create allow_empty, modify tidak).
fn parse_role_options(text: &str, allow_empty: bool) -> Option<Json> {
    let options = parse_options(
        text,
        &[
            ("name", Kind::Str, 100),
            ("permissions", Kind::Permissions, 0),
            ("color", Kind::Int, 0),
            ("hoist", Kind::Bool, 0),
            ("mentionable", Kind::Bool, 0),
            ("icon", Kind::DataUriNull, 0),
            ("unicode_emoji", Kind::StrNull, 32),
        ],
        allow_empty,
        MAX_MEMBER_OPTIONS,
    )?;
    if let Some(color) = options.get("color") {
        if !color.is_null() {
            let c = color.as_i64()?;
            if !(0..=0xff_ffff).contains(&c) {
                return None;
            }
        }
    }
    if options
        .get("name")
        .and_then(Json::as_str)
        .is_some_and(|n| n.is_empty())
    {
        return None;
    }
    Some(options)
}

// ---------------------------------------------------------------------------
// Getter cache (handle di argumen 0; member: guild 0 + user 1)
// ---------------------------------------------------------------------------

fn guild_str(
    call: &mut NativeCall,
    state: &Shared,
    dest: usize,
    f: impl Fn(&Guild) -> &str,
) -> i32 {
    let value = {
        let inner = lock(state);
        match inner.cache.guild(call.cell(0)) {
            Some(g) => f(g).to_string(),
            None => return 0,
        }
    };
    let _ = write_str(call, dest, &value);
    1
}

fn guild_int(call: &mut NativeCall, state: &Shared, dest: usize, f: impl Fn(&Guild) -> i64) -> i32 {
    let value = {
        let inner = lock(state);
        match inner.cache.guild(call.cell(0)) {
            Some(g) => f(g),
            None => return 0,
        }
    };
    call.write_ref(dest, value as i32) as i32
}

fn role_str(call: &mut NativeCall, state: &Shared, dest: usize, f: impl Fn(&Role) -> &str) -> i32 {
    let value = {
        let inner = lock(state);
        match inner.cache.role(call.cell(0)) {
            Some(r) => f(r).to_string(),
            None => return 0,
        }
    };
    let _ = write_str(call, dest, &value);
    1
}

fn role_int(call: &mut NativeCall, state: &Shared, dest: usize, f: impl Fn(&Role) -> i64) -> i32 {
    let value = {
        let inner = lock(state);
        match inner.cache.role(call.cell(0)) {
            Some(r) => f(r),
            None => return 0,
        }
    };
    call.write_ref(dest, value as i32) as i32
}

fn member_str(
    call: &mut NativeCall,
    state: &Shared,
    dest: usize,
    f: impl Fn(&Member) -> &str,
) -> i32 {
    let value = {
        let inner = lock(state);
        match inner.cache.member(call.cell(0), call.cell(1)) {
            Some(m) => f(m).to_string(),
            None => return 0,
        }
    };
    let _ = write_str(call, dest, &value);
    1
}

fn member_int(
    call: &mut NativeCall,
    state: &Shared,
    dest: usize,
    f: impl Fn(&Member) -> i64,
) -> i32 {
    let value = {
        let inner = lock(state);
        match inner.cache.member(call.cell(0), call.cell(1)) {
            Some(m) => f(m),
            None => return 0,
        }
    };
    call.write_ref(dest, value as i32) as i32
}

/// Snowflake guild+user dari handle ter-cache (legacy natives).
fn guild_user_ids(state: &Shared, guild: i32, user: i32) -> Option<(String, String, bool)> {
    let inner = lock(state);
    let g = inner.cache.guild(guild)?;
    let u = inner.cache.user(user)?;
    let is_member = g.member(user).is_some();
    Some((g.id.clone(), u.id.clone(), is_member))
}

fn guild_role_ids(state: &Shared, guild: i32, role: i32) -> Option<(String, String)> {
    let inner = lock(state);
    Some((
        inner.cache.guild(guild)?.id.clone(),
        inner.cache.role(role)?.id.clone(),
    ))
}

// ---------------------------------------------------------------------------
// REST async + hook cache
// ---------------------------------------------------------------------------

/// Extra varargs callback dari format (`d/i/b` cell, `f` float;
/// `s`/`a` tidak terbaca dari ABI v1 — lihat catatan modul).
fn extras(call: &NativeCall, format: &str, start: usize) -> Vec<Value> {
    format
        .chars()
        .enumerate()
        .map(|(i, c)| match c {
            'f' => Value::Float(call.float(start + i)),
            's' => Value::Str(call.string(start + i)),
            'a' => Value::Array(call.array(start + i)),
            _ => Value::Cell(call.cell(start + i)),
        })
        .collect()
}

/// Request async dengan callback/format/varargs di indeks `cb`.
#[allow(clippy::too_many_arguments)]
fn rest_cb(
    call: &mut NativeCall,
    state: &Shared,
    method: &str,
    path: String,
    body: Option<Json>,
    cb: usize,
    on_done: impl Fn(&mut Inner, i32, &str) + Send + 'static,
) -> i32 {
    let callback = call.string(cb);
    let format = call.string(cb + 1);
    let extra = extras(call, &format, cb + 2);
    let Ok(method) = crate::rest::Method::parse(method) else {
        return 0;
    };
    rest_async(
        &call.host(),
        state,
        method,
        path,
        body,
        callback,
        format,
        extra,
        move |inner, resp| on_done(inner, resp.status as i32, &resp.body.clone().as_str()),
    )
}

/// Request legacy tanpa callback (fire-and-forget ala Guild.cpp);
/// native legacy tetap return 1 sesudah validasi cache.
fn rest_legacy(
    call: &mut NativeCall,
    state: &Shared,
    method: &str,
    path: String,
    body: Option<Json>,
) -> i32 {
    if let Ok(method) = crate::rest::Method::parse(method) {
        let _ = rest_async(
            &call.host(),
            state,
            method,
            path,
            body,
            String::new(),
            String::new(),
            Vec::new(),
            |_: &mut Inner, _: &crate::rest::RestResponse| {},
        );
    }
    1
}

fn ok_status(status: i32) -> bool {
    (200..300).contains(&status)
}

fn parse_body(body: &str) -> Option<Json> {
    serde_json::from_str(body).ok()
}

/// Hook: objek guild -> upsert cache.
fn hook_guild() -> impl Fn(&mut Inner, i32, &str) + Send {
    |inner, status, body| {
        if ok_status(status) {
            if let Some(v) = parse_body(body) {
                inner.cache.upsert_guild(&v);
            }
        }
    }
}

/// Hook: objek role -> upsert + relasi guild.
fn hook_role(guild_id: String) -> impl Fn(&mut Inner, i32, &str) + Send {
    move |inner, status, body| {
        if ok_status(status) {
            if let Some(v) = parse_body(body) {
                let guild = inner.cache.guild_handle(&guild_id);
                inner.cache.upsert_role(&v, guild);
            }
        }
    }
}

/// Hook: array role -> upsert semua.
fn hook_role_list(guild_id: String) -> impl Fn(&mut Inner, i32, &str) + Send {
    move |inner, status, body| {
        if ok_status(status) {
            if let Some(Json::Array(roles)) = parse_body(body) {
                let guild = inner.cache.guild_handle(&guild_id);
                for role in &roles {
                    inner.cache.upsert_role(role, guild);
                }
            }
        }
    }
}

/// Hook: objek member -> upsert (guild harus ter-cache; bila belum,
/// buat entri guild minimal dari snowflake agar member tersimpan —
/// C++ CacheHook::Member juga meng-cache member guild tak dikenal
/// lewat GuildManager).
fn hook_member(guild_id: String) -> impl Fn(&mut Inner, i32, &str) + Send {
    move |inner, status, body| {
        if ok_status(status) {
            if let Some(v) = parse_body(body) {
                upsert_member_json(&mut inner.cache, &guild_id, &v);
            }
        }
    }
}

fn hook_member_list(guild_id: String) -> impl Fn(&mut Inner, i32, &str) + Send {
    move |inner, status, body| {
        if ok_status(status) {
            if let Some(Json::Array(members)) = parse_body(body) {
                for member in &members {
                    upsert_member_json(&mut inner.cache, &guild_id, member);
                }
            }
        }
    }
}

fn upsert_member_json(cache: &mut Cache, guild_id: &str, member: &Json) {
    let mut guild = cache.guild_handle(guild_id);
    if guild == 0 {
        guild = cache.upsert_guild(&json!({ "id": guild_id }));
    }
    if guild != 0 {
        cache.upsert_member(guild, member);
    }
}

/// Payload gateway op 4 (UpdateVoiceState).
fn voice_state_payload(
    guild_id: &str,
    channel_id: &str,
    self_mute: bool,
    self_deaf: bool,
) -> Option<Json> {
    if !snowflake_ok(guild_id) || !opt_snowflake_ok(channel_id) {
        return None;
    }
    Some(json!({
        "op": 4,
        "d": {
            "guild_id": guild_id,
            "channel_id": if channel_id.is_empty() { Json::Null } else { json!(channel_id) },
            "self_mute": self_mute,
            "self_deaf": self_deaf,
        }
    }))
}

/// Payload gateway op 8 (RequestGuildMembers), validasi C++
/// WebSocket::RequestGuildMembersEx: limit >= 0, nonce <= 32 byte,
/// user_ids maks 100 snowflake.
fn request_members_payload(
    guild_id: &str,
    query_text: &str,
    limit: i32,
    presences: bool,
    nonce: &str,
    user_ids: &[String],
) -> Option<Json> {
    if !snowflake_ok(guild_id)
        || limit < 0
        || nonce.len() > 32
        || user_ids.len() > 100
        || !user_ids.iter().all(|id| snowflake_ok(id))
    {
        return None;
    }
    let mut d = Map::new();
    d.insert("guild_id".into(), json!(guild_id));
    if user_ids.is_empty() {
        d.insert("query".into(), json!(query_text));
        d.insert("limit".into(), json!(limit));
    } else {
        d.insert("user_ids".into(), json!(user_ids));
    }
    // C++ RequestGuildMembersEx + gateway.rs selalu menyertakan
    // presences (true maupun false).
    d.insert("presences".into(), json!(presences));
    if !nonce.is_empty() {
        d.insert("nonce".into(), json!(nonce));
    }
    Some(json!({ "op": 8, "d": d }))
}

// ---------------------------------------------------------------------------
// Scheduled event payload (natives_automod.cpp)
// ---------------------------------------------------------------------------

fn entity_metadata(text: &str) -> Option<Json> {
    if text.len() > MAX_MEMBER_OPTIONS {
        return None;
    }
    let parsed = parse_body(text)?;
    let obj = parsed.as_object()?;
    if obj.keys().any(|k| k != "location") {
        return None;
    }
    let location = obj.get("location")?.as_str()?;
    if !text_ok(location, 100, false) {
        return None;
    }
    Some(parsed)
}

fn recurrence_rule(text: &str) -> Option<Json> {
    if text.len() > MAX_MEMBER_OPTIONS {
        return None;
    }
    let parsed = parse_body(text)?;
    let obj = parsed.as_object()?;
    if obj.is_empty() {
        return None;
    }
    for (key, value) in obj {
        let valid = match key.as_str() {
            "start" | "end" => value.is_null() || value.as_str().is_some_and(iso8601_ok),
            "frequency" => value.as_i64().is_some_and(|n| (0..=3).contains(&n)),
            "interval" | "count" => {
                value.is_null() || value.as_i64().is_some_and(|n| (1..=100000).contains(&n))
            }
            "by_weekday" | "by_month" | "by_month_day" | "by_year_day" => {
                value.is_null()
                    || value.as_array().is_some_and(|a| {
                        a.len() <= 366 && a.iter().all(|e| e.is_i64() || e.is_u64())
                    })
            }
            "by_n_weekday" => {
                value.is_null()
                    || value
                        .as_array()
                        .is_some_and(|a| a.len() <= 366 && a.iter().all(|e| e.is_object()))
            }
            _ => false,
        };
        if !valid {
            return None;
        }
    }
    Some(parsed)
}

#[allow(clippy::too_many_arguments)]
fn scheduled_create_payload(
    guild_id: &str,
    channel_id: &str,
    name: &str,
    description: &str,
    start_time: &str,
    end_time: &str,
    privacy_level: i32,
    entity_type: i32,
    entity_metadata_json: &str,
    image: &str,
    recurrence_json: &str,
) -> Option<Json> {
    if !snowflake_ok(guild_id)
        || !text_ok(name, 100, false)
        || !text_ok(description, 1000, true)
        || !iso8601_ok(start_time)
        || privacy_level != 2
        || !(1..=3).contains(&entity_type)
        || (!end_time.is_empty() && !iso8601_ok(end_time))
        || (!image.is_empty() && !data_uri_ok(image))
    {
        return None;
    }
    let mut payload = json!({
        "name": name,
        "scheduled_start_time": start_time,
        "privacy_level": privacy_level,
        "entity_type": entity_type,
    });
    if !description.is_empty() {
        payload["description"] = json!(description);
    }
    if !end_time.is_empty() {
        payload["scheduled_end_time"] = json!(end_time);
    }
    if !image.is_empty() {
        payload["image"] = json!(image);
    }
    if entity_type == 3 {
        // EXTERNAL: tanpa channel, wajib end_time + metadata lokasi.
        if !channel_id.is_empty() || end_time.is_empty() || entity_metadata_json.is_empty() {
            return None;
        }
        payload["channel_id"] = Json::Null;
        payload["entity_metadata"] = entity_metadata(entity_metadata_json)?;
    } else {
        if !snowflake_ok(channel_id) || !entity_metadata_json.is_empty() {
            return None;
        }
        payload["channel_id"] = json!(channel_id);
        payload["entity_metadata"] = Json::Null;
    }
    if !recurrence_json.is_empty() {
        payload["recurrence_rule"] = recurrence_rule(recurrence_json)?;
    }
    Some(payload)
}

#[allow(clippy::too_many_arguments)]
fn scheduled_modify_payload(
    channel_id: &str,
    name: &str,
    description: &str,
    start_time: &str,
    end_time: &str,
    privacy_level: i32,
    entity_type: i32,
    entity_metadata_json: &str,
    status: i32,
    image: &str,
    recurrence_json: &str,
) -> Option<Json> {
    // Sentinel C++: "" = tak berubah, "-" = null-kan, -1 = tak berubah.
    let opt_range = |v: i32, lo: i32, hi: i32| v == -1 || (lo..=hi).contains(&v);
    if !opt_range(privacy_level, 2, 2)
        || !opt_range(entity_type, 1, 3)
        || !opt_range(status, 1, 4)
        || (!name.is_empty() && !text_ok(name, 100, false))
        || (!description.is_empty() && description != "-" && !text_ok(description, 1000, false))
        || (!start_time.is_empty() && !iso8601_ok(start_time))
        || (!end_time.is_empty() && end_time != "-" && !iso8601_ok(end_time))
        || (!image.is_empty() && image != "-" && !data_uri_ok(image))
        || (!channel_id.is_empty() && channel_id != "-" && !snowflake_ok(channel_id))
    {
        return None;
    }
    if entity_type == 3
        && (channel_id != "-"
            || end_time.is_empty()
            || end_time == "-"
            || entity_metadata_json.is_empty()
            || entity_metadata_json == "null")
    {
        return None;
    }
    if (entity_type == 1 || entity_type == 2)
        && !entity_metadata_json.is_empty()
        && entity_metadata_json != "null"
    {
        return None;
    }
    let mut payload = Map::new();
    if channel_id == "-" {
        payload.insert("channel_id".into(), Json::Null);
    } else if !channel_id.is_empty() {
        payload.insert("channel_id".into(), json!(channel_id));
    }
    if !name.is_empty() {
        payload.insert("name".into(), json!(name));
    }
    if description == "-" {
        payload.insert("description".into(), Json::Null);
    } else if !description.is_empty() {
        payload.insert("description".into(), json!(description));
    }
    if !start_time.is_empty() {
        payload.insert("scheduled_start_time".into(), json!(start_time));
    }
    if end_time == "-" {
        payload.insert("scheduled_end_time".into(), Json::Null);
    } else if !end_time.is_empty() {
        payload.insert("scheduled_end_time".into(), json!(end_time));
    }
    if privacy_level != -1 {
        payload.insert("privacy_level".into(), json!(privacy_level));
    }
    if entity_type != -1 {
        payload.insert("entity_type".into(), json!(entity_type));
    }
    if entity_metadata_json == "null" {
        payload.insert("entity_metadata".into(), Json::Null);
    } else if !entity_metadata_json.is_empty() {
        payload.insert(
            "entity_metadata".into(),
            entity_metadata(entity_metadata_json)?,
        );
    }
    if status != -1 {
        payload.insert("status".into(), json!(status));
    }
    if image == "-" {
        payload.insert("image".into(), Json::Null);
    } else if !image.is_empty() {
        payload.insert("image".into(), json!(image));
    }
    if recurrence_json == "null" {
        payload.insert("recurrence_rule".into(), Json::Null);
    } else if !recurrence_json.is_empty() {
        payload.insert("recurrence_rule".into(), recurrence_rule(recurrence_json)?);
    }
    if payload.is_empty() {
        return None;
    }
    Some(Json::Object(payload))
}

/// 177 nama native yang didaftarkan [`register`] (urutan ledger:
/// role 36, guild 96, member 45).
pub const NATIVE_NAMES: [&str; 177] = [
    "DCC_FindRoleByName",
    "DCC_FindRoleById",
    "DCC_GetRoleId",
    "DCC_GetRoleName",
    "DCC_GetRoleColor",
    "DCC_GetRoleColour",
    "DCC_GetRolePermissions",
    "DCC_IsRoleHoist",
    "DCC_GetRolePosition",
    "DCC_IsRoleMentionable",
    "DCC_GetGuildRole",
    "DCC_GetGuildRoleCount",
    "DCC_SetGuildRolePosition",
    "DCC_SetGuildRoleName",
    "DCC_SetGuildRolePermissions",
    "DCC_SetGuildRoleColor",
    "DCC_SetGuildRoleHoist",
    "DCC_SetGuildRoleMentionable",
    "DCC_CreateGuildRole",
    "DCC_GetCreatedGuildRole",
    "DCC_DeleteGuildRole",
    "DCC_FetchGuildRolePermissions",
    "DCC_ListGuildRoles",
    "DCC_FetchGuildRole",
    "DCC_CreateGuildRoleEx",
    "DCC_ModifyGuildRole",
    "DCC_DeleteGuildRoleById",
    "DCC_ModifyGuildRolePositions",
    "DCC_GetGuildRoleMemberCounts",
    "DCC_IsRoleManaged",
    "DCC_GetRoleIcon",
    "DCC_GetRoleUnicodeEmoji",
    "DCC_GetRoleFlags",
    "DCC_GetRoleTags",
    "DCC_GetRoleIconCdnUrl",
    "DCC_GetCachedRoleIconUrl",
    "DCC_FindGuildByName",
    "DCC_FindGuildById",
    "DCC_GetGuildId",
    "DCC_GetGuildName",
    "DCC_GetGuildOwnerId",
    "DCC_GetAllGuilds",
    "DCC_SetGuildName",
    "DCC_CreateGuildMemberBan",
    "DCC_RemoveGuildMemberBan",
    "DCC_CreateGuild",
    "DCC_FetchGuild",
    "DCC_ModifyGuild",
    "DCC_DeleteGuild",
    "DCC_FetchGuildPreview",
    "DCC_FetchGuildBans",
    "DCC_FetchGuildBan",
    "DCC_CreateGuildBan",
    "DCC_RemoveGuildBan",
    "DCC_BulkBanGuildMembers",
    "DCC_FetchGuildPruneCount",
    "DCC_BeginGuildPrune",
    "DCC_FetchGuildVanityUrl",
    "DCC_FetchGuildWidget",
    "DCC_ModifyGuildWidget",
    "DCC_FetchGuildWidgetJson",
    "DCC_FetchGuildWelcomeScreen",
    "DCC_ModifyGuildWelcomeScreen",
    "DCC_FetchGuildOnboarding",
    "DCC_ModifyGuildOnboarding",
    "DCC_CreateGuildTemplate",
    "DCC_FetchGuildTemplates",
    "DCC_FetchGuildTemplate",
    "DCC_ModifyGuildTemplate",
    "DCC_SyncGuildTemplate",
    "DCC_DeleteGuildTemplate",
    "DCC_CreateGuildFromTemplate",
    "DCC_FetchGuildIntegrations",
    "DCC_DeleteGuildIntegration",
    "DCC_FetchGuildAuditLog",
    "DCC_ModifyGuildMfaLevel",
    "DCC_ModifyGuildIncidentActions",
    "DCC_FetchGuildInvites",
    "DCC_FetchGuildVoiceRegions",
    "DCC_FetchVoiceRegions",
    "DCC_FetchGuildMemberVerification",
    "DCC_ModifyGuildMemberVerification",
    "DCC_GetGuildWidgetJsonUrl",
    "DCC_GetGuildWidgetPngUrl",
    "DCC_GetGuildDescription",
    "DCC_GetGuildIcon",
    "DCC_GetGuildBanner",
    "DCC_GetGuildVanityUrlCode",
    "DCC_GetGuildSystemChannelId",
    "DCC_GetGuildVerificationLevel",
    "DCC_GetGuildMfaLevel",
    "DCC_GetGuildPremiumTier",
    "DCC_GetGuildFeatureCount",
    "DCC_GetGuildFeature",
    "DCC_IsGuildUserBanned",
    "DCC_GetCachedGuildBanCount",
    "DCC_GetCachedInviteCount",
    "DCC_GetCachedInviteGuild",
    "DCC_GetCachedInviteChannel",
    "DCC_FetchGuildScheduledEvents",
    "DCC_CreateGuildScheduledEvent",
    "DCC_FetchGuildScheduledEvent",
    "DCC_ModifyGuildScheduledEvent",
    "DCC_DeleteGuildScheduledEvent",
    "DCC_FetchGuildScheduledEventUsers",
    "DCC_GetGuildSplash",
    "DCC_GetGuildDiscoverySplash",
    "DCC_GetGuildPreferredLocale",
    "DCC_GetGuildRulesChannelId",
    "DCC_GetGuildPublicUpdatesChannelId",
    "DCC_GetGuildAfkChannelId",
    "DCC_GetGuildWidgetChannelId",
    "DCC_GetGuildNsfwLevel",
    "DCC_GetGuildExplicitContentFilter",
    "DCC_GetGuildDefaultMessageNotifications",
    "DCC_GetGuildAfkTimeout",
    "DCC_GetGuildSystemChannelFlags",
    "DCC_GetGuildApproximateMemberCount",
    "DCC_GetGuildApproximatePresenceCount",
    "DCC_IsGuildWidgetEnabled",
    "DCC_IsGuildPremiumProgressBarEnabled",
    "DCC_GetGuildFeatures",
    "DCC_HasGuildFeature",
    "DCC_GetGuildIconCdnUrl",
    "DCC_GetGuildSplashCdnUrl",
    "DCC_GetGuildDiscoverySplashCdnUrl",
    "DCC_GetGuildBannerCdnUrl",
    "DCC_GetCachedGuildIconUrl",
    "DCC_GetCachedGuildSplashUrl",
    "DCC_GetCachedGuildDiscoverySplashUrl",
    "DCC_GetCachedGuildBannerUrl",
    "DCC_FetchGuildWidgetPng",
    "DCC_GetGuildMember",
    "DCC_GetGuildMemberCount",
    "DCC_GetGuildMemberVoiceChannel",
    "DCC_GetGuildMemberNickname",
    "DCC_GetGuildMemberRole",
    "DCC_GetGuildMemberRoleCount",
    "DCC_HasGuildMemberRole",
    "DCC_GetGuildMemberStatus",
    "DCC_SetGuildMemberNickname",
    "DCC_SetGuildMemberVoiceChannel",
    "DCC_AddGuildMemberRole",
    "DCC_RemoveGuildMemberRole",
    "DCC_RemoveGuildMember",
    "DCC_FetchGuildMemberPermissions",
    "DCC_GetGuildCachedMemberCount",
    "DCC_FetchGuildMember",
    "DCC_ListGuildMembers",
    "DCC_SearchGuildMembers",
    "DCC_AddGuildMember",
    "DCC_ModifyGuildMember",
    "DCC_TimeoutGuildMember",
    "DCC_ModifyCurrentGuildMember",
    "DCC_FetchCurrentUserGuildMember",
    "DCC_KickGuildMember",
    "DCC_AddGuildMemberRoleById",
    "DCC_RemoveGuildMemberRoleById",
    "DCC_GetGuildVoiceState",
    "DCC_ModifyGuildVoiceState",
    "DCC_UpdateVoiceState",
    "DCC_RequestGuildMembers",
    "DCC_GetGuildMemberAvatar",
    "DCC_GetGuildMemberBanner",
    "DCC_GetGuildMemberFlags",
    "DCC_GetGuildMemberJoinedAt",
    "DCC_GetGuildMemberPremiumSince",
    "DCC_GetGuildMemberCommunicationDisabledUntil",
    "DCC_IsGuildMemberMuted",
    "DCC_IsGuildMemberDeafened",
    "DCC_IsGuildMemberPending",
    "DCC_GetMemberAvatarCdnUrl",
    "DCC_GetMemberBannerCdnUrl",
    "DCC_GetCachedMemberAvatarUrl",
    "DCC_GetCachedMemberBannerUrl",
    "DCC_GetMemberPresenceStatus",
    "DCC_GetMemberPresenceJson",
];

/// Daftarkan semua 177 native guild/member/role.
pub fn register(host: &Host, state: &Shared) {
    macro_rules! r {
        ($name:literal, $sig:literal, $body:expr) => {
            // Kegagalan registrasi satu native tidak menghentikan
            // registrasi sisanya (perilaku lama); error diabaikan
            // eksplisit agar tidak jadi 177 warning unused Result.
            let _ = reg(host, $name, $sig, state, $body);
        };
    }
    r!(
        "DCC_FindRoleByName",
        "is",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let name = call.string(1);
            let inner = lock(state);
            match inner.cache.guild(call.cell(0)) {
                Some(g) => g
                    .roles
                    .iter()
                    .copied()
                    .find(|h| inner.cache.role(*h).is_some_and(|r| r.name == name))
                    .unwrap_or(0),
                None => 0,
            }
        }
    );
    r!(
        "DCC_FindRoleById",
        "s",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            lock(state).cache.role_handle(&call.string(0))
        }
    );
    r!(
        "DCC_GetRoleId",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            role_str(call, state, 1, |r| &r.id)
        }
    );
    r!(
        "DCC_GetRoleName",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            role_str(call, state, 1, |r| &r.name)
        }
    );
    r!(
        "DCC_GetRoleColor",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            role_int(call, state, 1, |r| r.color as i64)
        }
    );
    r!(
        "DCC_GetRoleColour",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            role_int(call, state, 1, |r| r.color as i64)
        }
    );
    r!(
        "DCC_GetRolePermissions",
        "irr",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let perms = {
                let inner = lock(state);
                match inner.cache.role(call.cell(0)) {
                    Some(r) => r.permissions,
                    None => return 0,
                }
            };
            // .inc: &perm_high dulu, lalu &perm_low (C++ sama).
            let (low, high) = split_u64(perms);
            (call.write_ref(1, high) && call.write_ref(2, low)) as i32
        }
    );
    r!(
        "DCC_IsRoleHoist",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            role_int(call, state, 1, |r| r.hoist as i64)
        }
    );
    r!(
        "DCC_GetRolePosition",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            role_int(call, state, 1, |r| r.position as i64)
        }
    );
    r!(
        "DCC_IsRoleMentionable",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            role_int(call, state, 1, |r| r.mentionable as i64)
        }
    );
    r!(
        "DCC_GetGuildRole",
        "iir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let offset = call.cell(1);
            let handle = {
                let inner = lock(state);
                match inner.cache.guild(call.cell(0)) {
                    Some(g) if offset >= 0 => g.roles.get(offset as usize).copied(),
                    _ => None,
                }
            };
            match handle {
                Some(h) => call.write_ref(2, h) as i32,
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetGuildRoleCount",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.roles.len() as i64)
        }
    );
    r!(
        "DCC_SetGuildRolePosition",
        "iii",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, rid)) = guild_role_ids(state, call.cell(0), call.cell(1)) else {
                return 0;
            };
            // Guild::SetRolePosition: PATCH daftar posisi satu entri.
            rest_legacy(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/roles"),
                Some(json!([{ "id": rid, "position": call.cell(2) }])),
            )
        }
    );
    r!(
        "DCC_SetGuildRoleName",
        "iis",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, rid)) = guild_role_ids(state, call.cell(0), call.cell(1)) else {
                return 0;
            };
            rest_legacy(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/roles/{rid}"),
                Some(json!({ "name": call.string(2) })),
            )
        }
    );
    r!(
        "DCC_SetGuildRolePermissions",
        "iiii",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, rid)) = guild_role_ids(state, call.cell(0), call.cell(1)) else {
                return 0;
            };
            // Bug C++ dipertahankan 1:1: perm_high & perm_low (bukan |),
            // perm_low sign-extended dari cell.
            let perm_high = (call.cell(2) as u64) << 32;
            let perm_low = call.cell(3) as i64 as u64;
            let permissions = perm_high & perm_low;
            rest_legacy(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/roles/{rid}"),
                Some(json!({ "permissions": permissions.to_string() })),
            )
        }
    );
    r!(
        "DCC_SetGuildRoleColor",
        "iii",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, rid)) = guild_role_ids(state, call.cell(0), call.cell(1)) else {
                return 0;
            };
            rest_legacy(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/roles/{rid}"),
                Some(json!({ "color": call.cell(2) as u32 })),
            )
        }
    );
    r!(
        "DCC_SetGuildRoleHoist",
        "iii",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, rid)) = guild_role_ids(state, call.cell(0), call.cell(1)) else {
                return 0;
            };
            rest_legacy(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/roles/{rid}"),
                Some(json!({ "hoist": call.cell(2) != 0 })),
            )
        }
    );
    r!(
        "DCC_SetGuildRoleMentionable",
        "iii",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, rid)) = guild_role_ids(state, call.cell(0), call.cell(1)) else {
                return 0;
            };
            rest_legacy(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/roles/{rid}"),
                Some(json!({ "mentionable": call.cell(2) != 0 })),
            )
        }
    );
    r!(
        "DCC_CreateGuildRole",
        "isssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let name = call.string(1);
            if !(2..=100).contains(&name.len()) {
                return 0;
            }
            let gid = {
                let inner = lock(state);
                match inner.cache.guild(call.cell(0)) {
                    Some(g) => g.id.clone(),
                    None => return 0,
                }
            };
            let guild_handle = call.cell(0);
            CREATED_ROLE.store(0, Ordering::SeqCst);
            rest_cb(
                call,
                state,
                "POST",
                format!("/guilds/{gid}/roles"),
                Some(json!({ "name": name })),
                2,
                move |inner: &mut Inner, status: i32, body: &str| {
                    let mut created = 0;
                    if ok_status(status) {
                        if let Some(v) = parse_body(body) {
                            created = inner.cache.upsert_role(&v, guild_handle);
                        }
                    }
                    CREATED_ROLE.store(created, Ordering::SeqCst);
                },
            )
        }
    );
    r!(
        "DCC_GetCreatedGuildRole",
        "",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            CREATED_ROLE.load(Ordering::SeqCst)
        }
    );
    r!(
        "DCC_DeleteGuildRole",
        "ii",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, rid)) = guild_role_ids(state, call.cell(0), call.cell(1)) else {
                return 0;
            };
            rest_legacy(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}/roles/{rid}"),
                None,
            )
        }
    );
    r!(
        "DCC_FetchGuildRolePermissions",
        "ssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, rid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&rid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/permissions/role/{rid}"),
                None,
                2,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_ListGuildRoles",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/roles"),
                None,
                1,
                hook_role_list(gid),
            )
        }
    );
    r!(
        "DCC_FetchGuildRole",
        "ssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, rid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&rid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/roles/{rid}"),
                None,
                2,
                hook_role(gid),
            )
        }
    );
    r!(
        "DCC_CreateGuildRoleEx",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) || !audit_ok(&call.string(2)) {
                return 0;
            }
            let Some(options) = parse_role_options(&call.string(1), true) else {
                return 0;
            };
            rest_cb(
                call,
                state,
                "POST",
                format!("/guilds/{gid}/roles"),
                Some(options),
                3,
                hook_role(gid),
            )
        }
    );
    r!(
        "DCC_ModifyGuildRole",
        "ssssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, rid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&rid) || !audit_ok(&call.string(3)) {
                return 0;
            }
            let Some(options) = parse_role_options(&call.string(2), false) else {
                return 0;
            };
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/roles/{rid}"),
                Some(options),
                4,
                hook_role(gid),
            )
        }
    );
    r!(
        "DCC_DeleteGuildRoleById",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, rid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&rid) || !audit_ok(&call.string(2)) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}/roles/{rid}"),
                None,
                3,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_ModifyGuildRolePositions",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let text = call.string(1);
            if !snowflake_ok(&gid)
                || !audit_ok(&call.string(2))
                || text.is_empty()
                || text.len() > MAX_MEMBER_OPTIONS
            {
                return 0;
            }
            let Some(positions) = parse_body(&text) else {
                return 0;
            };
            let valid = positions.as_array().is_some_and(|a| {
                !a.is_empty()
                    && a.len() <= 250
                    && a.iter().all(|e| {
                        e.as_object().is_some_and(|o| o.len() == 2)
                            && e.get("id").and_then(Json::as_str).is_some_and(snowflake_ok)
                            && e.get("position")
                                .and_then(Json::as_i64)
                                .is_some_and(|p| (0..=10000).contains(&p))
                    })
            });
            if !valid {
                return 0;
            }
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/roles"),
                Some(positions),
                3,
                hook_role_list(gid),
            )
        }
    );
    r!(
        "DCC_GetGuildRoleMemberCounts",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/roles/member-counts"),
                None,
                1,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_IsRoleManaged",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            role_int(call, state, 1, |r| r.managed as i64)
        }
    );
    r!(
        "DCC_GetRoleIcon",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            role_str(call, state, 1, |r| &r.icon)
        }
    );
    r!(
        "DCC_GetRoleUnicodeEmoji",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            role_str(call, state, 1, |r| &r.unicode_emoji)
        }
    );
    r!(
        "DCC_GetRoleFlags",
        "irr",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let flags = {
                let inner = lock(state);
                match inner.cache.role(call.cell(0)) {
                    Some(r) => r.flags,
                    None => return 0,
                }
            };
            let (low, high) = split_u64(flags);
            (call.write_ref(1, low) && call.write_ref(2, high)) as i32
        }
    );
    r!(
        "DCC_GetRoleTags",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            role_str(call, state, 1, |r| &r.tags_json)
        }
    );
    r!(
        "DCC_GetRoleIconCdnUrl",
        "sssiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (rid, hash) = (call.string(0), call.string(1));
            if !snowflake_ok(&rid) {
                return 0;
            }
            match cdn_url(
                &format!("role-icons/{rid}/{hash}"),
                &hash,
                &call.string(2),
                call.cell(3),
            ) {
                Some(url) => {
                    let _ = write_str(call, 4, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetCachedRoleIconUrl",
        "isiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (rid, icon) = {
                let inner = lock(state);
                match inner.cache.role(call.cell(0)) {
                    Some(r) if !r.icon.is_empty() => (r.id.clone(), r.icon.clone()),
                    _ => return 0,
                }
            };
            match cdn_url(
                &format!("role-icons/{rid}/{icon}"),
                &icon,
                &call.string(1),
                call.cell(2),
            ) {
                Some(url) => {
                    let _ = write_str(call, 3, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_FindGuildByName",
        "s",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let name = call.string(0);
            lock(state)
                .cache
                .find_guild_by_name(&name)
                .map(|g| g.handle)
                .unwrap_or(0)
        }
    );
    r!(
        "DCC_FindGuildById",
        "s",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            lock(state).cache.guild_handle(&call.string(0))
        }
    );
    r!(
        "DCC_GetGuildId",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.id)
        }
    );
    r!(
        "DCC_GetGuildName",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.name)
        }
    );
    r!(
        "DCC_GetGuildOwnerId",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.owner_id)
        }
    );
    r!(
        "DCC_GetAllGuilds",
        "A",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let handles = lock(state).cache.guild_handles();
            let count = handles.len() as i32;
            // Host memotong ke kapasitas dest; kapasitas tidak terbaca
            // dari NativeCall, jadi return jumlah guild ter-cache
            // (C++ return min(count, max_size)).
            let _ = call.write_array(0, &handles);
            count
        }
    );
    r!(
        "DCC_SetGuildName",
        "is",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let name = call.string(1);
            if !(2..=100).contains(&name.len()) {
                return 0;
            }
            let gid = {
                let inner = lock(state);
                match inner.cache.guild(call.cell(0)) {
                    Some(g) => g.id.clone(),
                    None => return 0,
                }
            };
            rest_legacy(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}"),
                Some(json!({ "name": name })),
            )
        }
    );
    r!(
        "DCC_CreateGuildMemberBan",
        "iis",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, uid, is_member)) = guild_user_ids(state, call.cell(0), call.cell(1))
            else {
                return 0;
            };
            if !is_member {
                return 1; // Guild::CreateMemberBan no-op diam-diam
            }
            // Legacy: reason sebagai query ?reason= percent-encoded.
            rest_legacy(
                call,
                state,
                "PUT",
                format!(
                    "/guilds/{gid}/bans/{uid}?reason={}",
                    url_encode(&call.string(2))
                ),
                None,
            )
        }
    );
    r!(
        "DCC_RemoveGuildMemberBan",
        "ii",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, uid, is_member)) = guild_user_ids(state, call.cell(0), call.cell(1))
            else {
                return 0;
            };
            if !is_member {
                return 1;
            }
            rest_legacy(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}/bans/{uid}"),
                None,
            )
        }
    );
    r!(
        "DCC_CreateGuild",
        "ssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let name = call.string(0);
            if !text_ok(&name, 100, false) || name.len() < 2 {
                return 0;
            }
            let Some(mut options) = parse_options(
                &call.string(1),
                &[
                    ("icon", Kind::GNullable, 0),
                    ("verification_level", Kind::Int, 0),
                    ("default_message_notifications", Kind::Int, 0),
                    ("explicit_content_filter", Kind::Int, 0),
                    ("roles", Kind::Array, 0),
                    ("channels", Kind::Array, 0),
                    ("afk_channel_id", Kind::GNullable, 0),
                    ("afk_timeout", Kind::Int, 0),
                    ("system_channel_id", Kind::GNullable, 0),
                    ("system_channel_flags", Kind::Int, 0),
                ],
                true,
                MAX_GUILD_OPTIONS,
            ) else {
                return 0;
            };
            options["name"] = json!(name);
            rest_cb(
                call,
                state,
                "POST",
                "/guilds".to_string(),
                Some(options),
                2,
                hook_guild(),
            )
        }
    );
    r!(
        "DCC_FetchGuild",
        "sissv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            let mut path = format!("/guilds/{gid}");
            if call.cell(1) != 0 {
                path.push_str("?with_counts=true");
            }
            rest_cb(call, state, "GET", path, None, 2, hook_guild())
        }
    );
    r!(
        "DCC_ModifyGuild",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) || !audit_ok(&call.string(2)) {
                return 0;
            }
            let Some(options) = parse_options(
                &call.string(1),
                &[
                    ("name", Kind::GStr, 0),
                    ("verification_level", Kind::Int, 0),
                    ("default_message_notifications", Kind::Int, 0),
                    ("explicit_content_filter", Kind::Int, 0),
                    ("afk_channel_id", Kind::GNullable, 0),
                    ("afk_timeout", Kind::Int, 0),
                    ("icon", Kind::GNullable, 0),
                    ("owner_id", Kind::GStr, 0),
                    ("splash", Kind::GNullable, 0),
                    ("banner", Kind::GNullable, 0),
                    ("system_channel_id", Kind::GNullable, 0),
                    ("system_channel_flags", Kind::Int, 0),
                    ("rules_channel_id", Kind::GNullable, 0),
                    ("public_updates_channel_id", Kind::GNullable, 0),
                    ("preferred_locale", Kind::GNullable, 0),
                    ("features", Kind::Array, 0),
                    ("description", Kind::GNullable, 0),
                    ("premium_progress_bar_enabled", Kind::Bool, 0),
                    ("safety_alerts_channel_id", Kind::GNullable, 0),
                ],
                false,
                MAX_GUILD_OPTIONS,
            ) else {
                return 0;
            };
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}"),
                Some(options),
                3,
                hook_guild(),
            )
        }
    );
    r!(
        "DCC_DeleteGuild",
        "ssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) || !audit_ok(&call.string(1)) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}"),
                None,
                2,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildPreview",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/preview"),
                None,
                1,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildBans",
        "sissssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let limit = call.cell(1);
            let (before, after) = (call.string(2), call.string(3));
            if !snowflake_ok(&gid)
                || !(1..=1000).contains(&limit)
                || !opt_snowflake_ok(&before)
                || !opt_snowflake_ok(&after)
            {
                return 0;
            }
            let unpaged = before.is_empty() && after.is_empty();
            let mut pairs = vec![("limit", limit.to_string())];
            if !before.is_empty() {
                pairs.push(("before", before));
            }
            if !after.is_empty() {
                pairs.push(("after", after));
            }
            let path = format!("/guilds/{gid}/bans{}", query(&pairs));
            rest_cb(
                call,
                state,
                "GET",
                path,
                None,
                4,
                move |inner: &mut Inner, status: i32, body: &str| {
                    if !ok_status(status) || body.len() > MAX_GUILD_OPTIONS * 4 {
                        return;
                    }
                    let Some(Json::Array(entries)) = parse_body(body) else {
                        return;
                    };
                    let total = entries.len();
                    let mut bans = std::collections::HashMap::new();
                    for entry in &entries {
                        let Some(uid) = entry
                            .pointer("/user/id")
                            .and_then(Json::as_str)
                            .filter(|id| snowflake_ok(id))
                        else {
                            continue;
                        };
                        let reason = entry.get("reason").and_then(Json::as_str).unwrap_or("");
                        bans.insert(uid.to_string(), reason.to_string());
                        if let Some(user) = entry.get("user") {
                            inner.cache.upsert_user(user);
                        }
                    }
                    if unpaged && (total as i32) < limit {
                        inner.cache.replace_guild_bans(&gid, bans);
                    } else {
                        for (uid, reason) in bans {
                            inner.cache.note_ban_added(&gid, &uid, &reason);
                        }
                    }
                },
            )
        }
    );
    r!(
        "DCC_FetchGuildBan",
        "ssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&uid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/bans/{uid}"),
                None,
                2,
                move |inner: &mut Inner, status: i32, body: &str| {
                    if status == 404 {
                        inner.cache.note_ban_removed(&gid, &uid);
                    } else if ok_status(status) {
                        let reason = parse_body(body)
                            .and_then(|v| {
                                v.get("reason").and_then(Json::as_str).map(str::to_string)
                            })
                            .unwrap_or_default();
                        inner.cache.note_ban_added(&gid, &uid, &reason);
                    }
                },
            )
        }
    );
    r!(
        "DCC_CreateGuildBan",
        "ssisssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            let secs = call.cell(2);
            let audit = call.string(3);
            if !snowflake_ok(&gid)
                || !snowflake_ok(&uid)
                || !(0..=604800).contains(&secs)
                || !audit_ok(&audit)
            {
                return 0;
            }
            rest_cb(
                call,
                state,
                "PUT",
                format!("/guilds/{gid}/bans/{uid}"),
                Some(json!({ "delete_message_seconds": secs })),
                4,
                move |inner: &mut Inner, status: i32, _: &str| {
                    if ok_status(status) {
                        inner.cache.note_ban_added(&gid, &uid, &audit);
                    }
                },
            )
        }
    );
    r!(
        "DCC_RemoveGuildBan",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&uid) || !audit_ok(&call.string(2)) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}/bans/{uid}"),
                None,
                3,
                move |inner: &mut Inner, status: i32, _: &str| {
                    if ok_status(status) {
                        inner.cache.note_ban_removed(&gid, &uid);
                    }
                },
            )
        }
    );
    r!(
        "DCC_BulkBanGuildMembers",
        "ssisssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let secs = call.cell(2);
            let audit = call.string(3);
            if !snowflake_ok(&gid) || !(0..=604800).contains(&secs) || !audit_ok(&audit) {
                return 0;
            }
            let text = call.string(1);
            let user_ids = if text.len() <= MAX_GUILD_OPTIONS {
                parse_body(&text)
            } else {
                None
            };
            let valid = user_ids.as_ref().and_then(Json::as_array).is_some_and(|a| {
                !a.is_empty()
                    && a.len() <= 200
                    && a.iter().all(|id| id.as_str().is_some_and(snowflake_ok))
            });
            if !valid {
                return 0;
            }
            let body = json!({
                "user_ids": user_ids.unwrap(),
                "delete_message_seconds": secs,
            });
            rest_cb(
                call,
                state,
                "POST",
                format!("/guilds/{gid}/bulk-ban"),
                Some(body),
                4,
                move |inner: &mut Inner, status: i32, body: &str| {
                    if !ok_status(status) {
                        return;
                    }
                    if let Some(banned) = parse_body(body)
                        .and_then(|v| v.get("banned_users").cloned())
                        .and_then(|v| v.as_array().cloned())
                    {
                        for uid in banned
                            .iter()
                            .filter_map(Json::as_str)
                            .filter(|id| snowflake_ok(id))
                        {
                            inner.cache.note_ban_added(&gid, uid, &audit);
                        }
                    }
                },
            )
        }
    );
    r!(
        "DCC_FetchGuildPruneCount",
        "sisssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let days = call.cell(1);
            let Some(roles) = parse_role_list(&call.string(2)) else {
                return 0;
            };
            if !snowflake_ok(&gid) || !(1..=30).contains(&days) {
                return 0;
            }
            let mut pairs = vec![("days", days.to_string())];
            if !roles.is_empty() {
                pairs.push(("include_roles", roles.join(",")));
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/prune{}", query(&pairs)),
                None,
                3,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_BeginGuildPrune",
        "siissssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let days = call.cell(1);
            let Some(roles) = parse_role_list(&call.string(3)) else {
                return 0;
            };
            if !snowflake_ok(&gid) || !(1..=30).contains(&days) || !audit_ok(&call.string(4)) {
                return 0;
            }
            let mut body = json!({
                "days": days,
                "compute_prune_count": call.cell(2) != 0,
            });
            if !roles.is_empty() {
                body["include_roles"] = json!(roles);
            }
            rest_cb(
                call,
                state,
                "POST",
                format!("/guilds/{gid}/prune"),
                Some(body),
                5,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildVanityUrl",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/vanity-url"),
                None,
                1,
                move |inner: &mut Inner, status: i32, body: &str| {
                    if !ok_status(status) {
                        return;
                    }
                    if let Some(code) = parse_body(body)
                        .and_then(|v| v.get("code").and_then(Json::as_str).map(str::to_string))
                    {
                        let handle = inner.cache.guild_handle(&gid);
                        if let Some(g) = inner.cache.guild_mut(handle) {
                            g.vanity_url_code = code;
                        }
                    }
                },
            )
        }
    );
    r!(
        "DCC_FetchGuildWidget",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/widget"),
                None,
                1,
                move |inner: &mut Inner, status: i32, body: &str| {
                    if !ok_status(status) {
                        return;
                    }
                    let Some(v) = parse_body(body) else { return };
                    let handle = inner.cache.guild_handle(&gid);
                    if let Some(g) = inner.cache.guild_mut(handle) {
                        if let Some(enabled) = v.get("enabled").and_then(Json::as_bool) {
                            g.widget_enabled = enabled;
                        }
                        match v.get("channel_id") {
                            Some(Json::String(id)) if snowflake_ok(id) => {
                                g.widget_channel_id = id.clone();
                            }
                            Some(Json::Null) => g.widget_channel_id.clear(),
                            _ => {}
                        }
                    }
                },
            )
        }
    );
    r!(
        "DCC_ModifyGuildWidget",
        "sissssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let channel_id = call.string(2);
            if !snowflake_ok(&gid) || !opt_snowflake_ok(&channel_id) || !audit_ok(&call.string(3)) {
                return 0;
            }
            let enabled = call.cell(1) != 0;
            let body = json!({
                "enabled": enabled,
                "channel_id": if channel_id.is_empty() {
                    Json::Null
                } else {
                    json!(channel_id.clone())
                },
            });
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/widget"),
                Some(body),
                4,
                move |inner: &mut Inner, status: i32, _: &str| {
                    if !ok_status(status) {
                        return;
                    }
                    let handle = inner.cache.guild_handle(&gid);
                    if let Some(g) = inner.cache.guild_mut(handle) {
                        g.widget_enabled = enabled;
                        g.widget_channel_id = channel_id.clone();
                    }
                },
            )
        }
    );
    r!(
        "DCC_FetchGuildWidgetJson",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/widget.json"),
                None,
                1,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildWelcomeScreen",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/welcome-screen"),
                None,
                1,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_ModifyGuildWelcomeScreen",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) || !audit_ok(&call.string(2)) {
                return 0;
            }
            let Some(options) = parse_options(
                &call.string(1),
                &[
                    ("enabled", Kind::Bool, 0),
                    ("description", Kind::GNullable, 0),
                    ("welcome_channels", Kind::Array, 0),
                ],
                false,
                MAX_GUILD_OPTIONS,
            ) else {
                return 0;
            };
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/welcome-screen"),
                Some(options),
                3,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildOnboarding",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/onboarding"),
                None,
                1,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_ModifyGuildOnboarding",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) || !audit_ok(&call.string(2)) {
                return 0;
            }
            let Some(options) = parse_options(
                &call.string(1),
                &[
                    ("prompts", Kind::Array, 0),
                    ("default_channel_ids", Kind::Array, 0),
                    ("enabled", Kind::Bool, 0),
                    ("mode", Kind::Int, 0),
                ],
                false,
                MAX_GUILD_OPTIONS,
            ) else {
                return 0;
            };
            if let Some(ids) = options.get("default_channel_ids").and_then(Json::as_array) {
                if !ids.iter().all(|id| id.as_str().is_some_and(snowflake_ok)) {
                    return 0;
                }
            }
            rest_cb(
                call,
                state,
                "PUT",
                format!("/guilds/{gid}/onboarding"),
                Some(options),
                3,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_CreateGuildTemplate",
        "ssssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let (name, description) = (call.string(1), call.string(2));
            if !snowflake_ok(&gid)
                || !text_ok(&name, 100, false)
                || !text_ok(&description, 120, true)
                || !audit_ok(&call.string(3))
            {
                return 0;
            }
            rest_cb(
                call,
                state,
                "POST",
                format!("/guilds/{gid}/templates"),
                Some(json!({ "name": name, "description": description })),
                4,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildTemplates",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/templates"),
                None,
                1,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildTemplate",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let code = call.string(0);
            if !code_ok(&code) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/templates/{code}"),
                None,
                1,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_ModifyGuildTemplate",
        "sssssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, code) = (call.string(0), call.string(1));
            let (name, description) = (call.string(2), call.string(3));
            if !snowflake_ok(&gid)
                || !code_ok(&code)
                || !text_ok(&name, 100, true)
                || !text_ok(&description, 120, true)
                || !audit_ok(&call.string(4))
            {
                return 0;
            }
            let mut body = json!({ "description": description });
            if !name.is_empty() {
                body["name"] = json!(name);
            }
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/templates/{code}"),
                Some(body),
                5,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_SyncGuildTemplate",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, code) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !code_ok(&code) || !audit_ok(&call.string(2)) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "PUT",
                format!("/guilds/{gid}/templates/{code}"),
                None,
                3,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_DeleteGuildTemplate",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, code) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !code_ok(&code) || !audit_ok(&call.string(2)) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}/templates/{code}"),
                None,
                3,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_CreateGuildFromTemplate",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let code = call.string(0);
            let (name, icon) = (call.string(1), call.string(2));
            if !code_ok(&code)
                || !text_ok(&name, 100, false)
                || name.len() < 2
                || !text_ok(&icon, MAX_GUILD_OPTIONS, true)
            {
                return 0;
            }
            let mut body = json!({ "name": name });
            if !icon.is_empty() {
                body["icon"] = json!(icon);
            }
            rest_cb(
                call,
                state,
                "POST",
                format!("/guilds/templates/{code}"),
                Some(body),
                3,
                hook_guild(),
            )
        }
    );
    r!(
        "DCC_FetchGuildIntegrations",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/integrations"),
                None,
                1,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_DeleteGuildIntegration",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, iid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&iid) || !audit_ok(&call.string(2)) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}/integrations/{iid}"),
                None,
                3,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildAuditLog",
        "ssisissv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let (uid, before) = (call.string(1), call.string(3));
            let (action, limit) = (call.cell(2), call.cell(4));
            if !snowflake_ok(&gid)
                || !opt_snowflake_ok(&uid)
                || !opt_snowflake_ok(&before)
                || !(-1..=10000).contains(&action)
                || !(1..=100).contains(&limit)
            {
                return 0;
            }
            let mut pairs = Vec::new();
            if !uid.is_empty() {
                pairs.push(("user_id", uid));
            }
            if action >= 0 {
                pairs.push(("action_type", action.to_string()));
            }
            if !before.is_empty() {
                pairs.push(("before", before));
            }
            pairs.push(("limit", limit.to_string()));
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/audit-logs{}", query(&pairs)),
                None,
                5,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_ModifyGuildMfaLevel",
        "sisssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let level = call.cell(1);
            if !snowflake_ok(&gid) || !(0..=1).contains(&level) || !audit_ok(&call.string(2)) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "POST",
                format!("/guilds/{gid}/mfa"),
                Some(json!({ "level": level })),
                3,
                move |inner: &mut Inner, status: i32, _: &str| {
                    if ok_status(status) {
                        let handle = inner.cache.guild_handle(&gid);
                        if let Some(g) = inner.cache.guild_mut(handle) {
                            g.mfa_level = level;
                        }
                    }
                },
            )
        }
    );
    r!(
        "DCC_ModifyGuildIncidentActions",
        "ssssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let (invites, dms) = (call.string(1), call.string(2));
            if !snowflake_ok(&gid)
                || (!invites.is_empty() && !timestamp_ok(&invites))
                || (!dms.is_empty() && !timestamp_ok(&dms))
                || !audit_ok(&call.string(3))
            {
                return 0;
            }
            let body = json!({
                "invites_disabled_until": if invites.is_empty() {
                    Json::Null
                } else {
                    json!(invites)
                },
                "dms_disabled_until": if dms.is_empty() {
                    Json::Null
                } else {
                    json!(dms)
                },
            });
            rest_cb(
                call,
                state,
                "PUT",
                format!("/guilds/{gid}/incident-actions"),
                Some(body),
                4,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildInvites",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/invites"),
                None,
                1,
                move |inner: &mut Inner, status: i32, body: &str| {
                    if !ok_status(status) || body.len() > MAX_GUILD_OPTIONS * 4 {
                        return;
                    }
                    let Some(Json::Array(entries)) = parse_body(body) else {
                        return;
                    };
                    for entry in &entries {
                        let Some(code) = entry.get("code").and_then(Json::as_str) else {
                            continue;
                        };
                        let int = |k: &str| entry.get(k).and_then(Json::as_i64).unwrap_or(0) as i32;
                        inner.cache.note_invite_created(crate::cache::Invite {
                            code: code.to_string(),
                            guild_id: gid.clone(),
                            channel_id: entry
                                .pointer("/channel/id")
                                .and_then(Json::as_str)
                                .unwrap_or("")
                                .to_string(),
                            inviter_id: entry
                                .pointer("/inviter/id")
                                .and_then(Json::as_str)
                                .unwrap_or("")
                                .to_string(),
                            uses: int("uses"),
                            max_uses: int("max_uses"),
                            max_age: int("max_age"),
                            temporary: entry
                                .get("temporary")
                                .and_then(Json::as_bool)
                                .unwrap_or(false),
                        });
                    }
                },
            )
        }
    );
    r!(
        "DCC_FetchGuildVoiceRegions",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/regions"),
                None,
                1,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchVoiceRegions",
        "ssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            rest_cb(
                call,
                state,
                "GET",
                "/voice/regions".to_string(),
                None,
                0,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildMemberVerification",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/member-verification"),
                None,
                1,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_ModifyGuildMemberVerification",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) || !audit_ok(&call.string(2)) {
                return 0;
            }
            let Some(options) = parse_options(
                &call.string(1),
                &[
                    ("enabled", Kind::Bool, 0),
                    ("version", Kind::GNullable, 0),
                    ("description", Kind::GNullable, 0),
                    ("terms", Kind::GNullable, 0),
                    ("form_fields", Kind::Array, 0),
                ],
                false,
                MAX_GUILD_OPTIONS,
            ) else {
                return 0;
            };
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/member-verification"),
                Some(options),
                3,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_GetGuildWidgetJsonUrl",
        "sS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            let url = format!("https://discord.com/api/guilds/{gid}/widget.json");
            let _ = write_str(call, 1, &url);
            1
        }
    );
    r!(
        "DCC_GetGuildWidgetPngUrl",
        "ssS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            match widget_png_url(&call.string(0), &call.string(1)) {
                Some(url) => {
                    let _ = write_str(call, 2, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetGuildDescription",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.description)
        }
    );
    r!(
        "DCC_GetGuildIcon",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.icon)
        }
    );
    r!(
        "DCC_GetGuildBanner",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.banner)
        }
    );
    r!(
        "DCC_GetGuildVanityUrlCode",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.vanity_url_code)
        }
    );
    r!(
        "DCC_GetGuildSystemChannelId",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.system_channel_id)
        }
    );
    r!(
        "DCC_GetGuildVerificationLevel",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.verification_level as i64)
        }
    );
    r!(
        "DCC_GetGuildMfaLevel",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.mfa_level as i64)
        }
    );
    r!(
        "DCC_GetGuildPremiumTier",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.premium_tier as i64)
        }
    );
    r!(
        "DCC_GetGuildFeatureCount",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.features.len() as i64)
        }
    );
    r!(
        "DCC_GetGuildFeature",
        "iiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let offset = call.cell(1);
            let value = {
                let inner = lock(state);
                match inner.cache.guild(call.cell(0)) {
                    Some(g) if offset >= 0 => g.features.get(offset as usize).cloned(),
                    _ => None,
                }
            };
            match value {
                Some(v) => {
                    let _ = write_str(call, 2, &v);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_IsGuildUserBanned",
        "ss",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&uid) {
                return 0;
            }
            lock(state).cache.is_user_banned(&gid, &uid) as i32
        }
    );
    r!(
        "DCC_GetCachedGuildBanCount",
        "sr",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            let count = lock(state).cache.cached_ban_count(&gid) as i32;
            call.write_ref(1, count) as i32
        }
    );
    r!(
        "DCC_GetCachedInviteCount",
        "r",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let count = lock(state).cache.cached_invite_count() as i32;
            call.write_ref(0, count) as i32
        }
    );
    r!(
        "DCC_GetCachedInviteGuild",
        "sS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let code = call.string(0);
            if !code_ok(&code) {
                return 0;
            }
            let value = {
                let inner = lock(state);
                match inner.cache.find_invite(&code) {
                    Some(inv) => inv.guild_id.clone(),
                    None => return 0,
                }
            };
            let _ = write_str(call, 1, &value);
            1
        }
    );
    r!(
        "DCC_GetCachedInviteChannel",
        "sS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let code = call.string(0);
            if !code_ok(&code) {
                return 0;
            }
            let value = {
                let inner = lock(state);
                match inner.cache.find_invite(&code) {
                    Some(inv) => inv.channel_id.clone(),
                    None => return 0,
                }
            };
            let _ = write_str(call, 1, &value);
            1
        }
    );
    r!(
        "DCC_FetchGuildScheduledEvents",
        "sissv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            let mut path = format!("/guilds/{gid}/scheduled-events");
            if call.cell(1) != 0 {
                path.push_str("?with_user_count=true");
            }
            rest_cb(
                call,
                state,
                "GET",
                path,
                None,
                2,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_CreateGuildScheduledEvent",
        "ssssssiissssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some(payload) = scheduled_create_payload(
                &call.string(0),
                &call.string(1),
                &call.string(2),
                &call.string(3),
                &call.string(4),
                &call.string(5),
                call.cell(6),
                call.cell(7),
                &call.string(8),
                &call.string(9),
                &call.string(10),
            ) else {
                return 0;
            };
            if !audit_ok(&call.string(11)) {
                return 0;
            }
            let gid = call.string(0);
            rest_cb(
                call,
                state,
                "POST",
                format!("/guilds/{gid}/scheduled-events"),
                Some(payload),
                12,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildScheduledEvent",
        "ssissv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, eid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&eid) {
                return 0;
            }
            let mut path = format!("/guilds/{gid}/scheduled-events/{eid}");
            if call.cell(2) != 0 {
                path.push_str("?with_user_count=true");
            }
            rest_cb(
                call,
                state,
                "GET",
                path,
                None,
                3,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_ModifyGuildScheduledEvent",
        "sssssssiisisssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, eid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&eid) || !audit_ok(&call.string(13)) {
                return 0;
            }
            let Some(payload) = scheduled_modify_payload(
                &call.string(2),
                &call.string(3),
                &call.string(4),
                &call.string(5),
                &call.string(6),
                call.cell(7),
                call.cell(8),
                &call.string(9),
                call.cell(10),
                &call.string(11),
                &call.string(12),
            ) else {
                return 0;
            };
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/scheduled-events/{eid}"),
                Some(payload),
                14,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_DeleteGuildScheduledEvent",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, eid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&eid) || !audit_ok(&call.string(2)) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}/scheduled-events/{eid}"),
                None,
                3,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_FetchGuildScheduledEventUsers",
        "ssiissssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, eid) = (call.string(0), call.string(1));
            let limit = call.cell(2);
            let (before, after) = (call.string(4), call.string(5));
            if !snowflake_ok(&gid)
                || !snowflake_ok(&eid)
                || !(1..=100).contains(&limit)
                || !opt_snowflake_ok(&before)
                || !opt_snowflake_ok(&after)
            {
                return 0;
            }
            let mut pairs = vec![("limit", limit.to_string())];
            if call.cell(3) != 0 {
                pairs.push(("with_member", "true".to_string()));
            }
            if !before.is_empty() {
                pairs.push(("before", before));
            }
            if !after.is_empty() {
                pairs.push(("after", after));
            }
            rest_cb(
                call,
                state,
                "GET",
                format!(
                    "/guilds/{gid}/scheduled-events/{eid}/users{}",
                    query(&pairs)
                ),
                None,
                6,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_GetGuildSplash",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.splash)
        }
    );
    r!(
        "DCC_GetGuildDiscoverySplash",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.discovery_splash)
        }
    );
    r!(
        "DCC_GetGuildPreferredLocale",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.preferred_locale)
        }
    );
    r!(
        "DCC_GetGuildRulesChannelId",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.rules_channel_id)
        }
    );
    r!(
        "DCC_GetGuildPublicUpdatesChannelId",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.public_updates_channel_id)
        }
    );
    r!(
        "DCC_GetGuildAfkChannelId",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.afk_channel_id)
        }
    );
    r!(
        "DCC_GetGuildWidgetChannelId",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_str(call, state, 1, |g| &g.widget_channel_id)
        }
    );
    r!(
        "DCC_GetGuildNsfwLevel",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.nsfw_level as i64)
        }
    );
    r!(
        "DCC_GetGuildExplicitContentFilter",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.explicit_content_filter as i64)
        }
    );
    r!(
        "DCC_GetGuildDefaultMessageNotifications",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.default_message_notifications as i64)
        }
    );
    r!(
        "DCC_GetGuildAfkTimeout",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.afk_timeout as i64)
        }
    );
    r!(
        "DCC_GetGuildSystemChannelFlags",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.system_channel_flags as i64)
        }
    );
    r!(
        "DCC_GetGuildApproximateMemberCount",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.approximate_member_count)
        }
    );
    r!(
        "DCC_GetGuildApproximatePresenceCount",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.approximate_presence_count)
        }
    );
    r!(
        "DCC_IsGuildWidgetEnabled",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.widget_enabled as i64)
        }
    );
    r!(
        "DCC_IsGuildPremiumProgressBarEnabled",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.premium_progress_bar_enabled as i64)
        }
    );
    r!(
        "DCC_GetGuildFeatures",
        "iS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let joined = {
                let inner = lock(state);
                match inner.cache.guild(call.cell(0)) {
                    Some(g) => g.features.join(","),
                    None => return 0,
                }
            };
            let _ = write_str(call, 1, &joined);
            1
        }
    );
    r!(
        "DCC_HasGuildFeature",
        "is",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let feature = call.string(1);
            let inner = lock(state);
            match inner.cache.guild(call.cell(0)) {
                Some(g) => g.has_feature(&feature) as i32,
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetGuildIconCdnUrl",
        "sssiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, hash) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) {
                return 0;
            }
            match cdn_url(
                &format!("icons/{gid}/{hash}"),
                &hash,
                &call.string(2),
                call.cell(3),
            ) {
                Some(url) => {
                    let _ = write_str(call, 4, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetGuildSplashCdnUrl",
        "sssiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, hash) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) {
                return 0;
            }
            match cdn_url(
                &format!("splashes/{gid}/{hash}"),
                &hash,
                &call.string(2),
                call.cell(3),
            ) {
                Some(url) => {
                    let _ = write_str(call, 4, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetGuildDiscoverySplashCdnUrl",
        "sssiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, hash) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) {
                return 0;
            }
            match cdn_url(
                &format!("discovery-splashes/{gid}/{hash}"),
                &hash,
                &call.string(2),
                call.cell(3),
            ) {
                Some(url) => {
                    let _ = write_str(call, 4, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetGuildBannerCdnUrl",
        "sssiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, hash) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) {
                return 0;
            }
            match cdn_url(
                &format!("banners/{gid}/{hash}"),
                &hash,
                &call.string(2),
                call.cell(3),
            ) {
                Some(url) => {
                    let _ = write_str(call, 4, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetCachedGuildIconUrl",
        "isiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, hash) = {
                let inner = lock(state);
                match inner.cache.guild(call.cell(0)) {
                    Some(g) if !g.icon.is_empty() => (g.id.clone(), g.icon.clone()),
                    _ => return 0,
                }
            };
            match cdn_url(
                &format!("icons/{gid}/{hash}"),
                &hash,
                &call.string(1),
                call.cell(2),
            ) {
                Some(url) => {
                    let _ = write_str(call, 3, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetCachedGuildSplashUrl",
        "isiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, hash) = {
                let inner = lock(state);
                match inner.cache.guild(call.cell(0)) {
                    Some(g) if !g.splash.is_empty() => (g.id.clone(), g.splash.clone()),
                    _ => return 0,
                }
            };
            match cdn_url(
                &format!("splashes/{gid}/{hash}"),
                &hash,
                &call.string(1),
                call.cell(2),
            ) {
                Some(url) => {
                    let _ = write_str(call, 3, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetCachedGuildDiscoverySplashUrl",
        "isiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, hash) = {
                let inner = lock(state);
                match inner.cache.guild(call.cell(0)) {
                    Some(g) if !g.discovery_splash.is_empty() => {
                        (g.id.clone(), g.discovery_splash.clone())
                    }
                    _ => return 0,
                }
            };
            match cdn_url(
                &format!("discovery-splashes/{gid}/{hash}"),
                &hash,
                &call.string(1),
                call.cell(2),
            ) {
                Some(url) => {
                    let _ = write_str(call, 3, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetCachedGuildBannerUrl",
        "isiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, hash) = {
                let inner = lock(state);
                match inner.cache.guild(call.cell(0)) {
                    Some(g) if !g.banner.is_empty() => (g.id.clone(), g.banner.clone()),
                    _ => return 0,
                }
            };
            match cdn_url(
                &format!("banners/{gid}/{hash}"),
                &hash,
                &call.string(1),
                call.cell(2),
            ) {
                Some(url) => {
                    let _ = write_str(call, 3, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_FetchGuildWidgetPng",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let style = call.string(1);
            let file_path = call.string(2);
            if widget_png_url(&gid, &style).is_none()
                || file_path.is_empty()
                || file_path.len() > 1024
                || has_control(&file_path)
            {
                return 0;
            }
            let mut path = format!("/guilds/{gid}/widget.png");
            if !style.is_empty() {
                path.push_str(&format!("?style={style}"));
            }
            // Body PNG biner lewat &str on_done: hanya byte valid UTF-8
            // yang utuh; ctx perlu jalur biner untuk PNG asli (sisa).
            rest_cb(
                call,
                state,
                "GET",
                path,
                None,
                3,
                move |_: &mut Inner, status: i32, body: &str| {
                    if !ok_status(status) || !body.as_bytes().starts_with(b"\x89PNG\r\n\x1a\n") {
                        return;
                    }
                    let temp = format!("{file_path}.tmp");
                    if std::fs::write(&temp, body.as_bytes()).is_ok()
                        && std::fs::rename(&temp, &file_path).is_err()
                    {
                        let _ = std::fs::remove_file(&temp);
                    }
                },
            )
        }
    );
    r!(
        "DCC_GetGuildMember",
        "iir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let offset = call.cell(1);
            let handle = {
                let inner = lock(state);
                match inner.cache.guild(call.cell(0)) {
                    Some(g) if offset >= 0 => g.members.get(offset as usize).map(|m| m.user),
                    _ => None,
                }
            };
            match handle {
                Some(h) => call.write_ref(2, h) as i32,
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetGuildMemberCount",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.members.len() as i64)
        }
    );
    r!(
        "DCC_GetGuildMemberVoiceChannel",
        "iir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            member_int(call, state, 2, |m| m.voice_channel as i64)
        }
    );
    r!(
        "DCC_GetGuildMemberNickname",
        "iiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            member_str(call, state, 2, |m| &m.nick)
        }
    );
    r!(
        "DCC_GetGuildMemberRole",
        "iiir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let offset = call.cell(2);
            let handle = {
                let inner = lock(state);
                match inner.cache.member(call.cell(0), call.cell(1)) {
                    Some(m) if offset >= 0 => m.roles.get(offset as usize).copied(),
                    _ => None,
                }
            };
            match handle {
                Some(h) => call.write_ref(3, h) as i32,
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetGuildMemberRoleCount",
        "iir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            member_int(call, state, 2, |m| m.roles.len() as i64)
        }
    );
    r!(
        "DCC_HasGuildMemberRole",
        "iiir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let role = call.cell(2);
            member_int(call, state, 3, |m| m.roles.contains(&role) as i64)
        }
    );
    r!(
        "DCC_GetGuildMemberStatus",
        "iir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            // C++: status INVALID (belum ada presence) -> return 0.
            let status = {
                let inner = lock(state);
                match inner.cache.member(call.cell(0), call.cell(1)) {
                    Some(m) => m.status.as_i32(),
                    None => return 0,
                }
            };
            if status == 0 {
                return 0;
            }
            call.write_ref(2, status) as i32
        }
    );
    r!(
        "DCC_SetGuildMemberNickname",
        "iis",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, uid, is_member)) = guild_user_ids(state, call.cell(0), call.cell(1))
            else {
                return 0;
            };
            if !is_member {
                return 1;
            }
            rest_legacy(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/members/{uid}"),
                Some(json!({ "nick": call.string(2) })),
            )
        }
    );
    r!(
        "DCC_SetGuildMemberVoiceChannel",
        "iii",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, uid, is_member)) = guild_user_ids(state, call.cell(0), call.cell(1))
            else {
                return 0;
            };
            let channel_id = {
                let inner = lock(state);
                match inner.cache.channel(call.cell(2)) {
                    Some(c) => c.id.clone(),
                    None => return 0,
                }
            };
            if !is_member {
                return 1;
            }
            rest_legacy(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/members/{uid}"),
                Some(json!({ "channel_id": channel_id })),
            )
        }
    );
    r!(
        "DCC_AddGuildMemberRole",
        "iii",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, uid, is_member)) = guild_user_ids(state, call.cell(0), call.cell(1))
            else {
                return 0;
            };
            let rid = {
                let inner = lock(state);
                match inner.cache.role(call.cell(2)) {
                    Some(r) => r.id.clone(),
                    None => return 0,
                }
            };
            if !is_member {
                return 1;
            }
            rest_legacy(
                call,
                state,
                "PUT",
                format!("/guilds/{gid}/members/{uid}/roles/{rid}"),
                None,
            )
        }
    );
    r!(
        "DCC_RemoveGuildMemberRole",
        "iii",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, uid, is_member)) = guild_user_ids(state, call.cell(0), call.cell(1))
            else {
                return 0;
            };
            let rid = {
                let inner = lock(state);
                match inner.cache.role(call.cell(2)) {
                    Some(r) => r.id.clone(),
                    None => return 0,
                }
            };
            if !is_member {
                return 1;
            }
            rest_legacy(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}/members/{uid}/roles/{rid}"),
                None,
            )
        }
    );
    r!(
        "DCC_RemoveGuildMember",
        "ii",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let Some((gid, uid, is_member)) = guild_user_ids(state, call.cell(0), call.cell(1))
            else {
                return 0;
            };
            if !is_member {
                return 1;
            }
            rest_legacy(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}/members/{uid}"),
                None,
            )
        }
    );
    r!(
        "DCC_FetchGuildMemberPermissions",
        "ssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&uid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/permissions/member/{uid}"),
                None,
                2,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_GetGuildCachedMemberCount",
        "ir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            guild_int(call, state, 1, |g| g.member_count)
        }
    );
    r!(
        "DCC_FetchGuildMember",
        "ssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&uid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/members/{uid}"),
                None,
                2,
                hook_member(gid),
            )
        }
    );
    r!(
        "DCC_ListGuildMembers",
        "sisssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let limit = call.cell(1);
            let after = call.string(2);
            if !snowflake_ok(&gid) || !(1..=1000).contains(&limit) || !opt_snowflake_ok(&after) {
                return 0;
            }
            let mut path = format!("/guilds/{gid}/members?limit={limit}");
            if !after.is_empty() {
                path.push_str(&format!("&after={after}"));
            }
            rest_cb(call, state, "GET", path, None, 3, hook_member_list(gid))
        }
    );
    r!(
        "DCC_SearchGuildMembers",
        "ssissv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            let query_text = call.string(1);
            let limit = call.cell(2);
            if !snowflake_ok(&gid)
                || !(1..=1000).contains(&limit)
                || query_text.is_empty()
                || query_text.len() > 100
                || has_control(&query_text)
            {
                return 0;
            }
            let path = format!(
                "/guilds/{gid}/members/search?query={}&limit={limit}",
                url_encode(&query_text)
            );
            rest_cb(call, state, "GET", path, None, 3, hook_member_list(gid))
        }
    );
    r!(
        "DCC_AddGuildMember",
        "sssssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            let token = call.string(2);
            if !snowflake_ok(&gid)
                || !snowflake_ok(&uid)
                || token.is_empty()
                || token.len() > 512
                || has_control(&token)
                || token.contains(' ')
                || !audit_ok(&call.string(4))
            {
                return 0;
            }
            let Some(mut options) = parse_options(
                &call.string(3),
                &[
                    ("nick", Kind::Str, 32),
                    ("roles", Kind::SnowArray, 0),
                    ("mute", Kind::Bool, 0),
                    ("deaf", Kind::Bool, 0),
                ],
                true,
                MAX_MEMBER_OPTIONS,
            ) else {
                return 0;
            };
            options["access_token"] = json!(token);
            rest_cb(
                call,
                state,
                "PUT",
                format!("/guilds/{gid}/members/{uid}"),
                Some(options),
                5,
                hook_member(gid),
            )
        }
    );
    r!(
        "DCC_ModifyGuildMember",
        "ssssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&uid) || !audit_ok(&call.string(3)) {
                return 0;
            }
            let Some(options) = parse_options(
                &call.string(2),
                &[
                    ("nick", Kind::StrNull, 32),
                    ("roles", Kind::SnowArray, 0),
                    ("mute", Kind::Bool, 0),
                    ("deaf", Kind::Bool, 0),
                    ("channel_id", Kind::SnowNull, 0),
                    ("communication_disabled_until", Kind::IsoNull, 0),
                    ("flags", Kind::UInt, 0),
                ],
                false,
                MAX_MEMBER_OPTIONS,
            ) else {
                return 0;
            };
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/members/{uid}"),
                Some(options),
                4,
                hook_member(gid),
            )
        }
    );
    r!(
        "DCC_TimeoutGuildMember",
        "ssssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            let until = call.string(2);
            if !snowflake_ok(&gid)
                || !snowflake_ok(&uid)
                || !audit_ok(&call.string(3))
                || (!until.is_empty() && !iso8601_ok(&until))
            {
                return 0;
            }
            let body = json!({
                "communication_disabled_until": if until.is_empty() {
                    Json::Null
                } else {
                    json!(until)
                },
            });
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/members/{uid}"),
                Some(body),
                4,
                hook_member(gid),
            )
        }
    );
    r!(
        "DCC_ModifyCurrentGuildMember",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) || !audit_ok(&call.string(2)) {
                return 0;
            }
            let Some(options) = parse_options(
                &call.string(1),
                &[
                    ("nick", Kind::StrNull, 32),
                    ("avatar", Kind::DataUriNull, 0),
                    ("banner", Kind::DataUriNull, 0),
                    ("bio", Kind::StrNull, 190),
                ],
                false,
                MAX_MEMBER_OPTIONS,
            ) else {
                return 0;
            };
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/members/@me"),
                Some(options),
                3,
                hook_member(gid),
            )
        }
    );
    r!(
        "DCC_FetchCurrentUserGuildMember",
        "sssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let gid = call.string(0);
            if !snowflake_ok(&gid) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "GET",
                format!("/users/@me/guilds/{gid}/member"),
                None,
                1,
                hook_member(gid),
            )
        }
    );
    r!(
        "DCC_KickGuildMember",
        "sssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !snowflake_ok(&uid) || !audit_ok(&call.string(2)) {
                return 0;
            }
            rest_cb(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}/members/{uid}"),
                None,
                3,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_AddGuildMemberRoleById",
        "ssssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid, rid) = (call.string(0), call.string(1), call.string(2));
            if !snowflake_ok(&gid)
                || !snowflake_ok(&uid)
                || !snowflake_ok(&rid)
                || !audit_ok(&call.string(3))
            {
                return 0;
            }
            rest_cb(
                call,
                state,
                "PUT",
                format!("/guilds/{gid}/members/{uid}/roles/{rid}"),
                None,
                4,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_RemoveGuildMemberRoleById",
        "ssssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid, rid) = (call.string(0), call.string(1), call.string(2));
            if !snowflake_ok(&gid)
                || !snowflake_ok(&uid)
                || !snowflake_ok(&rid)
                || !audit_ok(&call.string(3))
            {
                return 0;
            }
            rest_cb(
                call,
                state,
                "DELETE",
                format!("/guilds/{gid}/members/{uid}/roles/{rid}"),
                None,
                4,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_GetGuildVoiceState",
        "ssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !opt_snowflake_ok(&uid) {
                return 0;
            }
            let who = if uid.is_empty() {
                "@me".to_string()
            } else {
                uid
            };
            rest_cb(
                call,
                state,
                "GET",
                format!("/guilds/{gid}/voice-states/{who}"),
                None,
                2,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_ModifyGuildVoiceState",
        "ssssssv",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            if !snowflake_ok(&gid) || !opt_snowflake_ok(&uid) || !audit_ok(&call.string(3)) {
                return 0;
            }
            let Some(options) = parse_options(
                &call.string(2),
                &[
                    ("channel_id", Kind::SnowNull, 0),
                    ("suppress", Kind::Bool, 0),
                    ("request_to_speak_timestamp", Kind::IsoNull, 0),
                ],
                false,
                MAX_MEMBER_OPTIONS,
            ) else {
                return 0;
            };
            let who = if uid.is_empty() {
                "@me".to_string()
            } else {
                uid
            };
            rest_cb(
                call,
                state,
                "PATCH",
                format!("/guilds/{gid}/voice-states/{who}"),
                Some(options),
                4,
                |_: &mut Inner, _: i32, _: &str| {},
            )
        }
    );
    r!(
        "DCC_UpdateVoiceState",
        "ssii",
        |call: &mut NativeCall, state: &Shared| {
            let Some(payload) = voice_state_payload(
                &call.string(0),
                &call.string(1),
                call.cell(2) != 0,
                call.cell(3) != 0,
            ) else {
                return 0;
            };
            crate::transport::send_gateway_payload(state, payload) as i32
        }
    );
    r!(
        "DCC_RequestGuildMembers",
        "ssiiss",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let csv = call.string(5);
            let mut user_ids = Vec::new();
            if !csv.is_empty() {
                for part in csv.split(',') {
                    let trimmed = part.trim_matches([' ', '\t']);
                    if trimmed.is_empty() {
                        return 0;
                    }
                    user_ids.push(trimmed.to_string());
                }
            }
            let Some(payload) = request_members_payload(
                &call.string(0),
                &call.string(1),
                call.cell(2),
                call.cell(3) != 0,
                &call.string(4),
                &user_ids,
            ) else {
                return 0;
            };
            crate::transport::send_gateway_payload(state, payload) as i32
        }
    );
    r!(
        "DCC_GetGuildMemberAvatar",
        "iiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            member_str(call, state, 2, |m| &m.avatar)
        }
    );
    r!(
        "DCC_GetGuildMemberBanner",
        "iiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            member_str(call, state, 2, |m| &m.banner)
        }
    );
    r!(
        "DCC_GetGuildMemberFlags",
        "iirr",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let flags = {
                let inner = lock(state);
                match inner.cache.member(call.cell(0), call.cell(1)) {
                    Some(m) => m.flags,
                    None => return 0,
                }
            };
            let (low, high) = split_u64(flags);
            (call.write_ref(2, low) && call.write_ref(3, high)) as i32
        }
    );
    r!(
        "DCC_GetGuildMemberJoinedAt",
        "iiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            member_str(call, state, 2, |m| &m.joined_at)
        }
    );
    r!(
        "DCC_GetGuildMemberPremiumSince",
        "iiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            member_str(call, state, 2, |m| &m.premium_since)
        }
    );
    r!(
        "DCC_GetGuildMemberCommunicationDisabledUntil",
        "iiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            member_str(call, state, 2, |m| &m.communication_disabled_until)
        }
    );
    r!(
        "DCC_IsGuildMemberMuted",
        "iir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            member_int(call, state, 2, |m| m.mute as i64)
        }
    );
    r!(
        "DCC_IsGuildMemberDeafened",
        "iir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            member_int(call, state, 2, |m| m.deaf as i64)
        }
    );
    r!(
        "DCC_IsGuildMemberPending",
        "iir",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            member_int(call, state, 2, |m| m.pending as i64)
        }
    );
    r!(
        "DCC_GetMemberAvatarCdnUrl",
        "ssssiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid, hash) = (call.string(0), call.string(1), call.string(2));
            if !snowflake_ok(&gid) || !snowflake_ok(&uid) {
                return 0;
            }
            match cdn_url(
                &format!("guilds/{gid}/users/{uid}/avatars/{hash}"),
                &hash,
                &call.string(3),
                call.cell(4),
            ) {
                Some(url) => {
                    let _ = write_str(call, 5, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetMemberBannerCdnUrl",
        "ssssiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid, hash) = (call.string(0), call.string(1), call.string(2));
            if !snowflake_ok(&gid) || !snowflake_ok(&uid) {
                return 0;
            }
            match cdn_url(
                &format!("guilds/{gid}/users/{uid}/banners/{hash}"),
                &hash,
                &call.string(3),
                call.cell(4),
            ) {
                Some(url) => {
                    let _ = write_str(call, 5, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetCachedMemberAvatarUrl",
        "iisiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid, member_avatar, user_avatar, discriminator) = {
                let inner = lock(state);
                let Some(g) = inner.cache.guild(call.cell(0)) else {
                    return 0;
                };
                let Some(m) = g.member(call.cell(1)) else {
                    return 0;
                };
                let Some(u) = inner.cache.user(call.cell(1)) else {
                    return 0;
                };
                (
                    g.id.clone(),
                    u.id.clone(),
                    m.avatar.clone(),
                    u.avatar.clone(),
                    u.discriminator.clone(),
                )
            };
            let format = call.string(2);
            let size = call.cell(3);
            // Urutan C++: avatar per-guild -> avatar user -> default.
            let url = if !member_avatar.is_empty() {
                cdn_url(
                    &format!("guilds/{gid}/users/{uid}/avatars/{member_avatar}"),
                    &member_avatar,
                    &format,
                    size,
                )
            } else if !user_avatar.is_empty() {
                cdn_url(
                    &format!("avatars/{uid}/{user_avatar}"),
                    &user_avatar,
                    &format,
                    size,
                )
            } else {
                default_avatar_url(&uid, &discriminator)
            };
            match url {
                Some(url) => {
                    let _ = write_str(call, 4, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetCachedMemberBannerUrl",
        "iisiS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid, banner) = {
                let inner = lock(state);
                let Some(g) = inner.cache.guild(call.cell(0)) else {
                    return 0;
                };
                match g.member(call.cell(1)) {
                    Some(m) if !m.banner.is_empty() => {
                        let uid = inner
                            .cache
                            .user(call.cell(1))
                            .map(|u| u.id.clone())
                            .unwrap_or_default();
                        (g.id.clone(), uid, m.banner.clone())
                    }
                    _ => return 0,
                }
            };
            if !snowflake_ok(&uid) {
                return 0;
            }
            match cdn_url(
                &format!("guilds/{gid}/users/{uid}/banners/{banner}"),
                &banner,
                &call.string(2),
                call.cell(3),
            ) {
                Some(url) => {
                    let _ = write_str(call, 4, &url);
                    1
                }
                None => 0,
            }
        }
    );
    r!(
        "DCC_GetMemberPresenceStatus",
        "ssS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            let status = if snowflake_ok(&gid) && snowflake_ok(&uid) {
                lock(state)
                    .cache
                    .member_presence(&gid, &uid)
                    .map(|p| p.status.clone())
            } else {
                None
            };
            match status {
                Some(s) => {
                    let _ = write_str(call, 2, &s);
                    1
                }
                None => {
                    let _ = write_str(call, 2, "");
                    0
                }
            }
        }
    );
    r!(
        "DCC_GetMemberPresenceJson",
        "ssS",
        |call: &mut NativeCall, state: &Shared| {
            let _ = (&call, state);
            let (gid, uid) = (call.string(0), call.string(1));
            let text = if snowflake_ok(&gid) && snowflake_ok(&uid) {
                lock(state).cache.member_presence(&gid, &uid).map(|p| {
                    format!(
                        "{{\"status\":\"{}\",\"activities\":{},\"client_status\":{}}}",
                        p.status, p.activities_json, p.client_status_json
                    )
                })
            } else {
                None
            };
            match text {
                Some(t) => {
                    let _ = write_str(call, 2, &t);
                    1
                }
                None => {
                    let _ = write_str(call, 2, "");
                    0
                }
            }
        }
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_177_natives() {
        assert_eq!(NATIVE_NAMES.len(), 177);
        let mut sorted = NATIVE_NAMES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 177, "nama native duplikat");
        // Hitung panggilan registrasi nyata di register().
        let src = include_str!("natives_guild.rs");
        assert_eq!(src.matches("r!(\n        \"DCC_").count(), 177);
        for name in NATIVE_NAMES {
            assert!(
                src.contains(&format!("r!(\n        \"{name}\"")),
                "{name} ada di NATIVE_NAMES tapi tidak didaftarkan"
            );
        }
    }

    fn fixture_cache() -> (Cache, i32, i32, i32) {
        let mut cache = Cache::new();
        let guild = cache.upsert_guild(&json!({
            "id": "111111111111111111",
            "name": "Guild Uji",
            "owner_id": "222222222222222222",
            "description": "deskripsi",
            "icon": "a_abc123",
            "verification_level": 2,
            "mfa_level": 1,
            "premium_tier": 3,
            "member_count": 42,
            "approximate_member_count": 40,
            "widget_enabled": true,
            "features": ["COMMUNITY", "NEWS"],
            "roles": [{
                "id": "333333333333333333",
                "name": "Admin",
                "color": 0xff0000,
                "hoist": true,
                "position": 5,
                "permissions": "8589934599",
                "mentionable": true,
                "managed": false,
                "flags": 3,
                "icon": "iconhash",
                "unicode_emoji": "🔥",
                "tags": {"bot_id": "444444444444444444"}
            }],
            "members": [{
                "user": {
                    "id": "555555555555555555",
                    "username": "farhan",
                    "discriminator": "0",
                    "avatar": "useravatar"
                },
                "nick": "Far",
                "roles": ["333333333333333333"],
                "joined_at": "2026-01-01T00:00:00.000000+00:00",
                "mute": true,
                "pending": false,
                "flags": 2
            }]
        }));
        let role = cache.role_handle("333333333333333333");
        let user = cache.user_handle("555555555555555555");
        (cache, guild, role, user)
    }

    #[test]
    fn getter_fixture_guild_role_member() {
        let (cache, guild, role, user) = fixture_cache();
        assert!(guild != 0 && role != 0 && user != 0);
        let g = cache.guild(guild).unwrap();
        assert_eq!(g.name, "Guild Uji");
        assert_eq!(g.owner_id, "222222222222222222");
        assert_eq!(g.verification_level, 2);
        assert_eq!(g.member_count, 42);
        assert_eq!(g.features.join(","), "COMMUNITY,NEWS");
        assert!(g.has_feature("NEWS"));
        assert_eq!(g.roles, vec![role]);
        assert_eq!(cache.guild_handle("111111111111111111"), guild);
        assert_eq!(cache.find_guild_by_name("Guild Uji").unwrap().handle, guild);

        let r = cache.role(role).unwrap();
        assert_eq!(r.name, "Admin");
        assert_eq!(r.color, 0xff0000);
        assert!(r.hoist && r.mentionable && !r.managed);
        // permissions 8589934599 = 2*2^32 + 7 -> high 2, low 7.
        assert_eq!(split_u64(r.permissions), (7, 2));
        assert_eq!(split_u64(r.flags), (3, 0));

        let m = cache.member(guild, user).unwrap();
        assert_eq!(m.nick, "Far");
        assert_eq!(m.roles, vec![role]);
        assert!(m.mute && !m.pending);
        assert_eq!(split_u64(m.flags), (2, 0));
        assert_eq!(m.status.as_i32(), 0); // INVALID -> getter status 0
    }

    #[test]
    fn cdn_url_payload() {
        // Hash animasi tanpa format -> gif; webp animasi + animated=true.
        assert_eq!(
            cdn_url("icons/111/a_abc", "a_abc", "", 0).unwrap(),
            "https://cdn.discordapp.com/icons/111/a_abc.gif"
        );
        assert_eq!(
            cdn_url("icons/111/a_abc", "a_abc", "webp", 128).unwrap(),
            "https://cdn.discordapp.com/icons/111/a_abc.webp?size=128&animated=true"
        );
        assert_eq!(
            cdn_url("role-icons/333/iconhash", "iconhash", "png", 0).unwrap(),
            "https://cdn.discordapp.com/role-icons/333/iconhash.png"
        );
        assert!(cdn_url("icons/111/abc", "abc", "bmp", 0).is_none());
        assert!(cdn_url("icons/111/abc", "abc", "", 100).is_none());
        assert!(cdn_url("icons/111/", "", "", 0).is_none());
        assert_eq!(
            widget_png_url("111111111111111111", "banner2").unwrap(),
            "https://discord.com/api/guilds/111111111111111111/widget.png?style=banner2"
        );
        assert!(widget_png_url("111", "").is_some());
        assert!(widget_png_url("abc", "").is_none());
        assert!(widget_png_url("111", "poster").is_none());
        // Default avatar akun migrasi: (id >> 22) % 6.
        let id: u64 = 555555555555555555;
        assert_eq!(
            default_avatar_url("555555555555555555", "0").unwrap(),
            format!(
                "https://cdn.discordapp.com/embed/avatars/{}.png",
                (id >> 22) % 6
            )
        );
    }

    #[test]
    fn options_payload_validation() {
        // Role options: whitelist + color range + name non-empty.
        assert!(parse_role_options(r#"{"name":"Mod","color":255}"#, false).is_some());
        assert!(parse_role_options("", true).is_some());
        assert!(parse_role_options("", false).is_none());
        assert!(parse_role_options(r#"{"color":16777216}"#, false).is_none());
        assert!(parse_role_options(r#"{"name":""}"#, false).is_none());
        assert!(parse_role_options(r#"{"unknown":1}"#, false).is_none());
        assert!(parse_role_options(r#"{"permissions":"123"}"#, false).is_some());
        assert!(parse_role_options(r#"{"permissions":123}"#, false).is_none());
        // Guild options guild-flavor.
        let specs = [("name", Kind::GStr, 0), ("afk_timeout", Kind::Int, 0)];
        assert!(parse_options(r#"{"name":"X"}"#, &specs, false, MAX_GUILD_OPTIONS).is_some());
        assert!(parse_options(r#"{"name":1}"#, &specs, false, MAX_GUILD_OPTIONS).is_none());
        assert!(parse_options("bukan json", &specs, false, MAX_GUILD_OPTIONS).is_none());
        // Member options: snowflake array + iso-or-null.
        let specs = [
            ("roles", Kind::SnowArray, 0),
            ("communication_disabled_until", Kind::IsoNull, 0),
        ];
        assert!(parse_options(
            r#"{"roles":["333333333333333333"],"communication_disabled_until":null}"#,
            &specs,
            false,
            MAX_MEMBER_OPTIONS
        )
        .is_some());
        assert!(parse_options(r#"{"roles":["abc"]}"#, &specs, false, MAX_MEMBER_OPTIONS).is_none());
    }

    #[test]
    fn scheduled_event_payload() {
        // STAGE/VOICE: channel wajib, metadata dilarang.
        let payload = scheduled_create_payload(
            "111111111111111111",
            "666666666666666666",
            "Event",
            "",
            "2027-01-01T10:00:00.000Z",
            "",
            2,
            2,
            "",
            "",
            "",
        )
        .unwrap();
        assert_eq!(payload["channel_id"], "666666666666666666");
        assert_eq!(payload["entity_metadata"], Json::Null);
        assert_eq!(payload["privacy_level"], 2);
        // EXTERNAL: channel kosong + end + location.
        let payload = scheduled_create_payload(
            "111111111111111111",
            "",
            "Event",
            "desc",
            "2027-01-01T10:00:00.000Z",
            "2027-01-01T12:00:00.000Z",
            2,
            3,
            r#"{"location":"Jakarta"}"#,
            "",
            "",
        )
        .unwrap();
        assert_eq!(payload["channel_id"], Json::Null);
        assert_eq!(payload["entity_metadata"]["location"], "Jakarta");
        // EXTERNAL tanpa end_time ditolak; privacy selain 2 ditolak.
        assert!(scheduled_create_payload(
            "111111111111111111",
            "",
            "Event",
            "",
            "2027-01-01T10:00:00.000Z",
            "",
            2,
            3,
            r#"{"location":"Jakarta"}"#,
            "",
            "",
        )
        .is_none());
        assert!(scheduled_create_payload(
            "111111111111111111",
            "666666666666666666",
            "Event",
            "",
            "2027-01-01T10:00:00.000Z",
            "",
            1,
            2,
            "",
            "",
            "",
        )
        .is_none());
        // Modify: sentinel "-" = null, semua sentinel = ditolak.
        let payload =
            scheduled_modify_payload("-", "", "-", "", "-", -1, -1, "null", -1, "-", "null")
                .unwrap();
        assert_eq!(payload["channel_id"], Json::Null);
        assert_eq!(payload["description"], Json::Null);
        assert!(scheduled_modify_payload("", "", "", "", "", -1, -1, "", -1, "", "",).is_none());
    }

    #[test]
    fn gateway_payload_validation() {
        let payload = voice_state_payload("111111111111111111", "", true, false).unwrap();
        assert_eq!(payload["op"], 4);
        assert_eq!(payload["d"]["channel_id"], Json::Null);
        assert_eq!(payload["d"]["self_mute"], true);
        assert!(voice_state_payload("abc", "", false, false).is_none());

        let payload = request_members_payload(
            "111111111111111111",
            "",
            0,
            true,
            "nonce1",
            &["555555555555555555".to_string()],
        )
        .unwrap();
        assert_eq!(payload["op"], 8);
        assert_eq!(payload["d"]["presences"], true);
        assert_eq!(payload["d"]["user_ids"][0], "555555555555555555");
        // presences false tetap disertakan (C++/gateway.rs).
        let payload = request_members_payload("111111111111111111", "", 0, false, "", &[]).unwrap();
        assert_eq!(payload["d"]["presences"], false);
        assert_eq!(payload["d"]["query"], "");
        assert_eq!(payload["d"]["limit"], 0);
        assert!(
            request_members_payload("111111111111111111", "far", -1, false, "", &[],).is_none()
        );
        assert!(request_members_payload(
            "111111111111111111",
            "far",
            0,
            false,
            "nonce-yang-terlalu-panjang-lebih-dari-32-byte",
            &[],
        )
        .is_none());
    }

    #[test]
    fn misc_validation() {
        assert!(text_ok("nama", 100, false));
        assert!(!text_ok("", 100, false));
        assert!(!text_ok("a\nb", 100, true));
        assert!(code_ok("AbC-123_x"));
        assert!(!code_ok("kode/jelek"));
        assert!(timestamp_ok("2026-12-21T00:00:00.000Z"));
        assert!(iso8601_ok("2026-12-21T00:00:00+07:00"));
        assert!(!iso8601_ok("2026-12-21 00:00:00"));
        assert_eq!(
            parse_role_list("111,222").unwrap(),
            vec!["111".to_string(), "222".to_string()]
        );
        assert!(parse_role_list("111,abc").is_none());
        assert_eq!(url_encode("a b&c"), "a%20b%26c");
        assert_eq!(
            query(&[("limit", "10".into()), ("after", "111".into())]),
            "?limit=10&after=111"
        );
    }
}
