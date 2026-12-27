//! Native domain user (27) + emoji/sticker/soundboard (42) + webhook/invite
//! (26) = 95 native `DCC_`, port 1:1 dari plugin C++ Farhan
//! (`natives.cpp`, `natives_member.cpp`, `natives_guild.cpp`,
//! `natives_emoji.cpp`, `natives_webhook.cpp`; signature persis
//! `discord-connector.inc` 0.3.9, lihat QA-LEDGER.md).
//!
//! Getter membaca `Inner.cache`; native REST antre lewat
//! `ctx::rest_async_opts`/`rest_multipart_async` dengan callback Pawn
//! `(status, body[], extra...)` (callback di indeks `cb_idx`, format di
//! `cb_idx + 1`, varargs sesudahnya). Rute webhook-token memakai
//! `skip_auth` (Discord menolak auth bot di sana), audit reason lewat
//! `RequestOptions`. Hook respons hanya memutasi cache, persis hook C++
//! (webhook/invite tanpa hook). Kegagalan lokal sesudah validasi (file
//! tak terbaca, application id belum diketahui) menjawab callback
//! bernama sekali dengan status 0, fire-and-forget mengembalikan 0.
//!
//! Signature ABI: `i` cell, `f` float, `s` string masuk, `S` string
//! keluar (+ `i` ukuran sesudahnya), `r` reference, `v` varargs callback.
//! Token webhook/invite code tidak pernah masuk log dari file ini
//! (file ini tidak me-log apa pun).

use crate::ctx::{
    callback_extra, deliver_callback, lock, reg, rest_async_opts, rest_multipart_async,
    snowflake_ok, write_str, Inner, Shared,
};
use crate::rest::{Method, MultipartPart, RequestOptions, RestResponse};
use samp_plugin_sdk::{Host, NativeCall};
use serde_json::{json, Value};

/// Tabel 95 native slice ini: (nama, signature ABI). Urutan = ledger
/// (user, emoji, webhook). Test memastikan hitungan + registrasi cocok.
pub const NATIVES: &[(&str, &str)] = &[
    // user (27)
    ("DCC_FindUserByName", "ss"),
    ("DCC_FindUserById", "s"),
    ("DCC_GetUserName", "iSi"),
    ("DCC_GetUserId", "iSi"),
    ("DCC_GetUserDiscriminator", "iSi"),
    ("DCC_IsUserBot", "ir"),
    ("DCC_IsUserVerified", "ir"),
    ("DCC_FetchCurrentUserGuilds", "ssiissv"),
    ("DCC_FetchUser", "sssv"),
    ("DCC_FetchCurrentUser", "ssv"),
    ("DCC_ModifyCurrentUser", "sssv"),
    ("DCC_ListCurrentUserGuilds", "ississv"),
    ("DCC_LeaveGuild", "sssv"),
    ("DCC_ListCurrentUserConnections", "ssv"),
    ("DCC_GetUserGlobalName", "iSi"),
    ("DCC_GetUserAvatar", "iSi"),
    ("DCC_GetUserBanner", "iSi"),
    ("DCC_GetUserAccentColor", "ir"),
    ("DCC_GetUserFlags", "irr"),
    ("DCC_GetUserPublicFlags", "irr"),
    ("DCC_GetUserPremiumType", "ir"),
    ("DCC_GetUserBannerColor", "iSi"),
    ("DCC_GetUserAvatarCdnUrl", "ssssiSi"),
    ("DCC_GetUserBannerCdnUrl", "sssiSi"),
    ("DCC_GetDefaultAvatarCdnUrl", "ssSi"),
    ("DCC_GetCachedUserAvatarUrl", "isiSi"),
    ("DCC_GetCachedUserBannerUrl", "isiSi"),
    // emoji/sticker/soundboard (42)
    ("DCC_CreateEmoji", "ss"),
    ("DCC_DeleteEmoji", "i"),
    ("DCC_GetEmojiName", "iSi"),
    ("DCC_GetGuildEmojiCount", "ir"),
    ("DCC_GetGuildStickerCount", "ir"),
    ("DCC_FetchGuildEmojis", "sssv"),
    ("DCC_CreateGuildEmoji", "ssssssssv"),
    ("DCC_FetchGuildEmoji", "ssssv"),
    ("DCC_ModifyGuildEmoji", "sssissssv"),
    ("DCC_DeleteGuildEmoji", "sssssv"),
    ("DCC_FetchGuildStickers", "sssv"),
    ("DCC_CreateGuildSticker", "ssssssssv"),
    ("DCC_FetchGuildSticker", "ssssv"),
    ("DCC_ModifyGuildSticker", "sssissssv"),
    ("DCC_DeleteGuildSticker", "sssssv"),
    ("DCC_FetchSticker", "sssv"),
    ("DCC_FetchStickerPacks", "ssv"),
    ("DCC_FetchStickerPack", "sssv"),
    ("DCC_FetchSoundboardDefaultSounds", "ssv"),
    ("DCC_FetchGuildSoundboardSounds", "sssv"),
    ("DCC_CreateGuildSoundboardSound", "ssssfsssssv"),
    ("DCC_FetchGuildSoundboardSound", "ssssv"),
    ("DCC_ModifyGuildSoundboardSound", "sssfssissssv"),
    ("DCC_DeleteGuildSoundboardSound", "sssssv"),
    ("DCC_SendSoundboardSound", "sssssv"),
    ("DCC_RequestSoundboardSounds", "s"),
    ("DCC_GetCachedGuildEmojiCount", "sr"),
    ("DCC_GetCachedGuildEmoji", "si"),
    ("DCC_GetEmojiId", "iSi"),
    ("DCC_IsEmojiAnimated", "ir"),
    ("DCC_GetCachedGuildStickerCount", "sr"),
    ("DCC_GetCachedGuildSticker", "siSSii"),
    ("DCC_GetCachedGuildSoundCount", "sr"),
    ("DCC_GetCachedGuildSound", "siSSii"),
    ("DCC_FetchApplicationEmojis", "sssv"),
    ("DCC_CreateApplicationEmoji", "sssssssv"),
    ("DCC_FetchApplicationEmoji", "ssssv"),
    ("DCC_ModifyApplicationEmoji", "ssssssv"),
    ("DCC_DeleteApplicationEmoji", "sssssv"),
    ("DCC_GetCachedApplicationEmojiCount", "sr"),
    ("DCC_GetEmojiCdnUrl", "sisiSi"),
    ("DCC_GetStickerCdnUrl", "siiSi"),
    // webhook/invite (26)
    ("DCC_CreateChannelWebhook", "ssssssv"),
    ("DCC_GetChannelWebhooks", "sssv"),
    ("DCC_GetGuildWebhooks", "sssv"),
    ("DCC_GetWebhook", "sssv"),
    ("DCC_ModifyWebhook", "sssssssv"),
    ("DCC_DeleteWebhook", "ssssv"),
    ("DCC_GetWebhookWithToken", "ssssv"),
    ("DCC_ModifyWebhookWithToken", "ssssssv"),
    ("DCC_DeleteWebhookWithToken", "ssssv"),
    ("DCC_ExecuteWebhook", "sssssssisisissssv"),
    ("DCC_ExecuteWebhookWithFile", "ssssssssisisssissssv"),
    ("DCC_ExecuteSlackWebhook", "sssisssv"),
    ("DCC_ExecuteGitHubWebhook", "sssisssv"),
    ("DCC_GetWebhookMessage", "ssssssv"),
    ("DCC_EditWebhookMessage", "sssissssisssv"),
    ("DCC_DeleteWebhookMessage", "ssssssv"),
    ("DCC_GetInvite", "siisssv"),
    ("DCC_DeleteInvite", "ssssv"),
    ("DCC_GetInviteTargetUsers", "sssv"),
    ("DCC_UpdateInviteTargetUsers", "ssssv"),
    ("DCC_AddInviteTargetUser", "ssssv"),
    ("DCC_RemoveInviteTargetUser", "ssssv"),
    ("DCC_BulkAddInviteTargetUsers", "ssssv"),
    ("DCC_BulkDeleteInviteTargetUsers", "ssssv"),
    ("DCC_GetInviteTargetUsersJobStatus", "sssv"),
    ("DCC_ExecuteGitHubWebhookEx", "ssssissssv"),
];

type Hook = Box<dyn Fn(&mut Inner, &RestResponse) + Send>;

fn no_hook() -> Hook {
    Box::new(|_, _| {})
}

/// (callback, format, extra) dari argumen native; callback kosong =
/// fire-and-forget (format/varargs diabaikan, persis Prepare*Callback
/// C++). `None` = format/extra tidak valid, native mengembalikan 0.
fn callback_parts(
    call: &NativeCall,
    cb_idx: usize,
) -> Option<(String, String, Vec<samp_plugin_sdk::Value>)> {
    let callback = call.string(cb_idx);
    if callback.is_empty() {
        return Some((callback, String::new(), Vec::new()));
    }
    let format = call.string(cb_idx + 1);
    let extra = callback_extra(call, cb_idx + 2, &format)?;
    Some((callback, format, extra))
}

fn request_options(audit: &str, skip_auth: bool, headers: Vec<(String, String)>) -> RequestOptions {
    let mut options = RequestOptions::default();
    if !audit.is_empty() {
        options = options.audit_reason(audit.to_string());
    }
    if skip_auth {
        options = options.skip_auth();
    }
    for (name, value) in headers {
        options = options.header(name, value);
    }
    options
}

/// REST async JSON: `body` string JSON ("" = tanpa body).
#[allow(clippy::too_many_arguments)]
fn rest(
    call: &mut NativeCall,
    state: &Shared,
    method: &str,
    path: String,
    body: String,
    audit: &str,
    skip_auth: bool,
    cb_idx: usize,
    hook: Hook,
) -> i32 {
    rest_headers(
        call,
        state,
        method,
        path,
        body,
        audit,
        skip_auth,
        Vec::new(),
        cb_idx,
        hook,
    )
}

#[allow(clippy::too_many_arguments)]
fn rest_headers(
    call: &mut NativeCall,
    state: &Shared,
    method: &str,
    path: String,
    body: String,
    audit: &str,
    skip_auth: bool,
    headers: Vec<(String, String)>,
    cb_idx: usize,
    hook: Hook,
) -> i32 {
    let Some((callback, format, extra)) = callback_parts(call, cb_idx) else {
        return 0;
    };
    let Ok(method) = Method::parse(method) else {
        return 0;
    };
    let body = if body.is_empty() {
        None
    } else {
        match serde_json::from_str::<Value>(&body) {
            Ok(value) => Some(value),
            Err(_) => return 0,
        }
    };
    rest_async_opts(
        &call.host(),
        state,
        method,
        path,
        body,
        callback,
        format,
        extra,
        request_options(audit, skip_auth, headers),
        move |inner, response| hook(inner, response),
    )
}

/// REST async multipart: `payload_json` "" = tanpa payload_json.
#[allow(clippy::too_many_arguments)]
fn rest_multipart(
    call: &mut NativeCall,
    state: &Shared,
    method: &str,
    path: String,
    payload_json: String,
    parts: Vec<MultipartPart>,
    audit: &str,
    skip_auth: bool,
    cb_idx: usize,
    hook: Hook,
) -> i32 {
    let Some((callback, format, extra)) = callback_parts(call, cb_idx) else {
        return 0;
    };
    let Ok(method) = Method::parse(method) else {
        return 0;
    };
    rest_multipart_async(
        &call.host(),
        state,
        method,
        path,
        if payload_json.is_empty() {
            None
        } else {
            Some(payload_json)
        },
        parts,
        callback,
        format,
        extra,
        request_options(audit, skip_auth, Vec::new()),
        move |inner, response| hook(inner, response),
    )
}

/// Kegagalan lokal sesudah validasi (file tak terbaca, application id
/// belum diketahui): callback bernama menerima status 0 sekali dan
/// native mengembalikan 1; fire-and-forget mengembalikan 0 (C++).
fn local_fail(call: &mut NativeCall, _state: &Shared, cb_idx: usize) -> i32 {
    if call.string(cb_idx).is_empty() {
        return 0;
    }
    let Some((callback, format, extra)) = callback_parts(call, cb_idx) else {
        return 0;
    };
    deliver_callback(&call.host(), &callback, &format, &extra, 0, "");
    1
}

// ---------------------------------------------------------------------------
// Validasi (angka/aturan dicopy dari validator C++)
// ---------------------------------------------------------------------------

fn has_control(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7f)
}

fn opt_snowflake(s: &str) -> bool {
    s.is_empty() || snowflake_ok(s)
}

fn audit_ok(s: &str) -> bool {
    s.len() <= 512 && !has_control(s)
}

/// Teks dengan batas codepoint; `no_control` = varian emoji/member,
/// tanpa itu = varian webhook (content boleh newline).
fn text_ok(s: &str, min: usize, max: usize, no_control: bool) -> bool {
    let n = s.chars().count();
    n >= min && n <= max && (!no_control || !has_control(s))
}

fn emoji_name_ok(name: &str) -> bool {
    (2..=32).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn sticker_desc_ok(desc: &str) -> bool {
    let n = desc.chars().count();
    !has_control(desc) && n != 1 && n <= 100
}

fn volume_ok(volume: f32) -> bool {
    volume == -1.0 || (volume.is_finite() && (0.0..=1.0).contains(&volume))
}

fn sound_emoji_ok(emoji_id: &str, emoji_name: &str) -> bool {
    !(!emoji_id.is_empty() && !emoji_name.is_empty())
        && opt_snowflake(emoji_id)
        && (emoji_name.is_empty() || text_ok(emoji_name, 1, 32, true))
}

/// CSV snowflake: spasi di sekitar entri diabaikan, duplikat dibuang
/// urutan tetap (C++ ParseSnowflakeCsv).
fn parse_csv(csv: &str, min: usize, max: usize) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for entry in csv.split(',') {
        let entry = entry.trim_matches([' ', '\t']);
        if entry.is_empty() {
            continue;
        }
        if !snowflake_ok(entry) {
            return None;
        }
        if !out.iter().any(|seen| seen == entry) {
            out.push(entry.to_string());
        }
    }
    if out.len() < min || out.len() > max {
        return None;
    }
    Some(out)
}

fn webhook_token_ok(token: &str) -> bool {
    (16..=255).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn invite_code_ok(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 64
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn webhook_name_ok(name: &str, allow_empty: bool) -> bool {
    if name.is_empty() {
        return allow_empty;
    }
    if !text_ok(name, 1, 80, true) {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    !lower.contains("clyde") && !lower.contains("discord")
}

fn base64_payload_ok(payload: &str) -> bool {
    if payload.is_empty() || payload.len() % 4 != 0 {
        return false;
    }
    let mut padding = 0usize;
    for (i, b) in payload.bytes().enumerate() {
        if b == b'=' {
            padding += 1;
            if padding > 2 || i + 2 < payload.len() {
                return false;
            }
        } else if padding > 0 || !(b.is_ascii_alphanumeric() || b == b'+' || b == b'/') {
            return false;
        }
    }
    true
}

/// Avatar webhook: "" (omit), "-" (clear, bila diizinkan), atau data URI
/// png/jpeg/gif base64 maks 2 MiB (C++ ValidateAvatarData; longgar soal
/// padding persis seperti aslinya).
fn avatar_data_ok(avatar: &str, allow_clear: bool) -> bool {
    if avatar.is_empty() || (allow_clear && avatar == "-") {
        return true;
    }
    let prefix_len = [
        "data:image/png;base64,",
        "data:image/jpeg;base64,",
        "data:image/gif;base64,",
    ]
    .iter()
    .filter(|p| avatar.starts_with(**p))
    .map(|p| p.len())
    .next()
    .unwrap_or(0);
    if prefix_len == 0 || avatar.len() > 2 * 1024 * 1024 || avatar.len() <= prefix_len {
        return false;
    }
    let mut padding = 0usize;
    for b in avatar[prefix_len..].bytes() {
        if b == b'=' {
            padding += 1;
        } else if padding != 0 || !(b.is_ascii_alphanumeric() || b == b'+' || b == b'/') {
            return false;
        }
    }
    padding <= 2
}

fn avatar_url_ok(url: &str) -> bool {
    url.is_empty()
        || (url.len() <= 2048
            && (url.starts_with("http://") || url.starts_with("https://"))
            && !url
                .bytes()
                .any(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'<' | b'>'))
            && !has_control(url))
}

/// Array JSON berisi objek (embeds/components). "" = omit (`None`);
/// `allow_empty_array` mengizinkan "[]" (edit webhook message).
fn parse_object_array(
    text: &str,
    max_items: usize,
    allow_empty_array: bool,
) -> Option<Option<Value>> {
    if text.is_empty() {
        return Some(None);
    }
    if text.len() > 128 * 1024 {
        return None;
    }
    let parsed: Value = serde_json::from_str(text).ok()?;
    let items = parsed.as_array()?;
    if items.len() > max_items || (!allow_empty_array && items.is_empty()) {
        return None;
    }
    if !items.iter().all(Value::is_object) {
        return None;
    }
    Some(Some(parsed))
}

/// allowed_mentions ketat: {parse:[roles|users|everyone], roles:[ids],
/// users:[ids], replied_user:bool}; "" = omit.
fn parse_allowed_mentions(text: &str) -> Option<Option<Value>> {
    if text.is_empty() {
        return Some(None);
    }
    if text.len() > 8192 {
        return None;
    }
    let parsed: Value = serde_json::from_str(text).ok()?;
    let obj = parsed.as_object()?;
    for (key, value) in obj {
        match key.as_str() {
            "parse" => {
                let items = value.as_array()?;
                if items.len() > 3
                    || !items
                        .iter()
                        .all(|e| matches!(e.as_str(), Some("roles" | "users" | "everyone")))
                {
                    return None;
                }
            }
            "roles" | "users" => {
                let items = value.as_array()?;
                if items.len() > 100 || !items.iter().all(|e| e.as_str().is_some_and(snowflake_ok))
                {
                    return None;
                }
            }
            "replied_user" => {
                if !value.is_boolean() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(Some(parsed))
}

// ---------------------------------------------------------------------------
// File / data-URI (emoji image, sound)
// ---------------------------------------------------------------------------

const MAX_EMOJI_IMAGE: usize = 256 * 1024;
const MAX_STICKER_FILE: usize = 512 * 1024;
const MAX_SOUND_FILE: usize = 512 * 1024;
const MAX_UPLOAD: usize = 25 * 1024 * 1024;

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn sniff_image_mime(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn sniff_audio_mime(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"OggS") {
        Some("audio/ogg")
    } else if data.starts_with(b"ID3")
        || (data.len() >= 2 && data[0] == 0xff && data[1] & 0xe0 == 0xe0)
    {
        Some("audio/mpeg")
    } else {
        None
    }
}

fn data_uri_ok(uri: &str, audio: bool, max_decoded: usize) -> bool {
    let mimes: &[&str] = if audio {
        &["audio/mpeg", "audio/ogg"]
    } else {
        &["image/png", "image/jpeg", "image/gif", "image/webp"]
    };
    mimes.iter().any(|mime| {
        let prefix = format!("data:{mime};base64,");
        uri.strip_prefix(&prefix).is_some_and(|payload| {
            base64_payload_ok(payload) && payload.len() / 4 * 3 <= max_decoded
        })
    })
}

/// Tepat satu sumber (file XOR data URI), path masuk akal, data URI valid.
fn upload_source_ok(file: &str, data_uri: &str, audio: bool, max_size: usize) -> bool {
    if file.is_empty() == data_uri.is_empty() {
        return false;
    }
    if !file.is_empty() && (file.len() > 1024 || has_control(file)) {
        return false;
    }
    data_uri.is_empty() || data_uri_ok(data_uri, audio, max_size)
}

/// Baca file upload: `min_size` 1 untuk emoji/sticker/sound, 0 untuk
/// webhook file (C++ membedakan itu).
fn read_upload(path: &str, max_size: usize, min_size: usize) -> Option<Vec<u8>> {
    let data = std::fs::read(path).ok()?;
    if data.len() < min_size || data.len() > max_size {
        return None;
    }
    Some(data)
}

fn resolve_data_uri(file: &str, data_uri: &str, audio: bool, max_size: usize) -> Option<String> {
    if !data_uri.is_empty() {
        return Some(data_uri.to_string());
    }
    let data = read_upload(file, max_size, 1)?;
    let mime = if audio {
        sniff_audio_mime(&data)
    } else {
        sniff_image_mime(&data)
    }?;
    Some(format!("data:{mime};base64,{}", base64_encode(&data)))
}

fn sticker_content_type(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "apng" => Some("image/apng"),
        "gif" => Some("image/gif"),
        "json" => Some("application/json"),
        _ => None,
    }
}

fn file_basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

// ---------------------------------------------------------------------------
// CDN (Guild.cpp dcc_cdn)
// ---------------------------------------------------------------------------

fn cdn_size_ok(size: i32) -> bool {
    size == 0 || ((16..=4096).contains(&size) && size & (size - 1) == 0)
}

fn image_hash_ok(hash: &str) -> bool {
    !hash.is_empty()
        && hash.len() <= 128
        && hash.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// `animated_hash` = hash aset (awalan "a_" = animasi); `animated`
/// memaksa animasi (emoji). Format "" = gif bila animasi, else png.
fn build_image_url(
    path: &str,
    animated_hash: &str,
    format: &str,
    size: i32,
    animated: bool,
) -> Option<String> {
    if path.is_empty() || !cdn_size_ok(size) {
        return None;
    }
    let is_animated = animated || (animated_hash.len() > 2 && animated_hash.starts_with("a_"));
    let ext = match format {
        "" => {
            if is_animated {
                "gif"
            } else {
                "png"
            }
        }
        "png" | "jpg" | "webp" | "gif" => format,
        _ => return None,
    };
    let mut url = format!("https://cdn.discordapp.com/{path}.{ext}");
    let mut first_query = true;
    if size != 0 {
        url += &format!("?size={size}");
        first_query = false;
    }
    if ext == "webp" && is_animated {
        url += if first_query {
            "?animated=true"
        } else {
            "&animated=true"
        };
    }
    Some(url)
}

fn hash_cdn_url(path: &str, hash: &str, format: &str, size: i32) -> Option<String> {
    if !image_hash_ok(hash) {
        return None;
    }
    build_image_url(path, hash, format, size, false)
}

fn default_avatar_url(user_id: &str, discriminator: &str) -> Option<String> {
    let id: u64 = user_id.parse().ok().filter(|id| *id != 0)?;
    if !snowflake_ok(user_id) {
        return None;
    }
    let index = if discriminator.is_empty() || discriminator == "0" {
        (id >> 22) % 6
    } else {
        let disc: u64 = discriminator.parse().ok()?;
        if disc == 0 || disc > 9999 || !discriminator.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        disc % 5
    };
    Some(format!(
        "https://cdn.discordapp.com/embed/avatars/{index}.png"
    ))
}

fn sticker_cdn_url(sticker_id: &str, format_type: i32, size: i32) -> Option<String> {
    if !snowflake_ok(sticker_id) || !cdn_size_ok(size) {
        return None;
    }
    let mut url = match format_type {
        1 | 2 => format!("https://cdn.discordapp.com/stickers/{sticker_id}.png"),
        3 => {
            if size != 0 {
                return None;
            }
            format!("https://cdn.discordapp.com/stickers/{sticker_id}.json")
        }
        4 => format!("https://media.discordapp.net/stickers/{sticker_id}.gif"),
        _ => return None,
    };
    if size != 0 {
        url += &format!("?size={size}");
    }
    Some(url)
}

// ---------------------------------------------------------------------------
// Cache hook respons REST (persis hook C++; webhook/invite tanpa hook)
// ---------------------------------------------------------------------------

fn hook_body(status: u16, body: &str) -> Option<Value> {
    if status / 100 != 2 {
        return None;
    }
    serde_json::from_str(body).ok()
}

fn user_hook() -> Hook {
    Box::new(|inner, response| {
        if let Some(data) = hook_body(response.status, &response.body).filter(Value::is_object) {
            inner.cache.upsert_user(&data);
        }
    })
}

fn guild_emoji_list_hook(guild_id: String) -> Hook {
    Box::new(move |inner, response| {
        if let Some(data) = hook_body(response.status, &response.body).filter(Value::is_array) {
            inner.cache.replace_guild_emojis(&guild_id, &data);
        }
    })
}

fn guild_emoji_object_hook(guild_id: String) -> Hook {
    Box::new(move |inner, response| {
        if let Some(data) = hook_body(response.status, &response.body).filter(Value::is_object) {
            inner.cache.upsert_guild_emoji(&guild_id, &data);
        }
    })
}

fn app_emoji_list_hook(application_id: String) -> Hook {
    Box::new(move |inner, response| {
        if let Some(data) = hook_body(response.status, &response.body).filter(Value::is_array) {
            inner
                .cache
                .replace_application_emojis(&application_id, &data);
        }
    })
}

fn app_emoji_object_hook(application_id: String) -> Hook {
    Box::new(move |inner, response| {
        if let Some(data) = hook_body(response.status, &response.body).filter(Value::is_object) {
            inner.cache.upsert_application_emoji(&application_id, &data);
        }
    })
}

fn sticker_list_hook(guild_id: String) -> Hook {
    Box::new(move |inner, response| {
        if let Some(data) = hook_body(response.status, &response.body).filter(Value::is_array) {
            inner.cache.replace_guild_stickers(&guild_id, &data);
        }
    })
}

fn sticker_object_hook(guild_hint: String) -> Hook {
    Box::new(move |inner, response| {
        if let Some(data) = hook_body(response.status, &response.body).filter(Value::is_object) {
            inner.cache.upsert_sticker(&data, &guild_hint);
        }
    })
}

fn sticker_packs_hook(wrapped: bool) -> Hook {
    Box::new(move |inner, response| {
        let Some(data) = hook_body(response.status, &response.body).filter(Value::is_object) else {
            return;
        };
        let packs: Vec<&Value> = if wrapped {
            data.get("sticker_packs")
                .and_then(Value::as_array)
                .map(|a| a.iter().collect())
                .unwrap_or_default()
        } else {
            vec![&data]
        };
        for pack in packs {
            if let Some(stickers) = pack.get("stickers").and_then(Value::as_array) {
                for sticker in stickers {
                    inner.cache.upsert_sticker(sticker, "");
                }
            }
        }
    })
}

fn sound_list_hook(guild_id: String) -> Hook {
    Box::new(move |inner, response| {
        if let Some(data) = hook_body(response.status, &response.body).filter(Value::is_array) {
            inner.cache.replace_guild_sounds(&guild_id, &data);
        }
    })
}

fn sound_object_hook() -> Hook {
    Box::new(|inner, response| {
        if let Some(data) = hook_body(response.status, &response.body).filter(Value::is_object) {
            inner.cache.upsert_sound(&data);
        }
    })
}

/// "" = application bot ini (dari READY). `Err(true)` = id tak valid
/// (return 0 tanpa callback); `Err(false)` = belum diketahui (callback
/// status 0 / fire-and-forget 0), persis ResolveApplicationId C++.
fn resolve_application_id(state: &Shared, given: &str) -> Result<String, bool> {
    if !given.is_empty() {
        return if snowflake_ok(given) {
            Ok(given.to_string())
        } else {
            Err(true)
        };
    }
    let known = lock(state).application_id.clone();
    if snowflake_ok(&known) {
        Ok(known)
    } else {
        Err(false)
    }
}

/// options_json ModifyCurrentUser: hanya username (2..=32 byte, tanpa
/// kontrol), avatar/banner (data URI gambar atau null), maks 1 MiB,
/// minimal satu field.
fn modify_current_user_body(text: &str) -> Option<String> {
    if text.is_empty() || text.len() > 1024 * 1024 {
        return None;
    }
    let parsed: Value = serde_json::from_str(text).ok()?;
    let obj = parsed.as_object()?;
    if obj.is_empty() {
        return None;
    }
    for (key, value) in obj {
        let ok = match key.as_str() {
            "username" => value
                .as_str()
                .is_some_and(|s| (2..=32).contains(&s.len()) && !has_control(s)),
            "avatar" | "banner" => {
                value.is_null()
                    || value
                        .as_str()
                        .is_some_and(|s| data_uri_ok(s, false, usize::MAX / 4))
            }
            _ => false,
        };
        if !ok {
            return None;
        }
    }
    Some(parsed.to_string())
}

// ---------------------------------------------------------------------------
// Registrasi
// ---------------------------------------------------------------------------

pub fn register(host: &Host, state: &Shared) -> Result<(), String> {
    register_user(host, state)?;
    register_emoji(host, state)?;
    register_webhook(host, state)
}

fn register_user(host: &Host, state: &Shared) -> Result<(), String> {
    reg(host, "DCC_FindUserByName", "ss", state, |call, state| {
        let (name, discriminator) = (call.string(0), call.string(1));
        lock(state)
            .cache
            .find_user_by_name(&name, &discriminator)
            .map_or(0, |user| user.handle)
    })?;
    reg(host, "DCC_FindUserById", "s", state, |call, state| {
        lock(state).cache.user_handle(&call.string(0))
    })?;
    // Getter string user lama: return 1 bila tertulis, 0 user invalid.
    macro_rules! user_string {
        ($name:literal, $field:ident) => {
            reg(host, $name, "iSi", state, |call, state| {
                let value = lock(state)
                    .cache
                    .user(call.cell(0))
                    .map(|user| user.$field.clone());
                match value {
                    Some(value) => write_str(call, 1, &value),
                    None => 0,
                }
            })?;
        };
    }
    user_string!("DCC_GetUserName", username);
    user_string!("DCC_GetUserId", id);
    user_string!("DCC_GetUserDiscriminator", discriminator);
    macro_rules! user_ref {
        ($name:literal, $get:expr) => {
            reg(host, $name, "ir", state, |call, state| {
                let value: Option<i32> = lock(state).cache.user(call.cell(0)).map($get);
                match value {
                    Some(value) => call.write_ref(1, value) as i32,
                    None => 0,
                }
            })?;
        };
    }
    user_ref!("DCC_IsUserBot", |user: &crate::cache::User| user.bot as i32);
    user_ref!(
        "DCC_IsUserVerified",
        |user: &crate::cache::User| user.verified as i32
    );

    reg(
        host,
        "DCC_FetchCurrentUserGuilds",
        "ssiissv",
        state,
        |call, state| {
            let (before, after, limit, with_counts) = (
                call.string(0),
                call.string(1),
                call.cell(2),
                call.cell(3) != 0,
            );
            if !opt_snowflake(&before) || !opt_snowflake(&after) || !(1..=200).contains(&limit) {
                return 0;
            }
            let mut path = String::from("/users/@me/guilds?");
            if !before.is_empty() {
                path += &format!("before={before}&");
            }
            if !after.is_empty() {
                path += &format!("after={after}&");
            }
            path += &format!("limit={limit}");
            if with_counts {
                path += "&with_counts=true";
            }
            rest(
                call,
                state,
                "GET",
                path,
                String::new(),
                "",
                false,
                4,
                no_hook(),
            )
        },
    )?;
    reg(host, "DCC_FetchUser", "sssv", state, |call, state| {
        let user_id = call.string(0);
        if !snowflake_ok(&user_id) {
            return 0;
        }
        rest(
            call,
            state,
            "GET",
            format!("/users/{user_id}"),
            String::new(),
            "",
            false,
            1,
            user_hook(),
        )
    })?;
    reg(host, "DCC_FetchCurrentUser", "ssv", state, |call, state| {
        rest(
            call,
            state,
            "GET",
            "/users/@me".into(),
            String::new(),
            "",
            false,
            0,
            user_hook(),
        )
    })?;
    reg(
        host,
        "DCC_ModifyCurrentUser",
        "sssv",
        state,
        |call, state| match modify_current_user_body(&call.string(0)) {
            Some(body) => rest(
                call,
                state,
                "PATCH",
                "/users/@me".into(),
                body,
                "",
                false,
                1,
                user_hook(),
            ),
            None => 0,
        },
    )?;
    reg(
        host,
        "DCC_ListCurrentUserGuilds",
        "ississv",
        state,
        |call, state| {
            let (limit, before, after, with_counts) = (
                call.cell(0),
                call.string(1),
                call.string(2),
                call.cell(3) != 0,
            );
            if !(1..=200).contains(&limit) || !opt_snowflake(&before) || !opt_snowflake(&after) {
                return 0;
            }
            let mut path = format!("/users/@me/guilds?limit={limit}");
            if !before.is_empty() {
                path += &format!("&before={before}");
            }
            if !after.is_empty() {
                path += &format!("&after={after}");
            }
            if with_counts {
                path += "&with_counts=true";
            }
            rest(
                call,
                state,
                "GET",
                path,
                String::new(),
                "",
                false,
                4,
                no_hook(),
            )
        },
    )?;
    reg(host, "DCC_LeaveGuild", "sssv", state, |call, state| {
        let guild_id = call.string(0);
        if !snowflake_ok(&guild_id) {
            return 0;
        }
        rest(
            call,
            state,
            "DELETE",
            format!("/users/@me/guilds/{guild_id}"),
            String::new(),
            "",
            false,
            1,
            no_hook(),
        )
    })?;
    reg(
        host,
        "DCC_ListCurrentUserConnections",
        "ssv",
        state,
        |call, state| {
            rest(
                call,
                state,
                "GET",
                "/users/@me/connections".into(),
                String::new(),
                "",
                false,
                0,
                no_hook(),
            )
        },
    )?;

    user_string!("DCC_GetUserGlobalName", global_name);
    user_string!("DCC_GetUserAvatar", avatar);
    user_string!("DCC_GetUserBanner", banner);
    user_ref!("DCC_GetUserAccentColor", |user: &crate::cache::User| user
        .accent_color);
    macro_rules! user_flags {
        ($name:literal, $field:ident) => {
            reg(host, $name, "irr", state, |call, state| {
                let flags = lock(state).cache.user(call.cell(0)).map(|user| user.$field);
                match flags {
                    Some(flags) => {
                        (call.write_ref(1, flags as u32 as i32)
                            && call.write_ref(2, (flags >> 32) as u32 as i32))
                            as i32
                    }
                    None => 0,
                }
            })?;
        };
    }
    user_flags!("DCC_GetUserFlags", flags);
    user_flags!("DCC_GetUserPublicFlags", public_flags);
    user_ref!("DCC_GetUserPremiumType", |user: &crate::cache::User| user
        .premium_type);
    user_string!("DCC_GetUserBannerColor", banner_color);

    reg(
        host,
        "DCC_GetUserAvatarCdnUrl",
        "ssssiSi",
        state,
        |call, state| {
            let _ = state;
            let (user_id, hash) = (call.string(0), call.string(1));
            if !snowflake_ok(&user_id) {
                return 0;
            }
            let url = if hash.is_empty() {
                default_avatar_url(&user_id, &call.string(2))
            } else {
                hash_cdn_url(
                    &format!("avatars/{user_id}/{hash}"),
                    &hash,
                    &call.string(3),
                    call.cell(4),
                )
            };
            match url {
                Some(url) => write_str(call, 5, &url),
                None => 0,
            }
        },
    )?;
    reg(
        host,
        "DCC_GetUserBannerCdnUrl",
        "sssiSi",
        state,
        |call, _state| {
            let (user_id, hash) = (call.string(0), call.string(1));
            if !snowflake_ok(&user_id) {
                return 0;
            }
            match hash_cdn_url(
                &format!("banners/{user_id}/{hash}"),
                &hash,
                &call.string(2),
                call.cell(3),
            ) {
                Some(url) => write_str(call, 4, &url),
                None => 0,
            }
        },
    )?;
    reg(
        host,
        "DCC_GetDefaultAvatarCdnUrl",
        "ssSi",
        state,
        |call, _state| match default_avatar_url(&call.string(0), &call.string(1)) {
            Some(url) => write_str(call, 2, &url),
            None => 0,
        },
    )?;
    reg(
        host,
        "DCC_GetCachedUserAvatarUrl",
        "isiSi",
        state,
        |call, state| {
            let user = lock(state).cache.user(call.cell(0)).cloned();
            let Some(user) = user else { return 0 };
            let url = if user.avatar.is_empty() {
                default_avatar_url(&user.id, &user.discriminator)
            } else {
                hash_cdn_url(
                    &format!("avatars/{}/{}", user.id, user.avatar),
                    &user.avatar,
                    &call.string(1),
                    call.cell(2),
                )
            };
            match url {
                Some(url) => write_str(call, 3, &url),
                None => 0,
            }
        },
    )?;
    reg(
        host,
        "DCC_GetCachedUserBannerUrl",
        "isiSi",
        state,
        |call, state| {
            let user = lock(state).cache.user(call.cell(0)).cloned();
            let Some(user) = user.filter(|user| !user.banner.is_empty()) else {
                return 0;
            };
            match hash_cdn_url(
                &format!("banners/{}/{}", user.id, user.banner),
                &user.banner,
                &call.string(1),
                call.cell(2),
            ) {
                Some(url) => write_str(call, 3, &url),
                None => 0,
            }
        },
    )?;
    Ok(())
}

fn register_emoji(host: &Host, state: &Shared) -> Result<(), String> {
    reg(host, "DCC_CreateEmoji", "ss", state, |call, state| {
        let (name, snowflake) = (call.string(0), call.string(1));
        lock(state).cache.add_emoji(&snowflake, &name)
    })?;
    reg(host, "DCC_DeleteEmoji", "i", state, |call, state| {
        lock(state).cache.remove_emoji(call.cell(0)) as i32
    })?;
    reg(host, "DCC_GetEmojiName", "iSi", state, |call, state| {
        let name = lock(state)
            .cache
            .emoji(call.cell(0))
            .map(|e| e.name.clone());
        match name {
            // C++: panjang nama, -1 bila dest gagal ditulis.
            Some(name) => {
                if write_str(call, 1, &name) == 1 {
                    name.len() as i32
                } else {
                    -1
                }
            }
            None => 0,
        }
    })?;
    macro_rules! guild_count {
        ($name:literal, $field:ident) => {
            reg(host, $name, "ir", state, |call, state| {
                let count = lock(state).cache.guild(call.cell(0)).map(|g| g.$field);
                match count {
                    Some(count) => call.write_ref(1, count as i32) as i32,
                    None => 0,
                }
            })?;
        };
    }
    guild_count!("DCC_GetGuildEmojiCount", emoji_count);
    guild_count!("DCC_GetGuildStickerCount", sticker_count);

    reg(
        host,
        "DCC_FetchGuildEmojis",
        "sssv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            let hook = guild_emoji_list_hook(guild_id.clone());
            rest(
                call,
                state,
                "GET",
                format!("/guilds/{guild_id}/emojis"),
                String::new(),
                "",
                false,
                1,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_CreateGuildEmoji",
        "ssssssssv",
        state,
        |call, state| {
            let (guild_id, name, image_file, image_uri, roles_csv, audit) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
                call.string(4),
                call.string(5),
            );
            let Some(roles) = parse_csv(&roles_csv, 0, 100) else {
                return 0;
            };
            if !snowflake_ok(&guild_id)
                || !emoji_name_ok(&name)
                || !upload_source_ok(&image_file, &image_uri, false, MAX_EMOJI_IMAGE)
                || !audit_ok(&audit)
            {
                return 0;
            }
            let Some(image) = resolve_data_uri(&image_file, &image_uri, false, MAX_EMOJI_IMAGE)
            else {
                return local_fail(call, state, 6);
            };
            let mut payload = json!({ "name": name, "image": image });
            if !roles.is_empty() {
                payload["roles"] = json!(roles);
            }
            let hook = guild_emoji_object_hook(guild_id.clone());
            rest(
                call,
                state,
                "POST",
                format!("/guilds/{guild_id}/emojis"),
                payload.to_string(),
                &audit,
                false,
                6,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_FetchGuildEmoji",
        "ssssv",
        state,
        |call, state| {
            let (guild_id, emoji_id) = (call.string(0), call.string(1));
            if !snowflake_ok(&guild_id) || !snowflake_ok(&emoji_id) {
                return 0;
            }
            let hook = guild_emoji_object_hook(guild_id.clone());
            rest(
                call,
                state,
                "GET",
                format!("/guilds/{guild_id}/emojis/{emoji_id}"),
                String::new(),
                "",
                false,
                2,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_ModifyGuildEmoji",
        "sssissssv",
        state,
        |call, state| {
            let (guild_id, emoji_id, name, roles_csv, set_roles, audit) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
                call.cell(4) != 0,
                call.string(5),
            );
            let Some(roles) = parse_csv(&roles_csv, 0, 100) else {
                return 0;
            };
            if !snowflake_ok(&guild_id)
                || !snowflake_ok(&emoji_id)
                || (!name.is_empty() && !emoji_name_ok(&name))
                || !audit_ok(&audit)
                || (name.is_empty() && !set_roles)
            {
                return 0;
            }
            let mut payload = json!({});
            if !name.is_empty() {
                payload["name"] = json!(name);
            }
            if set_roles {
                payload["roles"] = json!(roles);
            }
            let hook = guild_emoji_object_hook(guild_id.clone());
            rest(
                call,
                state,
                "PATCH",
                format!("/guilds/{guild_id}/emojis/{emoji_id}"),
                payload.to_string(),
                &audit,
                false,
                6,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_DeleteGuildEmoji",
        "sssssv",
        state,
        |call, state| {
            let (guild_id, emoji_id, audit) = (call.string(0), call.string(1), call.string(2));
            if !snowflake_ok(&guild_id) || !snowflake_ok(&emoji_id) || !audit_ok(&audit) {
                return 0;
            }
            let (g, e) = (guild_id.clone(), emoji_id.clone());
            let hook: Hook = Box::new(move |inner, response| {
                if response.status / 100 == 2 {
                    inner.cache.remove_guild_emoji(&g, &e);
                }
            });
            rest(
                call,
                state,
                "DELETE",
                format!("/guilds/{guild_id}/emojis/{emoji_id}"),
                String::new(),
                &audit,
                false,
                3,
                hook,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchGuildStickers",
        "sssv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            let hook = sticker_list_hook(guild_id.clone());
            rest(
                call,
                state,
                "GET",
                format!("/guilds/{guild_id}/stickers"),
                String::new(),
                "",
                false,
                1,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_CreateGuildSticker",
        "ssssssssv",
        state,
        |call, state| {
            let (guild_id, name, description, tags, file_path, audit) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
                call.string(4),
                call.string(5),
            );
            if !snowflake_ok(&guild_id)
                || !text_ok(&name, 2, 30, true)
                || !sticker_desc_ok(&description)
                || !text_ok(&tags, 1, 200, true)
                || !audit_ok(&audit)
                || file_path.is_empty()
                || file_path.len() > 1024
                || has_control(&file_path)
            {
                return 0;
            }
            let Some(content_type) = sticker_content_type(&file_path) else {
                return 0;
            };
            let filename = file_basename(&file_path).to_string();
            if filename.is_empty() || filename.len() > 255 || filename.contains('"') {
                return 0;
            }
            let Some(data) = read_upload(&file_path, MAX_STICKER_FILE, 1) else {
                return local_fail(call, state, 6);
            };
            // Form fields Discord (tanpa payload_json).
            let parts = vec![
                MultipartPart::field("name", name.into_bytes()),
                MultipartPart::field("description", description.into_bytes()),
                MultipartPart::field("tags", tags.into_bytes()),
                MultipartPart::file("file", filename, Some(content_type.to_string()), data),
            ];
            let hook = sticker_object_hook(guild_id.clone());
            rest_multipart(
                call,
                state,
                "POST",
                format!("/guilds/{guild_id}/stickers"),
                String::new(),
                parts,
                &audit,
                false,
                6,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_FetchGuildSticker",
        "ssssv",
        state,
        |call, state| {
            let (guild_id, sticker_id) = (call.string(0), call.string(1));
            if !snowflake_ok(&guild_id) || !snowflake_ok(&sticker_id) {
                return 0;
            }
            let hook = sticker_object_hook(guild_id.clone());
            rest(
                call,
                state,
                "GET",
                format!("/guilds/{guild_id}/stickers/{sticker_id}"),
                String::new(),
                "",
                false,
                2,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_ModifyGuildSticker",
        "sssissssv",
        state,
        |call, state| {
            let (guild_id, sticker_id, name, description, set_description, tags, audit) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
                call.cell(4) != 0,
                call.string(5),
                call.string(6),
            );
            if !snowflake_ok(&guild_id)
                || !snowflake_ok(&sticker_id)
                || (!name.is_empty() && !text_ok(&name, 2, 30, true))
                || (set_description && !sticker_desc_ok(&description))
                || (!tags.is_empty() && !text_ok(&tags, 1, 200, true))
                || !audit_ok(&audit)
                || (name.is_empty() && !set_description && tags.is_empty())
            {
                return 0;
            }
            let mut payload = json!({});
            if !name.is_empty() {
                payload["name"] = json!(name);
            }
            if set_description {
                payload["description"] = json!(description);
            }
            if !tags.is_empty() {
                payload["tags"] = json!(tags);
            }
            let hook = sticker_object_hook(guild_id.clone());
            rest(
                call,
                state,
                "PATCH",
                format!("/guilds/{guild_id}/stickers/{sticker_id}"),
                payload.to_string(),
                &audit,
                false,
                7,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_DeleteGuildSticker",
        "sssssv",
        state,
        |call, state| {
            let (guild_id, sticker_id, audit) = (call.string(0), call.string(1), call.string(2));
            if !snowflake_ok(&guild_id) || !snowflake_ok(&sticker_id) || !audit_ok(&audit) {
                return 0;
            }
            let (g, s) = (guild_id.clone(), sticker_id.clone());
            let hook: Hook = Box::new(move |inner, response| {
                if response.status / 100 == 2 {
                    inner.cache.remove_guild_sticker(&g, &s);
                }
            });
            rest(
                call,
                state,
                "DELETE",
                format!("/guilds/{guild_id}/stickers/{sticker_id}"),
                String::new(),
                &audit,
                false,
                3,
                hook,
            )
        },
    )?;
    reg(host, "DCC_FetchSticker", "sssv", state, |call, state| {
        let sticker_id = call.string(0);
        if !snowflake_ok(&sticker_id) {
            return 0;
        }
        rest(
            call,
            state,
            "GET",
            format!("/stickers/{sticker_id}"),
            String::new(),
            "",
            false,
            1,
            sticker_object_hook(String::new()),
        )
    })?;
    reg(
        host,
        "DCC_FetchStickerPacks",
        "ssv",
        state,
        |call, state| {
            rest(
                call,
                state,
                "GET",
                "/sticker-packs".into(),
                String::new(),
                "",
                false,
                0,
                sticker_packs_hook(true),
            )
        },
    )?;
    reg(
        host,
        "DCC_FetchStickerPack",
        "sssv",
        state,
        |call, state| {
            let pack_id = call.string(0);
            if !snowflake_ok(&pack_id) {
                return 0;
            }
            rest(
                call,
                state,
                "GET",
                format!("/sticker-packs/{pack_id}"),
                String::new(),
                "",
                false,
                1,
                sticker_packs_hook(false),
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchSoundboardDefaultSounds",
        "ssv",
        state,
        |call, state| {
            rest(
                call,
                state,
                "GET",
                "/soundboard-default-sounds".into(),
                String::new(),
                "",
                false,
                0,
                sound_list_hook(String::new()),
            )
        },
    )?;
    reg(
        host,
        "DCC_FetchGuildSoundboardSounds",
        "sssv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            let hook = sound_list_hook(guild_id.clone());
            rest(
                call,
                state,
                "GET",
                format!("/guilds/{guild_id}/soundboard-sounds"),
                String::new(),
                "",
                false,
                1,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_CreateGuildSoundboardSound",
        "ssssfsssssv",
        state,
        |call, state| {
            let (guild_id, name, sound_file, sound_uri, volume, emoji_id, emoji_name, audit) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
                call.float(4),
                call.string(5),
                call.string(6),
                call.string(7),
            );
            if !snowflake_ok(&guild_id)
                || !text_ok(&name, 2, 32, true)
                || !upload_source_ok(&sound_file, &sound_uri, true, MAX_SOUND_FILE)
                || !volume_ok(volume)
                || !sound_emoji_ok(&emoji_id, &emoji_name)
                || !audit_ok(&audit)
            {
                return 0;
            }
            let Some(sound) = resolve_data_uri(&sound_file, &sound_uri, true, MAX_SOUND_FILE)
            else {
                return local_fail(call, state, 8);
            };
            let mut payload = json!({ "name": name, "sound": sound });
            if volume != -1.0 {
                payload["volume"] = json!(volume as f64);
            }
            if !emoji_id.is_empty() {
                payload["emoji_id"] = json!(emoji_id);
            }
            if !emoji_name.is_empty() {
                payload["emoji_name"] = json!(emoji_name);
            }
            rest(
                call,
                state,
                "POST",
                format!("/guilds/{guild_id}/soundboard-sounds"),
                payload.to_string(),
                &audit,
                false,
                8,
                sound_object_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_FetchGuildSoundboardSound",
        "ssssv",
        state,
        |call, state| {
            let (guild_id, sound_id) = (call.string(0), call.string(1));
            if !snowflake_ok(&guild_id) || !snowflake_ok(&sound_id) {
                return 0;
            }
            rest(
                call,
                state,
                "GET",
                format!("/guilds/{guild_id}/soundboard-sounds/{sound_id}"),
                String::new(),
                "",
                false,
                2,
                sound_object_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_ModifyGuildSoundboardSound",
        "sssfssissssv",
        state,
        |call, state| {
            let (guild_id, sound_id, name, volume, emoji_id, emoji_name, clear_emoji, audit) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.float(3),
                call.string(4),
                call.string(5),
                call.cell(6) != 0,
                call.string(7),
            );
            if !snowflake_ok(&guild_id)
                || !snowflake_ok(&sound_id)
                || (!name.is_empty() && !text_ok(&name, 2, 32, true))
                || !volume_ok(volume)
                || !sound_emoji_ok(&emoji_id, &emoji_name)
                || !audit_ok(&audit)
                || (clear_emoji && (!emoji_id.is_empty() || !emoji_name.is_empty()))
                || (name.is_empty()
                    && volume == -1.0
                    && emoji_id.is_empty()
                    && emoji_name.is_empty()
                    && !clear_emoji)
            {
                return 0;
            }
            let mut payload = json!({});
            if !name.is_empty() {
                payload["name"] = json!(name);
            }
            if volume != -1.0 {
                payload["volume"] = json!(volume as f64);
            }
            if clear_emoji {
                payload["emoji_id"] = Value::Null;
                payload["emoji_name"] = Value::Null;
            } else if !emoji_id.is_empty() {
                payload["emoji_id"] = json!(emoji_id);
            } else if !emoji_name.is_empty() {
                payload["emoji_name"] = json!(emoji_name);
            }
            rest(
                call,
                state,
                "PATCH",
                format!("/guilds/{guild_id}/soundboard-sounds/{sound_id}"),
                payload.to_string(),
                &audit,
                false,
                8,
                sound_object_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_DeleteGuildSoundboardSound",
        "sssssv",
        state,
        |call, state| {
            let (guild_id, sound_id, audit) = (call.string(0), call.string(1), call.string(2));
            if !snowflake_ok(&guild_id) || !snowflake_ok(&sound_id) || !audit_ok(&audit) {
                return 0;
            }
            let (g, s) = (guild_id.clone(), sound_id.clone());
            let hook: Hook = Box::new(move |inner, response| {
                if response.status / 100 == 2 {
                    inner.cache.remove_guild_sound(&g, &s);
                }
            });
            rest(
                call,
                state,
                "DELETE",
                format!("/guilds/{guild_id}/soundboard-sounds/{sound_id}"),
                String::new(),
                &audit,
                false,
                3,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_SendSoundboardSound",
        "sssssv",
        state,
        |call, state| {
            let (channel_id, sound_id, source_guild_id) =
                (call.string(0), call.string(1), call.string(2));
            if !snowflake_ok(&channel_id)
                || !snowflake_ok(&sound_id)
                || !opt_snowflake(&source_guild_id)
            {
                return 0;
            }
            let mut payload = json!({ "sound_id": sound_id });
            if !source_guild_id.is_empty() {
                payload["source_guild_id"] = json!(source_guild_id);
            }
            rest(
                call,
                state,
                "POST",
                format!("/channels/{channel_id}/send-soundboard-sound"),
                payload.to_string(),
                "",
                false,
                3,
                no_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_RequestSoundboardSounds",
        "s",
        state,
        |call, state| {
            // Opcode gateway 31 (C++ RequestSoundboardSounds):
            // payload persis gateway.rs; return 1 bila terantre ke
            // transport, 0 bila CSV invalid / gateway belum jalan.
            let Some(guild_ids) = parse_csv(&call.string(0), 1, 100) else {
                return 0;
            };
            crate::transport::send_gateway_payload(
                state,
                json!({ "op": 31, "d": { "guild_ids": guild_ids } }),
            ) as i32
        },
    )?;

    reg(
        host,
        "DCC_GetCachedGuildEmojiCount",
        "sr",
        state,
        |call, state| {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            let count = lock(state).cache.guild_emoji_count(&guild_id);
            call.write_ref(1, count as i32) as i32
        },
    )?;
    reg(
        host,
        "DCC_GetCachedGuildEmoji",
        "si",
        state,
        |call, state| {
            let (guild_id, offset) = (call.string(0), call.cell(1));
            if !snowflake_ok(&guild_id) || offset < 0 {
                return 0;
            }
            lock(state).cache.guild_emoji_at(&guild_id, offset as usize)
        },
    )?;
    reg(host, "DCC_GetEmojiId", "iSi", state, |call, state| {
        let id = lock(state).cache.emoji(call.cell(0)).map(|e| e.id.clone());
        match id {
            Some(id) => write_str(call, 1, &id),
            None => 0,
        }
    })?;
    reg(host, "DCC_IsEmojiAnimated", "ir", state, |call, state| {
        let animated = lock(state).cache.emoji(call.cell(0)).map(|e| e.animated);
        match animated {
            Some(animated) => call.write_ref(1, animated as i32) as i32,
            None => 0,
        }
    })?;
    reg(
        host,
        "DCC_GetCachedGuildStickerCount",
        "sr",
        state,
        |call, state| {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            let count = lock(state).cache.guild_sticker_count(&guild_id);
            call.write_ref(1, count as i32) as i32
        },
    )?;
    reg(
        host,
        "DCC_GetCachedGuildSticker",
        "siSSii",
        state,
        |call, state| {
            let (guild_id, offset) = (call.string(0), call.cell(1));
            if !snowflake_ok(&guild_id) || offset < 0 {
                return 0;
            }
            let sticker = lock(state)
                .cache
                .guild_sticker_at(&guild_id, offset as usize)
                .map(|s| (s.id.clone(), s.name.clone()));
            match sticker {
                Some((id, name)) => {
                    (write_str(call, 2, &id) == 1 && write_str(call, 3, &name) == 1) as i32
                }
                None => 0,
            }
        },
    )?;
    reg(
        host,
        "DCC_GetCachedGuildSoundCount",
        "sr",
        state,
        |call, state| {
            let guild_id = call.string(0);
            if !opt_snowflake(&guild_id) {
                return 0;
            }
            let count = lock(state).cache.guild_sound_count(&guild_id);
            call.write_ref(1, count as i32) as i32
        },
    )?;
    reg(
        host,
        "DCC_GetCachedGuildSound",
        "siSSii",
        state,
        |call, state| {
            let (guild_id, offset) = (call.string(0), call.cell(1));
            if !opt_snowflake(&guild_id) || offset < 0 {
                return 0;
            }
            let sound = lock(state)
                .cache
                .guild_sound_at(&guild_id, offset as usize)
                .map(|s| (s.id.clone(), s.name.clone()));
            match sound {
                Some((id, name)) => {
                    (write_str(call, 2, &id) == 1 && write_str(call, 3, &name) == 1) as i32
                }
                None => 0,
            }
        },
    )?;

    reg(
        host,
        "DCC_FetchApplicationEmojis",
        "sssv",
        state,
        |call, state| {
            let application_id = match resolve_application_id(state, &call.string(0)) {
                Ok(id) => id,
                Err(true) => return 0,
                Err(false) => return local_fail(call, state, 1),
            };
            let hook = app_emoji_list_hook(application_id.clone());
            rest(
                call,
                state,
                "GET",
                format!("/applications/{application_id}/emojis"),
                String::new(),
                "",
                false,
                1,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_CreateApplicationEmoji",
        "sssssssv",
        state,
        |call, state| {
            let (given, name, image_file, image_uri, audit) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
                call.string(4),
            );
            if !emoji_name_ok(&name)
                || !upload_source_ok(&image_file, &image_uri, false, MAX_EMOJI_IMAGE)
                || !audit_ok(&audit)
            {
                return 0;
            }
            let application_id = match resolve_application_id(state, &given) {
                Ok(id) => id,
                Err(true) => return 0,
                Err(false) => return local_fail(call, state, 5),
            };
            let Some(image) = resolve_data_uri(&image_file, &image_uri, false, MAX_EMOJI_IMAGE)
            else {
                return local_fail(call, state, 5);
            };
            let payload = json!({ "name": name, "image": image });
            let hook = app_emoji_object_hook(application_id.clone());
            rest(
                call,
                state,
                "POST",
                format!("/applications/{application_id}/emojis"),
                payload.to_string(),
                &audit,
                false,
                5,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_FetchApplicationEmoji",
        "ssssv",
        state,
        |call, state| {
            let (given, emoji_id) = (call.string(0), call.string(1));
            if !snowflake_ok(&emoji_id) {
                return 0;
            }
            let application_id = match resolve_application_id(state, &given) {
                Ok(id) => id,
                Err(true) => return 0,
                Err(false) => return local_fail(call, state, 2),
            };
            let hook = app_emoji_object_hook(application_id.clone());
            rest(
                call,
                state,
                "GET",
                format!("/applications/{application_id}/emojis/{emoji_id}"),
                String::new(),
                "",
                false,
                2,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_ModifyApplicationEmoji",
        "ssssssv",
        state,
        |call, state| {
            let (given, emoji_id, name, audit) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
            );
            if !snowflake_ok(&emoji_id) || !emoji_name_ok(&name) || !audit_ok(&audit) {
                return 0;
            }
            let application_id = match resolve_application_id(state, &given) {
                Ok(id) => id,
                Err(true) => return 0,
                Err(false) => return local_fail(call, state, 4),
            };
            let payload = json!({ "name": name });
            let hook = app_emoji_object_hook(application_id.clone());
            rest(
                call,
                state,
                "PATCH",
                format!("/applications/{application_id}/emojis/{emoji_id}"),
                payload.to_string(),
                &audit,
                false,
                4,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_DeleteApplicationEmoji",
        "sssssv",
        state,
        |call, state| {
            let (given, emoji_id, audit) = (call.string(0), call.string(1), call.string(2));
            if !snowflake_ok(&emoji_id) || !audit_ok(&audit) {
                return 0;
            }
            let application_id = match resolve_application_id(state, &given) {
                Ok(id) => id,
                Err(true) => return 0,
                Err(false) => return local_fail(call, state, 3),
            };
            let (a, e) = (application_id.clone(), emoji_id.clone());
            let hook: Hook = Box::new(move |inner, response| {
                if response.status / 100 == 2 {
                    inner.cache.remove_application_emoji(&a, &e);
                }
            });
            rest(
                call,
                state,
                "DELETE",
                format!("/applications/{application_id}/emojis/{emoji_id}"),
                String::new(),
                &audit,
                false,
                3,
                hook,
            )
        },
    )?;
    reg(
        host,
        "DCC_GetCachedApplicationEmojiCount",
        "sr",
        state,
        |call, state| {
            let application_id = match resolve_application_id(state, &call.string(0)) {
                Ok(id) => id,
                Err(true) => return 0,
                // Belum diketahui: count 0, return 1 (C++).
                Err(false) => return call.write_ref(1, 0) as i32,
            };
            let count = lock(state).cache.application_emoji_count(&application_id);
            call.write_ref(1, count as i32) as i32
        },
    )?;
    reg(
        host,
        "DCC_GetEmojiCdnUrl",
        "sisiSi",
        state,
        |call, _state| {
            let emoji_id = call.string(0);
            if !snowflake_ok(&emoji_id) {
                return 0;
            }
            match build_image_url(
                &format!("emojis/{emoji_id}"),
                "",
                &call.string(2),
                call.cell(3),
                call.cell(1) != 0,
            ) {
                Some(url) => write_str(call, 4, &url),
                None => 0,
            }
        },
    )?;
    reg(
        host,
        "DCC_GetStickerCdnUrl",
        "siiSi",
        state,
        |call, _state| match sticker_cdn_url(&call.string(0), call.cell(1), call.cell(2)) {
            Some(url) => write_str(call, 3, &url),
            None => 0,
        },
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Webhook / invite
// ---------------------------------------------------------------------------

struct ExecuteFields {
    content: String,
    embeds: Option<Value>,
    components: Option<Value>,
    username: String,
    avatar_url: String,
    tts: bool,
    allowed_mentions: Option<Value>,
    flags: i32,
    thread_name: String,
    applied_tags: Vec<String>,
}

const EXECUTE_FLAGS_MASK: i32 = (1 << 2) | (1 << 12) | (1 << 15);
const EDIT_FLAGS_MASK: i32 = (1 << 2) | (1 << 15);
const FLAG_COMPONENTS_V2: i32 = 1 << 15;

/// Validasi + parse field execute bersama (JSON & multipart).
/// `attachment_present` memenuhi aturan minimal-satu-isi sendirian.
#[allow(clippy::too_many_arguments)]
fn validate_execute_fields(
    fields: &mut ExecuteFields,
    embeds_json: &str,
    components_json: &str,
    allowed_mentions_json: &str,
    thread_id: &str,
    applied_tags_csv: &str,
    attachment_present: bool,
) -> bool {
    let Some(embeds) = parse_object_array(embeds_json, 10, false) else {
        return false;
    };
    let Some(components) = parse_object_array(components_json, 40, false) else {
        return false;
    };
    let Some(allowed) = parse_allowed_mentions(allowed_mentions_json) else {
        return false;
    };
    let Some(tags) = parse_csv(applied_tags_csv, 0, 5) else {
        return false;
    };
    fields.embeds = embeds;
    fields.components = components;
    fields.allowed_mentions = allowed;
    fields.applied_tags = tags;
    if !text_ok(&fields.content, 0, 2000, false)
        || !webhook_name_ok(&fields.username, true)
        || !avatar_url_ok(&fields.avatar_url)
        || !opt_snowflake(thread_id)
        || !text_ok(&fields.thread_name, 0, 100, true)
    {
        return false;
    }
    if fields.flags < 0 || fields.flags & !EXECUTE_FLAGS_MASK != 0 {
        return false;
    }
    if fields.flags & FLAG_COMPONENTS_V2 != 0
        && (!fields.content.is_empty() || fields.embeds.is_some() || fields.components.is_none())
    {
        return false;
    }
    if fields.content.is_empty()
        && fields.embeds.is_none()
        && fields.components.is_none()
        && !attachment_present
    {
        return false;
    }
    if !thread_id.is_empty() && !fields.thread_name.is_empty() {
        return false;
    }
    if !fields.applied_tags.is_empty() && fields.thread_name.is_empty() {
        return false;
    }
    true
}

fn build_execute_payload(fields: &ExecuteFields, attachment_filename: &str) -> Value {
    let mut payload = json!({});
    if !fields.content.is_empty() {
        payload["content"] = json!(fields.content);
    }
    if let Some(embeds) = &fields.embeds {
        payload["embeds"] = embeds.clone();
    }
    if let Some(components) = &fields.components {
        payload["components"] = components.clone();
    }
    if !fields.username.is_empty() {
        payload["username"] = json!(fields.username);
    }
    if !fields.avatar_url.is_empty() {
        payload["avatar_url"] = json!(fields.avatar_url);
    }
    if fields.tts {
        payload["tts"] = json!(true);
    }
    if let Some(allowed) = &fields.allowed_mentions {
        payload["allowed_mentions"] = allowed.clone();
    }
    if fields.flags != 0 {
        payload["flags"] = json!(fields.flags);
    }
    if !fields.thread_name.is_empty() {
        payload["thread_name"] = json!(fields.thread_name);
    }
    if !fields.applied_tags.is_empty() {
        payload["applied_tags"] = json!(fields.applied_tags);
    }
    if !attachment_filename.is_empty() {
        payload["attachments"] = json!([{ "id": 0, "filename": attachment_filename }]);
    }
    payload
}

/// wait/thread_id/with_components adalah query, bukan body.
fn execute_path(
    webhook_id: &str,
    token: &str,
    wait: bool,
    thread_id: &str,
    with_components: bool,
    suffix: &str,
) -> String {
    let mut path = format!(
        "/webhooks/{webhook_id}/{token}{suffix}?wait={}",
        if wait { "true" } else { "false" }
    );
    if !thread_id.is_empty() {
        path += &format!("&thread_id={thread_id}");
    }
    if with_components {
        path += "&with_components=true";
    }
    path
}

fn github_event_ok(event_name: &str) -> bool {
    !event_name.is_empty()
        && event_name.len() <= 64
        && event_name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Slack/GitHub compat execute: body JSON objek verbatim (di-reserialize),
/// rute token tanpa auth bot, X-GitHub-Event bila event_name diberikan.
#[allow(clippy::too_many_arguments)]
fn execute_compat(
    call: &mut NativeCall,
    state: &Shared,
    suffix: &str,
    webhook_id: &str,
    token: &str,
    body: &str,
    event_name: &str,
    wait: bool,
    thread_id: &str,
    cb_idx: usize,
) -> i32 {
    if !snowflake_ok(webhook_id)
        || !webhook_token_ok(token)
        || !opt_snowflake(thread_id)
        || (!event_name.is_empty() && !github_event_ok(event_name))
        || body.is_empty()
        || body.len() > 512 * 1024
    {
        return 0;
    }
    let Ok(parsed) = serde_json::from_str::<Value>(body) else {
        return 0;
    };
    if !parsed.is_object() {
        return 0;
    }
    let headers = if event_name.is_empty() {
        Vec::new()
    } else {
        vec![("X-GitHub-Event".to_string(), event_name.to_string())]
    };
    rest_headers(
        call,
        state,
        "POST",
        execute_path(webhook_id, token, wait, thread_id, false, suffix),
        parsed.to_string(),
        "",
        true,
        headers,
        cb_idx,
        no_hook(),
    )
}

fn register_webhook(host: &Host, state: &Shared) -> Result<(), String> {
    reg(
        host,
        "DCC_CreateChannelWebhook",
        "ssssssv",
        state,
        |call, state| {
            let (channel_id, name, avatar, audit) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
            );
            if !snowflake_ok(&channel_id)
                || !webhook_name_ok(&name, false)
                || !avatar_data_ok(&avatar, false)
                || !audit_ok(&audit)
            {
                return 0;
            }
            let mut payload = json!({ "name": name });
            if !avatar.is_empty() {
                payload["avatar"] = json!(avatar);
            }
            rest(
                call,
                state,
                "POST",
                format!("/channels/{channel_id}/webhooks"),
                payload.to_string(),
                &audit,
                false,
                4,
                no_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_GetChannelWebhooks",
        "sssv",
        state,
        |call, state| {
            let channel_id = call.string(0);
            if !snowflake_ok(&channel_id) {
                return 0;
            }
            rest(
                call,
                state,
                "GET",
                format!("/channels/{channel_id}/webhooks"),
                String::new(),
                "",
                false,
                1,
                no_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_GetGuildWebhooks",
        "sssv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            rest(
                call,
                state,
                "GET",
                format!("/guilds/{guild_id}/webhooks"),
                String::new(),
                "",
                false,
                1,
                no_hook(),
            )
        },
    )?;
    reg(host, "DCC_GetWebhook", "sssv", state, |call, state| {
        let webhook_id = call.string(0);
        if !snowflake_ok(&webhook_id) {
            return 0;
        }
        rest(
            call,
            state,
            "GET",
            format!("/webhooks/{webhook_id}"),
            String::new(),
            "",
            false,
            1,
            no_hook(),
        )
    })?;
    reg(
        host,
        "DCC_ModifyWebhook",
        "sssssssv",
        state,
        |call, state| {
            let (webhook_id, name, avatar, channel_id, audit) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
                call.string(4),
            );
            if !snowflake_ok(&webhook_id)
                || !webhook_name_ok(&name, true)
                || !avatar_data_ok(&avatar, true)
                || !opt_snowflake(&channel_id)
                || !audit_ok(&audit)
                || (name.is_empty() && avatar.is_empty() && channel_id.is_empty())
            {
                return 0;
            }
            let mut payload = json!({});
            if !name.is_empty() {
                payload["name"] = json!(name);
            }
            if avatar == "-" {
                payload["avatar"] = Value::Null;
            } else if !avatar.is_empty() {
                payload["avatar"] = json!(avatar);
            }
            if !channel_id.is_empty() {
                payload["channel_id"] = json!(channel_id);
            }
            rest(
                call,
                state,
                "PATCH",
                format!("/webhooks/{webhook_id}"),
                payload.to_string(),
                &audit,
                false,
                5,
                no_hook(),
            )
        },
    )?;
    reg(host, "DCC_DeleteWebhook", "ssssv", state, |call, state| {
        let (webhook_id, audit) = (call.string(0), call.string(1));
        if !snowflake_ok(&webhook_id) || !audit_ok(&audit) {
            return 0;
        }
        rest(
            call,
            state,
            "DELETE",
            format!("/webhooks/{webhook_id}"),
            String::new(),
            &audit,
            false,
            2,
            no_hook(),
        )
    })?;
    reg(
        host,
        "DCC_GetWebhookWithToken",
        "ssssv",
        state,
        |call, state| {
            let (webhook_id, token) = (call.string(0), call.string(1));
            if !snowflake_ok(&webhook_id) || !webhook_token_ok(&token) {
                return 0;
            }
            rest(
                call,
                state,
                "GET",
                format!("/webhooks/{webhook_id}/{token}"),
                String::new(),
                "",
                true,
                2,
                no_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_ModifyWebhookWithToken",
        "ssssssv",
        state,
        |call, state| {
            let (webhook_id, token, name, avatar) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
            );
            if !snowflake_ok(&webhook_id)
                || !webhook_token_ok(&token)
                || !webhook_name_ok(&name, true)
                || !avatar_data_ok(&avatar, true)
                || (name.is_empty() && avatar.is_empty())
            {
                return 0;
            }
            let mut payload = json!({});
            if !name.is_empty() {
                payload["name"] = json!(name);
            }
            if avatar == "-" {
                payload["avatar"] = Value::Null;
            } else if !avatar.is_empty() {
                payload["avatar"] = json!(avatar);
            }
            rest(
                call,
                state,
                "PATCH",
                format!("/webhooks/{webhook_id}/{token}"),
                payload.to_string(),
                "",
                true,
                4,
                no_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_DeleteWebhookWithToken",
        "ssssv",
        state,
        |call, state| {
            let (webhook_id, token) = (call.string(0), call.string(1));
            if !snowflake_ok(&webhook_id) || !webhook_token_ok(&token) {
                return 0;
            }
            rest(
                call,
                state,
                "DELETE",
                format!("/webhooks/{webhook_id}/{token}"),
                String::new(),
                "",
                true,
                2,
                no_hook(),
            )
        },
    )?;

    reg(
        host,
        "DCC_ExecuteWebhook",
        "sssssssisisissssv",
        state,
        |call, state| {
            let (webhook_id, token, thread_id, wait) = (
                call.string(0),
                call.string(1),
                call.string(8),
                call.cell(9) != 0,
            );
            let mut fields = ExecuteFields {
                content: call.string(2),
                embeds: None,
                components: None,
                username: call.string(5),
                avatar_url: call.string(6),
                tts: call.cell(7) != 0,
                allowed_mentions: None,
                flags: call.cell(11),
                thread_name: call.string(12),
                applied_tags: Vec::new(),
            };
            if !snowflake_ok(&webhook_id)
                || !webhook_token_ok(&token)
                || !validate_execute_fields(
                    &mut fields,
                    &call.string(3),
                    &call.string(4),
                    &call.string(10),
                    &thread_id,
                    &call.string(13),
                    false,
                )
            {
                return 0;
            }
            let path = execute_path(
                &webhook_id,
                &token,
                wait,
                &thread_id,
                fields.components.is_some(),
                "",
            );
            let body = build_execute_payload(&fields, "").to_string();
            rest(call, state, "POST", path, body, "", true, 14, no_hook())
        },
    )?;
    reg(
        host,
        "DCC_ExecuteWebhookWithFile",
        "ssssssssisisssissssv",
        state,
        |call, state| {
            let (webhook_id, token, file_path, thread_id, wait) = (
                call.string(0),
                call.string(1),
                call.string(3),
                call.string(9),
                call.cell(10) != 0,
            );
            let mut filename = call.string(4);
            let mut content_type = call.string(5);
            let mut fields = ExecuteFields {
                content: call.string(2),
                embeds: None,
                components: None,
                username: call.string(6),
                avatar_url: call.string(7),
                tts: call.cell(8) != 0,
                allowed_mentions: None,
                flags: call.cell(14),
                thread_name: call.string(15),
                applied_tags: Vec::new(),
            };
            if !snowflake_ok(&webhook_id)
                || !webhook_token_ok(&token)
                || !validate_execute_fields(
                    &mut fields,
                    &call.string(11),
                    &call.string(12),
                    &call.string(13),
                    &thread_id,
                    &call.string(16),
                    true,
                )
                || file_path.is_empty()
                || has_control(&file_path)
            {
                return 0;
            }
            if filename.is_empty() {
                filename = file_basename(&file_path).to_string();
            }
            if filename.is_empty()
                || filename.len() > 255
                || filename.contains(['/', '\\', '"'])
                || has_control(&filename)
            {
                return 0;
            }
            if content_type.is_empty() {
                content_type = "application/octet-stream".to_string();
            }
            if content_type.len() > 128
                || content_type.contains(['"', '\\'])
                || has_control(&content_type)
            {
                return 0;
            }
            let Some(data) = read_upload(&file_path, MAX_UPLOAD, 0) else {
                return local_fail(call, state, 17);
            };
            let parts = vec![MultipartPart::file(
                "files[0]",
                filename.clone(),
                Some(content_type),
                data,
            )];
            let path = execute_path(
                &webhook_id,
                &token,
                wait,
                &thread_id,
                fields.components.is_some(),
                "",
            );
            let body = build_execute_payload(&fields, &filename).to_string();
            rest_multipart(
                call,
                state,
                "POST",
                path,
                body,
                parts,
                "",
                true,
                17,
                no_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_ExecuteSlackWebhook",
        "sssisssv",
        state,
        |call, state| {
            execute_compat(
                call,
                state,
                "/slack",
                &call.string(0),
                &call.string(1),
                &call.string(2),
                "",
                call.cell(3) != 0,
                &call.string(4),
                5,
            )
        },
    )?;
    reg(
        host,
        "DCC_ExecuteGitHubWebhook",
        "sssisssv",
        state,
        |call, state| {
            execute_compat(
                call,
                state,
                "/github",
                &call.string(0),
                &call.string(1),
                &call.string(2),
                "",
                call.cell(3) != 0,
                &call.string(4),
                5,
            )
        },
    )?;
    reg(
        host,
        "DCC_GetWebhookMessage",
        "ssssssv",
        state,
        |call, state| {
            let (webhook_id, token, message_id, thread_id) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
            );
            if !snowflake_ok(&webhook_id)
                || !webhook_token_ok(&token)
                || !snowflake_ok(&message_id)
                || !opt_snowflake(&thread_id)
            {
                return 0;
            }
            let mut path = format!("/webhooks/{webhook_id}/{token}/messages/{message_id}");
            if !thread_id.is_empty() {
                path += &format!("?thread_id={thread_id}");
            }
            rest(
                call,
                state,
                "GET",
                path,
                String::new(),
                "",
                true,
                4,
                no_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_EditWebhookMessage",
        "sssissssisssv",
        state,
        |call, state| {
            let (webhook_id, token, message_id, content, clear_content, flags, thread_id) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
                call.cell(4) != 0,
                call.cell(8),
                call.string(9),
            );
            let Some(embeds) = parse_object_array(&call.string(5), 10, true) else {
                return 0;
            };
            let Some(components) = parse_object_array(&call.string(6), 40, true) else {
                return 0;
            };
            let Some(allowed) = parse_allowed_mentions(&call.string(7)) else {
                return 0;
            };
            if !snowflake_ok(&webhook_id)
                || !webhook_token_ok(&token)
                || !snowflake_ok(&message_id)
                || !text_ok(&content, 0, 2000, false)
                || !opt_snowflake(&thread_id)
                || (clear_content && !content.is_empty())
                || (flags != -1 && (flags < 0 || flags & !EDIT_FLAGS_MASK != 0))
                || (flags != -1
                    && flags & FLAG_COMPONENTS_V2 != 0
                    && ((!content.is_empty() || clear_content)
                        || embeds
                            .as_ref()
                            .is_some_and(|e| !e.as_array().is_some_and(|a| a.is_empty()))))
                || (content.is_empty()
                    && !clear_content
                    && embeds.is_none()
                    && components.is_none()
                    && allowed.is_none()
                    && flags == -1)
            {
                return 0;
            }
            let mut payload = json!({});
            if clear_content {
                payload["content"] = json!("");
            } else if !content.is_empty() {
                payload["content"] = json!(content);
            }
            if let Some(embeds) = &embeds {
                payload["embeds"] = embeds.clone();
            }
            if let Some(components) = &components {
                payload["components"] = components.clone();
            }
            if let Some(allowed) = &allowed {
                payload["allowed_mentions"] = allowed.clone();
            }
            if flags != -1 {
                payload["flags"] = json!(flags);
            }
            let mut path = format!("/webhooks/{webhook_id}/{token}/messages/{message_id}");
            let mut sep = '?';
            if !thread_id.is_empty() {
                path += &format!("{sep}thread_id={thread_id}");
                sep = '&';
            }
            if components.is_some() {
                path += &format!("{sep}with_components=true");
            }
            rest(
                call,
                state,
                "PATCH",
                path,
                payload.to_string(),
                "",
                true,
                10,
                no_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_DeleteWebhookMessage",
        "ssssssv",
        state,
        |call, state| {
            let (webhook_id, token, message_id, thread_id) = (
                call.string(0),
                call.string(1),
                call.string(2),
                call.string(3),
            );
            if !snowflake_ok(&webhook_id)
                || !webhook_token_ok(&token)
                || !snowflake_ok(&message_id)
                || !opt_snowflake(&thread_id)
            {
                return 0;
            }
            let mut path = format!("/webhooks/{webhook_id}/{token}/messages/{message_id}");
            if !thread_id.is_empty() {
                path += &format!("?thread_id={thread_id}");
            }
            rest(
                call,
                state,
                "DELETE",
                path,
                String::new(),
                "",
                true,
                4,
                no_hook(),
            )
        },
    )?;

    reg(host, "DCC_GetInvite", "siisssv", state, |call, state| {
        let (code, with_counts, with_expiration, event_id) = (
            call.string(0),
            call.cell(1) != 0,
            call.cell(2) != 0,
            call.string(3),
        );
        if !invite_code_ok(&code) || !opt_snowflake(&event_id) {
            return 0;
        }
        let mut path = format!("/invites/{code}");
        let mut sep = '?';
        if with_counts {
            path += &format!("{sep}with_counts=true");
            sep = '&';
        }
        if with_expiration {
            path += &format!("{sep}with_expiration=true");
            sep = '&';
        }
        if !event_id.is_empty() {
            path += &format!("{sep}guild_scheduled_event_id={event_id}");
        }
        rest(
            call,
            state,
            "GET",
            path,
            String::new(),
            "",
            false,
            4,
            no_hook(),
        )
    })?;
    reg(host, "DCC_DeleteInvite", "ssssv", state, |call, state| {
        let (code, audit) = (call.string(0), call.string(1));
        if !invite_code_ok(&code) || !audit_ok(&audit) {
            return 0;
        }
        rest(
            call,
            state,
            "DELETE",
            format!("/invites/{code}"),
            String::new(),
            &audit,
            false,
            2,
            no_hook(),
        )
    })?;
    reg(
        host,
        "DCC_GetInviteTargetUsers",
        "sssv",
        state,
        |call, state| {
            let code = call.string(0);
            if !invite_code_ok(&code) {
                return 0;
            }
            rest(
                call,
                state,
                "GET",
                format!("/invites/{code}/target-users"),
                String::new(),
                "",
                false,
                1,
                no_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_UpdateInviteTargetUsers",
        "ssssv",
        state,
        |call, state| {
            let code = call.string(0);
            let Some(user_ids) = parse_csv(&call.string(1), 0, 10000) else {
                return 0;
            };
            if !invite_code_ok(&code) {
                return 0;
            }
            let mut csv = String::from("user_id\n");
            for id in &user_ids {
                csv += id;
                csv.push('\n');
            }
            let parts = vec![MultipartPart::file(
                "target_users_file",
                "target_users.csv",
                Some("text/csv".to_string()),
                csv.into_bytes(),
            )];
            rest_multipart(
                call,
                state,
                "PUT",
                format!("/invites/{code}/target-users"),
                String::new(),
                parts,
                "",
                false,
                2,
                no_hook(),
            )
        },
    )?;
    macro_rules! invite_single {
        ($name:literal, $method:literal) => {
            reg(host, $name, "ssssv", state, |call, state| {
                let (code, user_id) = (call.string(0), call.string(1));
                if !invite_code_ok(&code) || !snowflake_ok(&user_id) {
                    return 0;
                }
                rest(
                    call,
                    state,
                    $method,
                    format!("/invites/{code}/target-users/{user_id}"),
                    String::new(),
                    "",
                    false,
                    2,
                    no_hook(),
                )
            })?;
        };
    }
    invite_single!("DCC_AddInviteTargetUser", "PUT");
    invite_single!("DCC_RemoveInviteTargetUser", "DELETE");
    macro_rules! invite_bulk {
        ($name:literal, $suffix:literal) => {
            reg(host, $name, "ssssv", state, |call, state| {
                let code = call.string(0);
                let Some(user_ids) = parse_csv(&call.string(1), 1, 1000) else { return 0 };
                if !invite_code_ok(&code) {
                    return 0;
                }
                let payload = json!({ "user_ids": user_ids });
                rest(call, state, "POST", format!("/invites/{code}{}", $suffix),
                    payload.to_string(), "", false, 2, no_hook())
            })?;
        };
    }
    invite_bulk!("DCC_BulkAddInviteTargetUsers", "/target-users/bulk-add");
    invite_bulk!(
        "DCC_BulkDeleteInviteTargetUsers",
        "/target-users/bulk-delete"
    );
    reg(
        host,
        "DCC_GetInviteTargetUsersJobStatus",
        "sssv",
        state,
        |call, state| {
            let code = call.string(0);
            if !invite_code_ok(&code) {
                return 0;
            }
            rest(
                call,
                state,
                "GET",
                format!("/invites/{code}/target-users/job-status"),
                String::new(),
                "",
                false,
                1,
                no_hook(),
            )
        },
    )?;
    reg(
        host,
        "DCC_ExecuteGitHubWebhookEx",
        "ssssissssv",
        state,
        |call, state| {
            execute_compat(
                call,
                state,
                "/github",
                &call.string(0),
                &call.string(1),
                &call.string(2),
                &call.string(3),
                call.cell(4) != 0,
                &call.string(5),
                6,
            )
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn hitungan_95_dan_registrasi_cocok() {
        assert_eq!(NATIVES.len(), 95);
        let names: HashSet<&str> = NATIVES.iter().map(|(name, _)| *name).collect();
        assert_eq!(names.len(), 95, "nama native duplikat");
        // Domain: 27 user + 42 emoji + 26 webhook (urutan tabel).
        assert_eq!(NATIVES[0].0, "DCC_FindUserByName");
        assert_eq!(NATIVES[26].0, "DCC_GetCachedUserBannerUrl");
        assert_eq!(NATIVES[27].0, "DCC_CreateEmoji");
        assert_eq!(NATIVES[68].0, "DCC_GetStickerCdnUrl");
        assert_eq!(NATIVES[69].0, "DCC_CreateChannelWebhook");
        assert_eq!(NATIVES[94].0, "DCC_ExecuteGitHubWebhookEx");
        // Setiap nama tabel benar-benar diregistrasi sekali di file ini
        // (langsung atau lewat makro getter/invite).
        let source = include_str!("natives_social.rs");
        for (name, sig) in NATIVES {
            let quoted = format!("\"{name}\"");
            assert!(
                source.matches(&quoted).count() >= 2,
                "{name} tidak diregistrasi"
            );
            assert!(!sig.is_empty());
            if let Some(v) = sig.find('v') {
                assert_eq!(v, sig.len() - 1, "{name}: v harus token terakhir");
            }
        }
    }

    #[test]
    fn fixture_cdn() {
        // Default avatar: discriminator "0" -> (id >> 22) % 6.
        let id = (5u64 << 22).to_string();
        assert_eq!(
            default_avatar_url(&id, "0").as_deref(),
            Some("https://cdn.discordapp.com/embed/avatars/5.png")
        );
        assert_eq!(
            default_avatar_url(&id, "1234").as_deref(),
            Some("https://cdn.discordapp.com/embed/avatars/4.png")
        );
        assert!(default_avatar_url(&id, "10000").is_none());
        assert!(default_avatar_url("bukan", "").is_none());
        // Hash animasi -> gif; webp animasi butuh animated=true.
        assert_eq!(
            hash_cdn_url("avatars/1/a_abc", "a_abc", "", 0).as_deref(),
            Some("https://cdn.discordapp.com/avatars/1/a_abc.gif")
        );
        assert_eq!(
            hash_cdn_url("avatars/1/a_abc", "a_abc", "webp", 128).as_deref(),
            Some("https://cdn.discordapp.com/avatars/1/a_abc.webp?size=128&animated=true")
        );
        assert!(hash_cdn_url("avatars/1/x", "x/y", "", 0).is_none());
        assert!(hash_cdn_url("avatars/1/x", "x", "bmp", 0).is_none());
        assert!(hash_cdn_url("avatars/1/x", "x", "", 100).is_none());
        // Emoji + sticker CDN.
        assert_eq!(
            build_image_url("emojis/9", "", "", 0, true).as_deref(),
            Some("https://cdn.discordapp.com/emojis/9.gif")
        );
        assert_eq!(
            sticker_cdn_url("9", 4, 64).as_deref(),
            Some("https://media.discordapp.net/stickers/9.gif?size=64")
        );
        assert!(sticker_cdn_url("9", 3, 64).is_none());
        assert!(sticker_cdn_url("9", 9, 0).is_none());
    }

    #[test]
    fn fixture_validator_dan_csv() {
        assert!(emoji_name_ok("pepe_happy2"));
        assert!(!emoji_name_ok("a"));
        assert!(!emoji_name_ok("ada spasi"));
        assert!(sticker_desc_ok(""));
        assert!(!sticker_desc_ok("x"));
        assert!(volume_ok(-1.0) && volume_ok(0.5) && !volume_ok(1.5) && !volume_ok(f32::NAN));
        assert_eq!(
            parse_csv(" 111 ,222,111,, 333 ", 1, 100).unwrap(),
            vec!["111", "222", "333"]
        );
        assert!(parse_csv("111,abc", 0, 100).is_none());
        assert!(parse_csv("", 1, 100).is_none());
        assert_eq!(parse_csv("", 0, 100).unwrap().len(), 0);
        assert!(webhook_token_ok("abcdefghijklmnop_-12"));
        assert!(!webhook_token_ok("pendek"));
        assert!(!webhook_token_ok("ada/slash/abcdefghij"));
        assert!(invite_code_ok("vanity-code_1"));
        assert!(!invite_code_ok(""));
        assert!(webhook_name_ok("Pengumuman", false));
        assert!(!webhook_name_ok("Discord Bot", false));
        assert!(!webhook_name_ok("", false) && webhook_name_ok("", true));
        assert!(avatar_data_ok("data:image/png;base64,iVBORw0KGgo=", false));
        assert!(!avatar_data_ok("-", false) && avatar_data_ok("-", true));
        assert!(github_event_ok("pull_request") && !github_event_ok("Push"));
    }

    #[test]
    fn fixture_data_uri_dan_sniff() {
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_encode(b"hi"), "aGk=");
        assert_eq!(
            sniff_image_mime(b"\x89PNG\r\n\x1a\n...."),
            Some("image/png")
        );
        assert_eq!(sniff_image_mime(b"GIF89a.."), Some("image/gif"));
        assert_eq!(sniff_image_mime(b"teks"), None);
        assert_eq!(sniff_audio_mime(b"OggS...."), Some("audio/ogg"));
        assert_eq!(sniff_audio_mime(b"ID3...."), Some("audio/mpeg"));
        assert!(upload_source_ok(
            "",
            "data:image/png;base64,aGVsbG8=",
            false,
            MAX_EMOJI_IMAGE
        ));
        assert!(!upload_source_ok(
            "a.png",
            "data:image/png;base64,aGVsbG8=",
            false,
            MAX_EMOJI_IMAGE
        ));
        assert!(!upload_source_ok("", "", false, MAX_EMOJI_IMAGE));
        assert!(!upload_source_ok(
            "",
            "data:text/html;base64,aGVsbG8=",
            false,
            MAX_EMOJI_IMAGE
        ));
        assert_eq!(
            sticker_content_type("x/y.STICKER.JSON"),
            Some("application/json")
        );
        assert_eq!(sticker_content_type("x/y.bmp"), None);
        assert_eq!(file_basename("a/b\\c.png"), "c.png");
    }

    #[test]
    fn fixture_execute_payload() {
        let mut fields = ExecuteFields {
            content: "halo".into(),
            embeds: None,
            components: None,
            username: String::new(),
            avatar_url: String::new(),
            tts: false,
            allowed_mentions: None,
            flags: 0,
            thread_name: String::new(),
            applied_tags: Vec::new(),
        };
        assert!(validate_execute_fields(
            &mut fields,
            "",
            "",
            "",
            "",
            "",
            false
        ));
        assert_eq!(
            build_execute_payload(&fields, ""),
            json!({ "content": "halo" })
        );
        // Kosong tanpa file ditolak; dengan file diterima + attachments.
        fields.content.clear();
        assert!(!validate_execute_fields(
            &mut fields,
            "",
            "",
            "",
            "",
            "",
            false
        ));
        assert!(validate_execute_fields(
            &mut fields,
            "",
            "",
            "",
            "",
            "",
            true
        ));
        assert_eq!(
            build_execute_payload(&fields, "a.png"),
            json!({ "attachments": [{ "id": 0, "filename": "a.png" }] })
        );
        // Components V2 melarang content.
        fields.content = "x".into();
        fields.flags = FLAG_COMPONENTS_V2;
        assert!(!validate_execute_fields(
            &mut fields,
            "",
            "[{\"type\":1}]",
            "",
            "",
            "",
            false
        ));
        // allowed_mentions ketat.
        fields.flags = 0;
        assert!(parse_allowed_mentions("{\"parse\":[\"users\"]}")
            .unwrap()
            .is_some());
        assert!(parse_allowed_mentions("{\"parse\":[\"semua\"]}").is_none());
        assert!(parse_allowed_mentions("{\"roles\":[\"abc\"]}").is_none());
        assert!(parse_object_array("[{\"a\":1}]", 10, false)
            .unwrap()
            .is_some());
        assert!(parse_object_array("[]", 10, false).is_none());
        assert!(parse_object_array("[]", 10, true).unwrap().is_some());
        assert_eq!(
            execute_path("1", "tok", true, "2", true, ""),
            "/webhooks/1/tok?wait=true&thread_id=2&with_components=true"
        );
    }

    #[test]
    fn fixture_modify_current_user() {
        assert!(modify_current_user_body("{\"username\":\"farhan\"}").is_some());
        assert!(modify_current_user_body("{\"avatar\":null}").is_some());
        assert!(modify_current_user_body("{}").is_none());
        assert!(modify_current_user_body("{\"username\":\"x\"}").is_none());
        assert!(modify_current_user_body("{\"email\":\"a@b.c\"}").is_none());
        assert!(modify_current_user_body("bukan json").is_none());
    }
}
