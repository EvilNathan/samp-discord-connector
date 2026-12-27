//! Native domain bot + misc + generic (slice P2 natives-A): 12 + 38 + 10
//! = 60 native `DCC_` dari QA-LEDGER.md, signature persis `.inc`,
//! perilaku meniru C++ samp-discord-api (natives.cpp, natives_member.cpp,
//! natives_interaction.cpp, natives_application.cpp, natives_automod.cpp,
//! natives_guild.cpp, Bot.cpp, Embed.hpp).
//!
//! Token signature ABI: `i` cell, `f` float, `s` string masuk, `S` string
//! keluar (+ukuran), `r` reference, `v` variadic. Argumen default `.inc`
//! selalu dikirim Pawn, jadi signature memuat semua parameter.
//!
//! Penyimpangan yang disengaja / batas slice ini:
//! - Callback format `s`/`a` ditolak (ABI variadic hanya cell; lihat
//!   [`crate::ctx`]). `d`/`i`/`b`/`f` jalan persis C++.
//! - Native presence hanya memvalidasi + menyimpan ke
//!   `Inner.presence_status`/`Inner.activity` (array activities);
//!   pengiriman op 3 gateway adalah tugas slice gateway/integrator.
//!   `since`/`afk` dari `DCC_SetBotPresenceJson` divalidasi tetapi tidak
//!   disimpan (tidak ada field-nya di `Inner`).
//! - `DCC_GetBotApplicationFlags` membaca `application.flags` READY
//!   terakhir dari `crate::events::application_flags()` (32 bit bawah
//!   ke ref, persis C++); 0 sebelum READY pertama (belum diketahui,
//!   beda dari flags asli 0). `DCC_GetShardInfo` selalu (0, 1) seperti
//!   bawaan tanpa config shard.
//! - String keluar (`S`) tidak bisa memeriksa kapasitas dest lewat SDK,
//!   jadi cek "dest terlalu kecil -> 0" C++ (CDN URL, permissions, JSON
//!   dest) tidak direplikasi; host memotong ke kapasitas buffer.

use samp_plugin_sdk::{Host, NativeCall};
use serde_json::{json, Map};

use crate::ctx::{
    builder_delete, builder_get_mut, builder_push, callback_extra, deliver_callback, lock, reg,
    rest_async, rest_async_opts, rest_multipart_async, snowflake_ok, write_str, Inner, Shared,
};
use crate::rest::{Method, MultipartPart, RequestOptions};

type Handler = fn(&mut NativeCall, &Shared, &Host) -> i32;

/// 60 native domain bot (12) + misc (38) + generic (10): (nama, signature
/// ABI). Urutan mengikuti QA-LEDGER.md; test di bawah membuktikan daftar
/// ini persis sama dengan ledger.
pub const NATIVES: &[(&str, &str)] = &[
    // bot (12)
    ("DCC_GetBotPresenceStatus", ""),
    ("DCC_TriggerBotTypingIndicator", "i"),
    ("DCC_SetBotNickname", "is"),
    ("DCC_SetBotPresenceStatus", "i"),
    ("DCC_SetBotActivity", "s"),
    ("DCC_FetchGateway", "ssv"),
    ("DCC_FetchGatewayBot", "ssv"),
    ("DCC_SetBotActivityEx", "isssssiii"),
    ("DCC_GetBotApplicationFlags", "r"),
    ("DCC_SetBotPresenceJson", "s"),
    ("DCC_SetBotActivityFull", "issssssii sssssii sssssss iisi"),
    ("DCC_GetShardInfo", "rr"),
    // misc (38)
    ("DCC_EscapeMarkdown", "sS"),
    ("DCC_CreateEmbed", "ssssissss"),
    ("DCC_DeleteEmbed", "i"),
    ("DCC_AddEmbedField", "issi"),
    ("DCC_SetEmbedTitle", "is"),
    ("DCC_SetEmbedDescription", "is"),
    ("DCC_SetEmbedUrl", "is"),
    ("DCC_SetEmbedTimestamp", "is"),
    ("DCC_SetEmbedColor", "ii"),
    ("DCC_SetEmbedColour", "ii"),
    ("DCC_SetEmbedFooter", "iss"),
    ("DCC_SetEmbedThumbnail", "is"),
    ("DCC_SetEmbedImage", "is"),
    ("DCC_PermissionHas", "sii"),
    ("DCC_PermissionHasAny", "sii"),
    ("DCC_PermissionsToString", "iiS"),
    ("DCC_PermissionsFromString", "srr"),
    ("DCC_CreateLobby", "ssissv"),
    ("DCC_CreateOrJoinLobby", "sssissv"),
    ("DCC_FetchLobby", "sssv"),
    ("DCC_ModifyLobby", "sssissv"),
    ("DCC_DeleteLobby", "sssv"),
    ("DCC_LinkLobbyChannel", "ssssv"),
    ("DCC_AddLobbyMember", "sssisssv"),
    ("DCC_RemoveLobbyMember", "ssssv"),
    ("DCC_LeaveLobby", "sssv"),
    ("DCC_CreateLobbyInvite", "ssssv"),
    ("DCC_BulkUpdateLobbyMembers", "ssssv"),
    ("DCC_FetchLobbyMessages", "sissv"),
    ("DCC_SendLobbyMessage", "sssissv"),
    ("DCC_SetLobbyMessageModerationMetadata", "sssssv"),
    ("DCC_CreateOrJoinLobbyEx", "ssssissv"),
    ("DCC_LinkLobbyChannelEx", "sssssv"),
    ("DCC_LeaveLobbyEx", "ssssv"),
    ("DCC_CreateLobbyInviteEx", "sssssv"),
    ("DCC_FetchLobbyMessagesEx", "ssissv"),
    ("DCC_SendLobbyMessageEx", "ssssissv"),
    ("DCC_GetAttachmentCdnUrl", "ssssssS"),
    // generic (10)
    ("DCC_SendRestRequest", "sssssv"),
    ("DCC_SendRestRequestEx", "ssssssv"),
    ("DCC_UploadRestFile", "ssssssssv"),
    ("DCC_JsonGetString", "ssS"),
    ("DCC_JsonGetInt", "ssi"),
    ("DCC_JsonGetFloat", "ssf"),
    ("DCC_JsonGetBool", "ssi"),
    ("DCC_JsonHas", "ss"),
    ("DCC_JsonArraySize", "ss"),
    ("DCC_JsonGetRaw", "ssS"),
];

fn handler(name: &str) -> Option<Handler> {
    Some(match name {
        "DCC_GetBotPresenceStatus" => get_bot_presence_status,
        "DCC_TriggerBotTypingIndicator" => trigger_bot_typing,
        "DCC_SetBotNickname" => set_bot_nickname,
        "DCC_SetBotPresenceStatus" => set_bot_presence_status,
        "DCC_SetBotActivity" => set_bot_activity,
        "DCC_FetchGateway" => fetch_gateway,
        "DCC_FetchGatewayBot" => fetch_gateway_bot,
        "DCC_SetBotActivityEx" => set_bot_activity_ex,
        "DCC_GetBotApplicationFlags" => get_bot_application_flags,
        "DCC_SetBotPresenceJson" => set_bot_presence_json,
        "DCC_SetBotActivityFull" => set_bot_activity_full,
        "DCC_GetShardInfo" => get_shard_info,
        "DCC_EscapeMarkdown" => escape_markdown_native,
        "DCC_CreateEmbed" => create_embed,
        "DCC_DeleteEmbed" => delete_embed,
        "DCC_AddEmbedField" => add_embed_field,
        "DCC_SetEmbedTitle" => set_embed_title,
        "DCC_SetEmbedDescription" => set_embed_description,
        "DCC_SetEmbedUrl" => set_embed_url,
        "DCC_SetEmbedTimestamp" => set_embed_timestamp,
        "DCC_SetEmbedColor" | "DCC_SetEmbedColour" => set_embed_color,
        "DCC_SetEmbedFooter" => set_embed_footer,
        "DCC_SetEmbedThumbnail" => set_embed_thumbnail,
        "DCC_SetEmbedImage" => set_embed_image,
        "DCC_PermissionHas" => permission_has,
        "DCC_PermissionHasAny" => permission_has_any,
        "DCC_PermissionsToString" => permissions_to_string,
        "DCC_PermissionsFromString" => permissions_from_string,
        "DCC_CreateLobby" => create_lobby,
        "DCC_CreateOrJoinLobby" => create_or_join_lobby,
        "DCC_FetchLobby" => fetch_lobby,
        "DCC_ModifyLobby" => modify_lobby,
        "DCC_DeleteLobby" => delete_lobby,
        "DCC_LinkLobbyChannel" => link_lobby_channel,
        "DCC_AddLobbyMember" => add_lobby_member,
        "DCC_RemoveLobbyMember" => remove_lobby_member,
        "DCC_LeaveLobby" => leave_lobby,
        "DCC_CreateLobbyInvite" => create_lobby_invite,
        "DCC_BulkUpdateLobbyMembers" => bulk_update_lobby_members,
        "DCC_FetchLobbyMessages" => fetch_lobby_messages,
        "DCC_SendLobbyMessage" => send_lobby_message,
        "DCC_SetLobbyMessageModerationMetadata" => set_lobby_moderation_metadata,
        "DCC_CreateOrJoinLobbyEx" => create_or_join_lobby_ex,
        "DCC_LinkLobbyChannelEx" => link_lobby_channel_ex,
        "DCC_LeaveLobbyEx" => leave_lobby_ex,
        "DCC_CreateLobbyInviteEx" => create_lobby_invite_ex,
        "DCC_FetchLobbyMessagesEx" => fetch_lobby_messages_ex,
        "DCC_SendLobbyMessageEx" => send_lobby_message_ex,
        "DCC_GetAttachmentCdnUrl" => get_attachment_cdn_url,
        "DCC_SendRestRequest" => send_rest_request,
        "DCC_SendRestRequestEx" => send_rest_request_ex,
        "DCC_UploadRestFile" => upload_rest_file,
        "DCC_JsonGetString" => json_get_string,
        "DCC_JsonGetInt" => json_get_int,
        "DCC_JsonGetFloat" => json_get_float,
        "DCC_JsonGetBool" => json_get_bool,
        "DCC_JsonHas" => json_has,
        "DCC_JsonArraySize" => json_array_size,
        "DCC_JsonGetRaw" => json_get_raw,
        _ => return None,
    })
}

/// Daftarkan semua 60 native bot+misc+generic.
pub fn register(host: &Host, state: &Shared) -> Result<(), String> {
    for (name, sig) in NATIVES {
        // Spasi di signature hanya pemisah visual di tabel di atas.
        let sig: String = sig.chars().filter(|c| !c.is_whitespace()).collect();
        let handler = handler(name).ok_or_else(|| format!("handler {name} tidak ada"))?;
        let host_copy = *host;
        reg(host, name, &sig, state, move |call, state| {
            handler(call, state, &host_copy)
        })?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Helper umum
// ---------------------------------------------------------------------------

fn has_control_chars(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7f)
}

/// `ValidateText` C++: 1..=max codepoint (string Rust sudah UTF-8 valid).
fn validate_text(s: &str, max_codepoints: usize) -> bool {
    let count = s.chars().count();
    count >= 1 && count <= max_codepoints
}

/// `utils::ParseSnowflake` C++: desimal maks 20 digit, nol boleh
/// (dipakai permissions; beda dari `snowflake_ok` yang menolak nol).
fn parse_u64_dec(s: &str) -> Option<u64> {
    if s.is_empty() || s.len() > 20 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn join_u64(low: i32, high: i32) -> u64 {
    ((high as u32 as u64) << 32) | (low as u32 as u64)
}

/// Antrekan request REST ber-callback dari native: callback di indeks
/// `cb_idx`, format `cb_idx + 1`, variadic sesudahnya. `bearer` =
/// `Some(token)` untuk auth Bearer, `None` untuk auth bot.
#[allow(clippy::too_many_arguments)]
fn queue_rest(
    call: &NativeCall,
    host: &Host,
    state: &Shared,
    method: Method,
    path: String,
    body: Option<serde_json::Value>,
    cb_idx: usize,
    bearer: Option<String>,
) -> i32 {
    let callback = call.string(cb_idx);
    let format = call.string(cb_idx + 1);
    let Some(extra) = callback_extra(call, cb_idx + 2, &format) else {
        return 0;
    };
    let options = match bearer {
        Some(token) => RequestOptions::default().bearer(token),
        None => RequestOptions::default(),
    };
    rest_async_opts(
        host,
        state,
        method,
        path,
        body,
        callback,
        format,
        extra,
        options,
        |_, _| {},
    )
}

/// `ValidateBearerToken` C++ (lobby `*Ex`): 1..=512 char charset OAuth2.
fn validate_bearer(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 512
        && token.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
        })
}

// ---------------------------------------------------------------------------
// Bot: presence + activity (Bot.cpp)
// ---------------------------------------------------------------------------

/// `ThisBot::PresenceStatus`: 0 invalid, 1 online, 2 idle, 3 dnd,
/// 4 invisible, 5 offline.
fn presence_status_str(code: i32) -> Option<&'static str> {
    Some(match code {
        1 => "online",
        2 => "idle",
        3 => "dnd",
        4 => "invisible",
        5 => "offline",
        _ => return None,
    })
}

fn presence_status_code(s: &str) -> i32 {
    match s {
        "online" => 1,
        "idle" => 2,
        "dnd" => 3,
        "invisible" => 4,
        "offline" => 5,
        _ => 0,
    }
}

fn get_bot_presence_status(_call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    presence_status_code(&lock(state).presence_status)
}

fn set_bot_presence_status(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    let Some(status) = presence_status_str(call.cell(0)) else {
        return 0;
    };
    lock(state).presence_status = status.to_string();
    1
}

fn trigger_bot_typing(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let channel_id = {
        let inner = lock(state);
        match inner.cache.channel(call.cell(0)) {
            Some(channel) if !channel.id.is_empty() => channel.id.clone(),
            _ => return 0,
        }
    };
    rest_async(
        host,
        state,
        Method::Post,
        format!("/channels/{channel_id}/typing"),
        None,
        String::new(),
        String::new(),
        Vec::new(),
        |_, _| {},
    )
}

fn set_bot_nickname(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let guild_id = {
        let inner = lock(state);
        match inner.cache.guild(call.cell(0)) {
            Some(guild) if !guild.id.is_empty() => guild.id.clone(),
            _ => return 0,
        }
    };
    let nickname = call.string(1);
    // Kosong = reset nickname; selain itu aturan username Discord.
    if !nickname.is_empty()
        && (nickname.len() < 2
            || nickname.len() > 32
            || nickname == "discordtag"
            || nickname == "everyone"
            || nickname == "here"
            || nickname.starts_with(['@', '#', ':'])
            || nickname.starts_with("```"))
    {
        return 0;
    }
    rest_async(
        host,
        state,
        Method::Patch,
        format!("/guilds/{guild_id}/members/@me/nick"),
        Some(json!({ "nick": nickname })),
        String::new(),
        String::new(),
        Vec::new(),
        |_, _| {},
    )
}

fn set_bot_activity(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    // Legacy: type PLAYING, field lain dibersihkan, "" membersihkan.
    // Tanpa validasi (persis ThisBot::SetActivity).
    let name = call.string(0);
    lock(state).activity = if name.is_empty() {
        json!([])
    } else {
        json!([{ "name": name, "type": 0 }])
    };
    1
}

/// Activity lengkap (`ThisBot::Activity` Bot.hpp). `start_ms`/`end_ms`
/// bentuk wire dari presence JSON, menang atas `start_ts`/`end_ts`
/// (detik, dari parameter Pawn) bila terisi.
#[derive(Default)]
struct Activity {
    kind: i32,
    name: String,
    state: String,
    details: String,
    url: String,
    emoji_name: String,
    emoji_id: String,
    emoji_animated: bool,
    start_ts: i64,
    end_ts: i64,
    start_ms: i64,
    end_ms: i64,
    application_id: String,
    large_image: String,
    large_text: String,
    small_image: String,
    small_text: String,
    party_id: String,
    party_current: i32,
    party_max: i32,
    secret_join: String,
    secret_spectate: String,
    secret_match: String,
    button1_label: String,
    button1_url: String,
    button2_label: String,
    button2_url: String,
    flags: i32,
    instance: bool,
}

impl Activity {
    fn new() -> Self {
        Activity {
            party_current: -1,
            party_max: -1,
            ..Activity::default()
        }
    }

    fn has_no_extra_fields(&self) -> bool {
        self.details.is_empty()
            && self.url.is_empty()
            && self.emoji_name.is_empty()
            && self.emoji_id.is_empty()
            && !self.emoji_animated
            && self.start_ts == 0
            && self.end_ts == 0
            && self.start_ms == 0
            && self.end_ms == 0
            && self.application_id.is_empty()
            && self.large_image.is_empty()
            && self.large_text.is_empty()
            && self.small_image.is_empty()
            && self.small_text.is_empty()
            && self.party_id.is_empty()
            && self.party_current < 0
            && self.party_max < 0
            && self.secret_join.is_empty()
            && self.secret_spectate.is_empty()
            && self.secret_match.is_empty()
            && self.button1_label.is_empty()
            && self.button1_url.is_empty()
            && self.button2_label.is_empty()
            && self.button2_url.is_empty()
            && self.flags == 0
            && !self.instance
    }

    /// `ValidateActivity` Bot.cpp persis.
    fn validate(&self) -> bool {
        if !(0..=5).contains(&self.kind) {
            return false;
        }
        if self.name.is_empty() && self.state.is_empty() {
            return self.has_no_extra_fields();
        }
        if self.name.len() > 128
            || self.state.len() > 128
            || self.details.len() > 128
            || self.url.len() > 512
            || self.emoji_name.len() > 64
        {
            return false;
        }
        if self.kind == 4 {
            if self.state.is_empty() {
                return false;
            }
        } else if self.name.is_empty() {
            return false;
        }
        if !self.url.is_empty()
            && (self.kind != 1
                || !(self.url.starts_with("http://") || self.url.starts_with("https://")))
        {
            return false;
        }
        if !self.emoji_id.is_empty()
            && (self.emoji_name.is_empty() || !snowflake_ok(&self.emoji_id))
        {
            return false;
        }
        if self.emoji_animated && self.emoji_id.is_empty() {
            return false;
        }
        let start_ms = if self.start_ms > 0 {
            self.start_ms
        } else {
            self.start_ts * 1000
        };
        let end_ms = if self.end_ms > 0 {
            self.end_ms
        } else {
            self.end_ts * 1000
        };
        if self.start_ts < 0
            || self.end_ts < 0
            || self.start_ms < 0
            || self.end_ms < 0
            || (start_ms > 0 && end_ms > 0 && end_ms < start_ms)
        {
            return false;
        }
        if !self.application_id.is_empty() && !snowflake_ok(&self.application_id) {
            return false;
        }
        if self.large_image.len() > 512
            || self.small_image.len() > 512
            || self.large_text.len() > 128
            || self.small_text.len() > 128
            || has_control_chars(&self.large_image)
            || has_control_chars(&self.small_image)
        {
            return false;
        }
        if (!self.large_text.is_empty() && self.large_image.is_empty())
            || (!self.small_text.is_empty() && self.small_image.is_empty())
        {
            return false;
        }
        if self.party_id.len() > 128 || has_control_chars(&self.party_id) {
            return false;
        }
        if (self.party_current < 0) != (self.party_max < 0)
            || self.party_current > 1_000_000
            || self.party_max > 1_000_000
            || (self.party_current >= 0
                && (self.party_max < 1 || self.party_current > self.party_max))
        {
            return false;
        }
        if self.secret_join.len() > 128
            || self.secret_spectate.len() > 128
            || self.secret_match.len() > 128
            || has_control_chars(&self.secret_join)
            || has_control_chars(&self.secret_spectate)
            || has_control_chars(&self.secret_match)
        {
            return false;
        }
        let check_button = |label: &str, url: &str| {
            if label.is_empty() && url.is_empty() {
                return true;
            }
            if label.is_empty() || url.is_empty() {
                return false;
            }
            label.len() <= 32
                && url.len() <= 512
                && !has_control_chars(label)
                && (url.starts_with("http://") || url.starts_with("https://"))
        };
        if !check_button(&self.button1_label, &self.button1_url)
            || !check_button(&self.button2_label, &self.button2_url)
        {
            return false;
        }
        if !self.button2_label.is_empty() && self.button1_label.is_empty() {
            return false;
        }
        if self.flags < 0 || self.flags > 0x1FF {
            return false;
        }
        true
    }

    /// `BuildActivityJson` Bot.cpp persis (field kosong dihilangkan).
    fn to_json(&self) -> serde_json::Value {
        let mut entry = Map::new();
        entry.insert("name".into(), json!(self.name));
        entry.insert("type".into(), json!(self.kind));
        if !self.state.is_empty() {
            entry.insert("state".into(), json!(self.state));
        }
        if !self.details.is_empty() {
            entry.insert("details".into(), json!(self.details));
        }
        if !self.url.is_empty() {
            entry.insert("url".into(), json!(self.url));
        }
        if !self.emoji_name.is_empty() {
            let mut emoji = Map::new();
            emoji.insert("name".into(), json!(self.emoji_name));
            if !self.emoji_id.is_empty() {
                emoji.insert("id".into(), json!(self.emoji_id));
            }
            if self.emoji_animated {
                emoji.insert("animated".into(), json!(true));
            }
            entry.insert("emoji".into(), serde_json::Value::Object(emoji));
        }
        let start_ms = if self.start_ms > 0 {
            self.start_ms
        } else {
            self.start_ts * 1000
        };
        let end_ms = if self.end_ms > 0 {
            self.end_ms
        } else {
            self.end_ts * 1000
        };
        if start_ms > 0 || end_ms > 0 {
            let mut ts = Map::new();
            if start_ms > 0 {
                ts.insert("start".into(), json!(start_ms));
            }
            if end_ms > 0 {
                ts.insert("end".into(), json!(end_ms));
            }
            entry.insert("timestamps".into(), serde_json::Value::Object(ts));
        }
        if !self.application_id.is_empty() {
            entry.insert("application_id".into(), json!(self.application_id));
        }
        if !self.large_image.is_empty() || !self.small_image.is_empty() {
            let mut assets = Map::new();
            if !self.large_image.is_empty() {
                assets.insert("large_image".into(), json!(self.large_image));
            }
            if !self.large_text.is_empty() {
                assets.insert("large_text".into(), json!(self.large_text));
            }
            if !self.small_image.is_empty() {
                assets.insert("small_image".into(), json!(self.small_image));
            }
            if !self.small_text.is_empty() {
                assets.insert("small_text".into(), json!(self.small_text));
            }
            entry.insert("assets".into(), serde_json::Value::Object(assets));
        }
        if !self.party_id.is_empty() || self.party_current >= 0 {
            let mut party = Map::new();
            if !self.party_id.is_empty() {
                party.insert("id".into(), json!(self.party_id));
            }
            if self.party_current >= 0 {
                party.insert("size".into(), json!([self.party_current, self.party_max]));
            }
            entry.insert("party".into(), serde_json::Value::Object(party));
        }
        if !self.secret_join.is_empty()
            || !self.secret_spectate.is_empty()
            || !self.secret_match.is_empty()
        {
            let mut secrets = Map::new();
            if !self.secret_join.is_empty() {
                secrets.insert("join".into(), json!(self.secret_join));
            }
            if !self.secret_spectate.is_empty() {
                secrets.insert("spectate".into(), json!(self.secret_spectate));
            }
            if !self.secret_match.is_empty() {
                secrets.insert("match".into(), json!(self.secret_match));
            }
            entry.insert("secrets".into(), serde_json::Value::Object(secrets));
        }
        if !self.button1_label.is_empty() {
            let mut buttons = vec![json!({
                "label": self.button1_label, "url": self.button1_url
            })];
            if !self.button2_label.is_empty() {
                buttons.push(json!({
                    "label": self.button2_label, "url": self.button2_url
                }));
            }
            entry.insert("buttons".into(), json!(buttons));
        }
        if self.flags != 0 {
            entry.insert("flags".into(), json!(self.flags));
        }
        if self.instance {
            entry.insert("instance".into(), json!(true));
        }
        serde_json::Value::Object(entry)
    }
}

/// `ThisBot::SetActivityEx`: validasi, normalisasi custom status,
/// status -1 (INVALID) mempertahankan status sekarang.
fn apply_activity(state: &Shared, mut activity: Activity, status_code: i32) -> i32 {
    if !activity.validate() {
        return 0;
    }
    let new_status = if status_code < 0 {
        None
    } else {
        match presence_status_str(status_code) {
            Some(s) => Some(s),
            None => return 0,
        }
    };
    if activity.kind == 4 && activity.name.is_empty() && !activity.state.is_empty() {
        activity.name = "Custom Status".to_string();
    }
    let mut inner = lock(state);
    inner.activity = if activity.name.is_empty() && activity.state.is_empty() {
        json!([])
    } else {
        json!([activity.to_json()])
    };
    if let Some(status) = new_status {
        inner.presence_status = status.to_string();
    }
    1
}

fn set_bot_activity_ex(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    let mut activity = Activity::new();
    activity.kind = call.cell(0);
    activity.name = call.string(1);
    activity.state = call.string(2);
    activity.url = call.string(3);
    activity.emoji_name = call.string(4);
    activity.emoji_id = call.string(5);
    activity.start_ts = i64::from(call.cell(6));
    activity.end_ts = i64::from(call.cell(7));
    apply_activity(state, activity, call.cell(8))
}

fn set_bot_activity_full(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    let mut a = Activity::new();
    a.kind = call.cell(0);
    a.name = call.string(1);
    a.state = call.string(2);
    a.details = call.string(3);
    a.url = call.string(4);
    a.emoji_name = call.string(5);
    a.emoji_id = call.string(6);
    a.start_ts = i64::from(call.cell(7));
    a.end_ts = i64::from(call.cell(8));
    a.large_image = call.string(9);
    a.large_text = call.string(10);
    a.small_image = call.string(11);
    a.small_text = call.string(12);
    a.party_id = call.string(13);
    a.party_current = call.cell(14);
    a.party_max = call.cell(15);
    a.secret_join = call.string(16);
    a.secret_spectate = call.string(17);
    a.secret_match = call.string(18);
    a.button1_label = call.string(19);
    a.button1_url = call.string(20);
    a.button2_label = call.string(21);
    a.button2_url = call.string(22);
    a.flags = call.cell(23);
    a.instance = call.cell(24) != 0;
    a.application_id = call.string(25);
    apply_activity(state, a, call.cell(26))
}

// --- SetBotPresenceJson: parse ketat ala ParseActivityJson Bot.cpp ---

fn reject_unknown_keys(obj: &Map<String, serde_json::Value>, allowed: &[&str]) -> bool {
    obj.keys().all(|k| allowed.contains(&k.as_str()))
}

fn opt_string(obj: &Map<String, serde_json::Value>, key: &str, dest: &mut String) -> bool {
    match obj.get(key) {
        None => true,
        Some(serde_json::Value::String(s)) => {
            *dest = s.clone();
            true
        }
        Some(_) => false,
    }
}

fn opt_bool(obj: &Map<String, serde_json::Value>, key: &str, dest: &mut bool) -> bool {
    match obj.get(key) {
        None => true,
        Some(serde_json::Value::Bool(b)) => {
            *dest = *b;
            true
        }
        Some(_) => false,
    }
}

fn opt_int(obj: &Map<String, serde_json::Value>, key: &str, dest: &mut i64) -> bool {
    match obj.get(key) {
        None => true,
        Some(v) => match v.as_i64() {
            Some(n) => {
                *dest = n;
                true
            }
            None => false,
        },
    }
}

fn parse_activity_json(value: &serde_json::Value) -> Option<Activity> {
    let obj = value.as_object()?;
    if !reject_unknown_keys(
        obj,
        &[
            "name",
            "type",
            "state",
            "details",
            "url",
            "emoji",
            "timestamps",
            "application_id",
            "assets",
            "party",
            "secrets",
            "buttons",
            "flags",
            "instance",
        ],
    ) {
        return None;
    }
    let mut a = Activity::new();
    let (mut kind, mut flags) = (0i64, 0i64);
    if !opt_string(obj, "name", &mut a.name)
        || !opt_string(obj, "state", &mut a.state)
        || !opt_string(obj, "details", &mut a.details)
        || !opt_string(obj, "url", &mut a.url)
        || !opt_string(obj, "application_id", &mut a.application_id)
        || !opt_int(obj, "type", &mut kind)
        || !opt_int(obj, "flags", &mut flags)
        || !opt_bool(obj, "instance", &mut a.instance)
    {
        return None;
    }
    a.kind = kind as i32;
    if !(0..=0x1FF).contains(&flags) {
        return None;
    }
    a.flags = flags as i32;
    if let Some(emoji) = obj.get("emoji") {
        let emoji = emoji.as_object()?;
        if !reject_unknown_keys(emoji, &["name", "id", "animated"])
            || !opt_string(emoji, "name", &mut a.emoji_name)
            || !opt_string(emoji, "id", &mut a.emoji_id)
            || !opt_bool(emoji, "animated", &mut a.emoji_animated)
            || a.emoji_name.is_empty()
        {
            return None;
        }
    }
    if let Some(ts) = obj.get("timestamps") {
        let ts = ts.as_object()?;
        if !reject_unknown_keys(ts, &["start", "end"])
            || !opt_int(ts, "start", &mut a.start_ms)
            || !opt_int(ts, "end", &mut a.end_ms)
        {
            return None;
        }
    }
    if let Some(assets) = obj.get("assets") {
        let assets = assets.as_object()?;
        if !reject_unknown_keys(
            assets,
            &["large_image", "large_text", "small_image", "small_text"],
        ) || !opt_string(assets, "large_image", &mut a.large_image)
            || !opt_string(assets, "large_text", &mut a.large_text)
            || !opt_string(assets, "small_image", &mut a.small_image)
            || !opt_string(assets, "small_text", &mut a.small_text)
        {
            return None;
        }
    }
    if let Some(party) = obj.get("party") {
        let party = party.as_object()?;
        if !reject_unknown_keys(party, &["id", "size"]) || !opt_string(party, "id", &mut a.party_id)
        {
            return None;
        }
        if let Some(size) = party.get("size") {
            let size = size.as_array()?;
            if size.len() != 2 {
                return None;
            }
            let cur = size[0].as_i64()?;
            let max = size[1].as_i64()?;
            if !(0..=1_000_000).contains(&cur) || !(0..=1_000_000).contains(&max) {
                return None;
            }
            a.party_current = cur as i32;
            a.party_max = max as i32;
        }
    }
    if let Some(secrets) = obj.get("secrets") {
        let secrets = secrets.as_object()?;
        if !reject_unknown_keys(secrets, &["join", "spectate", "match"])
            || !opt_string(secrets, "join", &mut a.secret_join)
            || !opt_string(secrets, "spectate", &mut a.secret_spectate)
            || !opt_string(secrets, "match", &mut a.secret_match)
        {
            return None;
        }
    }
    if let Some(buttons) = obj.get("buttons") {
        let buttons = buttons.as_array()?;
        if buttons.len() > 2 {
            return None;
        }
        for (i, button) in buttons.iter().enumerate() {
            let button = button.as_object()?;
            let (label, url) = if i == 0 {
                (&mut a.button1_label, &mut a.button1_url)
            } else {
                (&mut a.button2_label, &mut a.button2_url)
            };
            if !reject_unknown_keys(button, &["label", "url"])
                || !opt_string(button, "label", label)
                || !opt_string(button, "url", url)
            {
                return None;
            }
        }
    }
    // Entri di array harus activity nyata; membersihkan = "activities":[].
    if a.name.is_empty() && a.state.is_empty() {
        return None;
    }
    if a.kind == 4 && a.name.is_empty() {
        a.name = "Custom Status".to_string();
    }
    if !a.validate() {
        return None;
    }
    Some(a)
}

/// Patch presence dari JSON; `None` = input invalid (presence lama utuh).
/// Mengembalikan (status baru bila ada, activities baru bila ada).
fn parse_presence_json(text: &str) -> Option<(Option<&'static str>, Option<serde_json::Value>)> {
    if text.is_empty() || text.len() > 16384 {
        return None;
    }
    let input: serde_json::Value = serde_json::from_str(text).ok()?;
    let obj = input.as_object()?;
    if !reject_unknown_keys(obj, &["since", "activities", "status", "afk"]) {
        return None;
    }
    let mut status = None;
    if let Some(value) = obj.get("status") {
        let text = value.as_str()?;
        status = Some(match text {
            "online" => "online",
            "idle" => "idle",
            "dnd" => "dnd",
            "invisible" => "invisible",
            "offline" => "offline",
            _ => return None,
        });
    }
    if let Some(since) = obj.get("since") {
        // Divalidasi persis C++; tidak disimpan (tanpa field di Inner).
        if !since.is_null() && since.as_u64().is_none() && since.as_i64().map_or(true, |n| n < 0) {
            return None;
        }
    }
    if let Some(afk) = obj.get("afk") {
        if !afk.is_boolean() {
            return None;
        }
    }
    let mut activities = None;
    if let Some(list) = obj.get("activities") {
        let list = list.as_array()?;
        if list.len() > 5 {
            return None;
        }
        let mut built = Vec::with_capacity(list.len());
        for entry in list {
            built.push(parse_activity_json(entry)?.to_json());
        }
        activities = Some(serde_json::Value::Array(built));
    }
    Some((status, activities))
}

fn set_bot_presence_json(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    let Some((status, activities)) = parse_presence_json(&call.string(0)) else {
        return 0;
    };
    let mut inner = lock(state);
    if let Some(status) = status {
        inner.presence_status = status.to_string();
    }
    if let Some(activities) = activities {
        inner.activity = activities;
    }
    1
}

fn fetch_gateway(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    // GET /gateway publik: tanpa header Authorization (skip_auth C++).
    let callback = call.string(0);
    let format = call.string(1);
    let Some(extra) = callback_extra(call, 2, &format) else {
        return 0;
    };
    rest_async_opts(
        host,
        state,
        Method::Get,
        "/gateway".to_string(),
        None,
        callback,
        format,
        extra,
        RequestOptions::default().skip_auth(),
        |inner, response| store_gateway_url(inner, response),
    )
}

fn fetch_gateway_bot(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let callback = call.string(0);
    let format = call.string(1);
    let Some(extra) = callback_extra(call, 2, &format) else {
        return 0;
    };
    rest_async(
        host,
        state,
        Method::Get,
        "/gateway/bot".to_string(),
        None,
        callback,
        format,
        extra,
        |inner, response| store_gateway_url(inner, response),
    )
}

fn store_gateway_url(inner: &mut Inner, response: &crate::rest::RestResponse) {
    if response.is_success() {
        if let Ok(body) = response.json() {
            if let Some(url) = body.get("url").and_then(|u| u.as_str()) {
                if !url.is_empty() {
                    inner.gateway_url = url.to_string();
                }
            }
        }
    }
}

fn get_bot_application_flags(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    // C++: false sebelum READY pertama (flags belum diketahui,
    // beda dari flags asli 0); hanya 32 bit bawah yang muat cell.
    let Some(flags) = crate::events::application_flags() else {
        return 0;
    };
    call.write_ref(0, (flags & 0xFFFF_FFFF) as u32 as i32) as i32
}

fn get_shard_info(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    // Tanpa config shard: (0, 1) = tidak di-shard (bawaan C++).
    (call.write_ref(0, 0) && call.write_ref(1, 1)) as i32
}

// ---------------------------------------------------------------------------
// Misc: escape markdown + embed builder + permissions
// ---------------------------------------------------------------------------

/// `DCC_EscapeMarkdown` persis, termasuk keanehan flag `skip`: backslash
/// menandai char markdown berikutnya tidak di-escape, dan flag bertahan
/// melewati char non-markdown.
fn escape_markdown(src: &str) -> String {
    let mut dest = String::with_capacity(src.len());
    let mut skip = false;
    for ch in src.chars() {
        if ch == '\\' {
            skip = true;
        } else if matches!(ch, '_' | '*' | '~' | '`' | '|') {
            if skip {
                skip = false;
            } else {
                dest.push('\\');
            }
        }
        dest.push(ch);
    }
    dest
}

fn escape_markdown_native(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    let dest = escape_markdown(&call.string(0));
    if write_str(call, 1, &dest) == 0 {
        return -1;
    }
    dest.len() as i32
}

/// Objek embed API v10 (`Embed::ToJson`): field kosong dihilangkan,
/// `color` selalu ada.
#[allow(clippy::too_many_arguments)]
fn embed_value(
    title: &str,
    description: &str,
    url: &str,
    timestamp: &str,
    color: i32,
    footer_text: &str,
    footer_icon_url: &str,
    thumbnail_url: &str,
    image_url: &str,
) -> serde_json::Value {
    let mut obj = Map::new();
    if !title.is_empty() {
        obj.insert("title".into(), json!(title));
    }
    if !description.is_empty() {
        obj.insert("description".into(), json!(description));
    }
    if !url.is_empty() {
        obj.insert("url".into(), json!(url));
    }
    if !timestamp.is_empty() {
        obj.insert("timestamp".into(), json!(timestamp));
    }
    obj.insert("color".into(), json!(color));
    if !footer_text.is_empty() || !footer_icon_url.is_empty() {
        let mut footer = Map::new();
        if !footer_text.is_empty() {
            footer.insert("text".into(), json!(footer_text));
        }
        if !footer_icon_url.is_empty() {
            footer.insert("icon_url".into(), json!(footer_icon_url));
        }
        obj.insert("footer".into(), serde_json::Value::Object(footer));
    }
    if !thumbnail_url.is_empty() {
        obj.insert("thumbnail".into(), json!({ "url": thumbnail_url }));
    }
    if !image_url.is_empty() {
        obj.insert("image".into(), json!({ "url": image_url }));
    }
    serde_json::Value::Object(obj)
}

fn create_embed(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    let value = embed_value(
        &call.string(0),
        &call.string(1),
        &call.string(2),
        &call.string(3),
        call.cell(4),
        &call.string(5),
        &call.string(6),
        &call.string(7),
        &call.string(8),
    );
    builder_push(&mut lock(state).embeds, value)
}

fn delete_embed(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    builder_delete(&mut lock(state).embeds, call.cell(0)) as i32
}

/// Setter string embed: nilai kosong menghapus key (padanan field kosong
/// yang dihilangkan `ToJson`). 0 bila handle invalid.
fn embed_set_str(state: &Shared, handle: i32, key: &str, value: &str) -> i32 {
    let mut inner = lock(state);
    let Some(embed) = builder_get_mut(&mut inner.embeds, handle).and_then(|v| v.as_object_mut())
    else {
        return 0;
    };
    if value.is_empty() {
        embed.remove(key);
    } else {
        embed.insert(key.to_string(), json!(value));
    }
    1
}

fn add_embed_field(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    let mut inner = lock(state);
    let Some(embed) =
        builder_get_mut(&mut inner.embeds, call.cell(0)).and_then(|v| v.as_object_mut())
    else {
        return 0;
    };
    let fields = embed
        .entry("fields".to_string())
        .or_insert_with(|| json!([]));
    if let Some(fields) = fields.as_array_mut() {
        // Discord menolak > 25 field; C++ mengabaikan kegagalan AddField
        // dan native tetap mengembalikan 1.
        if fields.len() < 25 {
            fields.push(json!({
                "name": call.string(1),
                "value": call.string(2),
                "inline": call.cell(3) != 0,
            }));
        }
    }
    1
}

fn set_embed_title(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    embed_set_str(state, call.cell(0), "title", &call.string(1))
}
fn set_embed_description(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    embed_set_str(state, call.cell(0), "description", &call.string(1))
}
fn set_embed_url(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    embed_set_str(state, call.cell(0), "url", &call.string(1))
}
fn set_embed_timestamp(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    embed_set_str(state, call.cell(0), "timestamp", &call.string(1))
}

fn set_embed_color(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    let mut inner = lock(state);
    let Some(embed) =
        builder_get_mut(&mut inner.embeds, call.cell(0)).and_then(|v| v.as_object_mut())
    else {
        return 0;
    };
    embed.insert("color".into(), json!(call.cell(1)));
    1
}

fn set_embed_footer(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    let (text, icon) = (call.string(1), call.string(2));
    let mut inner = lock(state);
    let Some(embed) =
        builder_get_mut(&mut inner.embeds, call.cell(0)).and_then(|v| v.as_object_mut())
    else {
        return 0;
    };
    if text.is_empty() && icon.is_empty() {
        embed.remove("footer");
    } else {
        let mut footer = Map::new();
        if !text.is_empty() {
            footer.insert("text".into(), json!(text));
        }
        if !icon.is_empty() {
            footer.insert("icon_url".into(), json!(icon));
        }
        embed.insert("footer".into(), serde_json::Value::Object(footer));
    }
    1
}

fn embed_set_url_obj(state: &Shared, handle: i32, key: &str, url: &str) -> i32 {
    let mut inner = lock(state);
    let Some(embed) = builder_get_mut(&mut inner.embeds, handle).and_then(|v| v.as_object_mut())
    else {
        return 0;
    };
    if url.is_empty() {
        embed.remove(key);
    } else {
        embed.insert(key.to_string(), json!({ "url": url }));
    }
    1
}

fn set_embed_thumbnail(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    embed_set_url_obj(state, call.cell(0), "thumbnail", &call.string(1))
}
fn set_embed_image(call: &mut NativeCall, state: &Shared, _host: &Host) -> i32 {
    embed_set_url_obj(state, call.cell(0), "image", &call.string(1))
}

fn permission_has(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    let Some(permissions) = parse_u64_dec(&call.string(0)) else {
        return 0;
    };
    let wanted = join_u64(call.cell(1), call.cell(2));
    ((permissions & wanted) == wanted) as i32
}

fn permission_has_any(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    let Some(permissions) = parse_u64_dec(&call.string(0)) else {
        return 0;
    };
    let wanted = join_u64(call.cell(1), call.cell(2));
    ((permissions & wanted) != 0) as i32
}

fn permissions_to_string(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    let text = join_u64(call.cell(0), call.cell(1)).to_string();
    write_str(call, 2, &text)
}

fn permissions_from_string(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    let Some(permissions) = parse_u64_dec(&call.string(0)) else {
        return 0;
    };
    let low = (permissions & 0xFFFF_FFFF) as u32 as i32;
    let high = (permissions >> 32) as u32 as i32;
    (call.write_ref(1, low) && call.write_ref(2, high)) as i32
}

// ---------------------------------------------------------------------------
// Misc: lobby (natives_automod.cpp)
// ---------------------------------------------------------------------------

/// `ParseLobbyMetadata`: "" = tidak diberikan, "null" = hapus eksplisit,
/// selain itu objek string->string total key+value <= 1000.
/// `None` = invalid; `Some(None)` = tidak diberikan.
fn parse_lobby_metadata(text: &str) -> Option<Option<serde_json::Value>> {
    if text.is_empty() {
        return Some(None);
    }
    if text == "null" {
        return Some(Some(serde_json::Value::Null));
    }
    if text.len() > 8 * 1024 {
        return None;
    }
    let parsed: serde_json::Value = serde_json::from_str(text).ok()?;
    let obj = parsed.as_object()?;
    let mut total = 0usize;
    for (key, value) in obj {
        total += key.len() + value.as_str()?.len();
    }
    if total > 1000 {
        return None;
    }
    Some(Some(parsed))
}

fn validate_lobby_member(member: &serde_json::Value, allow_remove: bool) -> bool {
    let Some(obj) = member.as_object() else {
        return false;
    };
    for (key, value) in obj {
        let ok = match key.as_str() {
            "id" => value.as_str().map_or(false, snowflake_ok),
            "metadata" => {
                value.is_null()
                    || parse_lobby_metadata(&value.to_string()).map_or(false, |m| m.is_some())
            }
            "flags" => value.as_i64().map_or(false, |f| f >= 0 && (f & !1) == 0),
            "additional_name" => {
                value.is_null() || value.as_str().map_or(false, |s| validate_text(s, 80))
            }
            "remove_member" if allow_remove => value.is_boolean(),
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    obj.contains_key("id")
}

/// `ParseLobbyMembers`: array min..=25 objek member.
fn parse_lobby_members(
    text: &str,
    min_count: usize,
    allow_remove: bool,
) -> Option<serde_json::Value> {
    if text.len() > 32 * 1024 {
        return None;
    }
    let parsed: serde_json::Value = serde_json::from_str(text).ok()?;
    let list = parsed.as_array()?;
    if list.len() < min_count || list.len() > 25 {
        return None;
    }
    if !list.iter().all(|m| validate_lobby_member(m, allow_remove)) {
        return None;
    }
    Some(parsed)
}

fn validate_idle_timeout(value: i32) -> bool {
    value == -1 || (5..=604_800).contains(&value)
}

fn create_lobby(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let idle = call.cell(2);
    let Some(metadata) = parse_lobby_metadata(&call.string(0)) else {
        return 0;
    };
    if !validate_idle_timeout(idle) {
        return 0;
    }
    let mut payload = Map::new();
    if let Some(metadata) = metadata {
        payload.insert("metadata".into(), metadata);
    }
    let members_json = call.string(1);
    if !members_json.is_empty() {
        let Some(members) = parse_lobby_members(&members_json, 0, false) else {
            return 0;
        };
        payload.insert("members".into(), members);
    }
    if idle != -1 {
        payload.insert("idle_timeout_seconds".into(), json!(idle));
    }
    queue_rest(
        call,
        host,
        state,
        Method::Post,
        "/lobbies".to_string(),
        Some(serde_json::Value::Object(payload)),
        3,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn create_or_join_lobby_impl(
    call: &NativeCall,
    state: &Shared,
    host: &Host,
    bearer: Option<String>,
    secret: String,
    lobby_metadata_json: String,
    member_metadata_json: String,
    idle: i32,
    cb_idx: usize,
) -> i32 {
    if !validate_text(&secret, 250) || has_control_chars(&secret) {
        return 0;
    }
    let (Some(lobby_metadata), Some(member_metadata)) = (
        parse_lobby_metadata(&lobby_metadata_json),
        parse_lobby_metadata(&member_metadata_json),
    ) else {
        return 0;
    };
    if !validate_idle_timeout(idle) {
        return 0;
    }
    let mut payload = Map::new();
    payload.insert("secret".into(), json!(secret));
    if idle != -1 {
        payload.insert("idle_timeout_seconds".into(), json!(idle));
    }
    if let Some(metadata) = lobby_metadata {
        payload.insert("lobby_metadata".into(), metadata);
    }
    if let Some(metadata) = member_metadata {
        payload.insert("member_metadata".into(), metadata);
    }
    queue_rest(
        call,
        host,
        state,
        Method::Put,
        "/lobbies".to_string(),
        Some(serde_json::Value::Object(payload)),
        cb_idx,
        bearer,
    )
}

fn create_or_join_lobby(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    // Endpoint bearer; token bot mengharapkan 401 (persis C++).
    create_or_join_lobby_impl(
        call,
        state,
        host,
        None,
        call.string(0),
        call.string(1),
        call.string(2),
        call.cell(3),
        4,
    )
}

fn create_or_join_lobby_ex(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let bearer = call.string(1);
    if !validate_bearer(&bearer) {
        return 0;
    }
    create_or_join_lobby_impl(
        call,
        state,
        host,
        Some(bearer),
        call.string(0),
        call.string(2),
        call.string(3),
        call.cell(4),
        5,
    )
}

fn fetch_lobby(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let lobby_id = call.string(0);
    if !snowflake_ok(&lobby_id) {
        return 0;
    }
    queue_rest(
        call,
        host,
        state,
        Method::Get,
        format!("/lobbies/{lobby_id}"),
        None,
        1,
        None,
    )
}

fn modify_lobby(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let lobby_id = call.string(0);
    let idle = call.cell(3);
    let Some(metadata) = parse_lobby_metadata(&call.string(1)) else {
        return 0;
    };
    if !snowflake_ok(&lobby_id) || !validate_idle_timeout(idle) {
        return 0;
    }
    let mut payload = Map::new();
    if let Some(metadata) = metadata {
        payload.insert("metadata".into(), metadata);
    }
    let members_json = call.string(2);
    if !members_json.is_empty() {
        let Some(members) = parse_lobby_members(&members_json, 0, false) else {
            return 0;
        };
        payload.insert("members".into(), members);
    }
    if idle != -1 {
        payload.insert("idle_timeout_seconds".into(), json!(idle));
    }
    if payload.is_empty() {
        return 0;
    }
    queue_rest(
        call,
        host,
        state,
        Method::Patch,
        format!("/lobbies/{lobby_id}"),
        Some(serde_json::Value::Object(payload)),
        4,
        None,
    )
}

fn delete_lobby(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let lobby_id = call.string(0);
    if !snowflake_ok(&lobby_id) {
        return 0;
    }
    queue_rest(
        call,
        host,
        state,
        Method::Delete,
        format!("/lobbies/{lobby_id}"),
        None,
        1,
        None,
    )
}

fn link_lobby_channel_impl(
    call: &NativeCall,
    state: &Shared,
    host: &Host,
    bearer: Option<String>,
    lobby_id: String,
    channel_id: String,
    cb_idx: usize,
) -> i32 {
    if !snowflake_ok(&lobby_id) || !(channel_id.is_empty() || snowflake_ok(&channel_id)) {
        return 0;
    }
    let mut payload = Map::new();
    if !channel_id.is_empty() {
        payload.insert("channel_id".into(), json!(channel_id));
    }
    queue_rest(
        call,
        host,
        state,
        Method::Patch,
        format!("/lobbies/{lobby_id}/channel-linking"),
        Some(serde_json::Value::Object(payload)),
        cb_idx,
        bearer,
    )
}

fn link_lobby_channel(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    link_lobby_channel_impl(call, state, host, None, call.string(0), call.string(1), 2)
}

fn link_lobby_channel_ex(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let bearer = call.string(1);
    if !validate_bearer(&bearer) {
        return 0;
    }
    link_lobby_channel_impl(
        call,
        state,
        host,
        Some(bearer),
        call.string(0),
        call.string(2),
        3,
    )
}

fn add_lobby_member(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let lobby_id = call.string(0);
    let user_id = call.string(1);
    let flags = call.cell(3);
    let additional_name = call.string(4);
    let Some(metadata) = parse_lobby_metadata(&call.string(2)) else {
        return 0;
    };
    if !snowflake_ok(&lobby_id) || !snowflake_ok(&user_id) {
        return 0;
    }
    if flags != -1 && (flags < 0 || (flags & !1) != 0) {
        return 0;
    }
    if !additional_name.is_empty() && additional_name != "-" && !validate_text(&additional_name, 80)
    {
        return 0;
    }
    let mut payload = Map::new();
    if let Some(metadata) = metadata {
        payload.insert("metadata".into(), metadata);
    }
    if flags != -1 {
        payload.insert("flags".into(), json!(flags));
    }
    if additional_name == "-" {
        payload.insert("additional_name".into(), serde_json::Value::Null);
    } else if !additional_name.is_empty() {
        payload.insert("additional_name".into(), json!(additional_name));
    }
    queue_rest(
        call,
        host,
        state,
        Method::Put,
        format!("/lobbies/{lobby_id}/members/{user_id}"),
        Some(serde_json::Value::Object(payload)),
        5,
        None,
    )
}

fn remove_lobby_member(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let lobby_id = call.string(0);
    let user_id = call.string(1);
    if !snowflake_ok(&lobby_id) || !snowflake_ok(&user_id) {
        return 0;
    }
    queue_rest(
        call,
        host,
        state,
        Method::Delete,
        format!("/lobbies/{lobby_id}/members/{user_id}"),
        None,
        2,
        None,
    )
}

fn leave_lobby_impl(
    call: &NativeCall,
    state: &Shared,
    host: &Host,
    bearer: Option<String>,
    lobby_id: String,
    cb_idx: usize,
) -> i32 {
    if !snowflake_ok(&lobby_id) {
        return 0;
    }
    queue_rest(
        call,
        host,
        state,
        Method::Delete,
        format!("/lobbies/{lobby_id}/members/@me"),
        None,
        cb_idx,
        bearer,
    )
}

fn leave_lobby(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    leave_lobby_impl(call, state, host, None, call.string(0), 1)
}

fn leave_lobby_ex(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let bearer = call.string(1);
    if !validate_bearer(&bearer) {
        return 0;
    }
    leave_lobby_impl(call, state, host, Some(bearer), call.string(0), 2)
}

fn create_lobby_invite_impl(
    call: &NativeCall,
    state: &Shared,
    host: &Host,
    bearer: Option<String>,
    lobby_id: String,
    user_id: String,
    cb_idx: usize,
) -> i32 {
    if !snowflake_ok(&lobby_id) || !(user_id.is_empty() || snowflake_ok(&user_id)) {
        return 0;
    }
    let member = if user_id.is_empty() { "@me" } else { &user_id };
    queue_rest(
        call,
        host,
        state,
        Method::Post,
        format!("/lobbies/{lobby_id}/members/{member}/invites"),
        None,
        cb_idx,
        bearer,
    )
}

fn create_lobby_invite(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    create_lobby_invite_impl(call, state, host, None, call.string(0), call.string(1), 2)
}

fn create_lobby_invite_ex(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let bearer = call.string(1);
    if !validate_bearer(&bearer) {
        return 0;
    }
    create_lobby_invite_impl(
        call,
        state,
        host,
        Some(bearer),
        call.string(0),
        call.string(2),
        3,
    )
}

fn bulk_update_lobby_members(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let lobby_id = call.string(0);
    let Some(members) = parse_lobby_members(&call.string(1), 1, true) else {
        return 0;
    };
    if !snowflake_ok(&lobby_id) {
        return 0;
    }
    queue_rest(
        call,
        host,
        state,
        Method::Post,
        format!("/lobbies/{lobby_id}/members/bulk"),
        Some(members),
        2,
        None,
    )
}

fn fetch_lobby_messages_impl(
    call: &NativeCall,
    state: &Shared,
    host: &Host,
    bearer: Option<String>,
    lobby_id: String,
    limit: i32,
    cb_idx: usize,
) -> i32 {
    if !snowflake_ok(&lobby_id) || !(1..=200).contains(&limit) {
        return 0;
    }
    queue_rest(
        call,
        host,
        state,
        Method::Get,
        format!("/lobbies/{lobby_id}/messages?limit={limit}"),
        None,
        cb_idx,
        bearer,
    )
}

fn fetch_lobby_messages(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    fetch_lobby_messages_impl(call, state, host, None, call.string(0), call.cell(1), 2)
}

fn fetch_lobby_messages_ex(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let bearer = call.string(1);
    if !validate_bearer(&bearer) {
        return 0;
    }
    fetch_lobby_messages_impl(
        call,
        state,
        host,
        Some(bearer),
        call.string(0),
        call.cell(2),
        3,
    )
}

#[allow(clippy::too_many_arguments)]
fn send_lobby_message_impl(
    call: &NativeCall,
    state: &Shared,
    host: &Host,
    bearer: Option<String>,
    lobby_id: String,
    content: String,
    metadata_json: String,
    flags: i32,
    cb_idx: usize,
) -> i32 {
    let Some(metadata) = parse_lobby_metadata(&metadata_json) else {
        return 0;
    };
    if !snowflake_ok(&lobby_id) || !validate_text(&content, 2000) || flags < -1 {
        return 0;
    }
    let mut payload = Map::new();
    payload.insert("content".into(), json!(content));
    if let Some(metadata) = metadata {
        if !metadata.is_null() {
            payload.insert("metadata".into(), metadata);
        }
    }
    if flags != -1 {
        payload.insert("flags".into(), json!(flags));
    }
    queue_rest(
        call,
        host,
        state,
        Method::Post,
        format!("/lobbies/{lobby_id}/messages"),
        Some(serde_json::Value::Object(payload)),
        cb_idx,
        bearer,
    )
}

fn send_lobby_message(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    send_lobby_message_impl(
        call,
        state,
        host,
        None,
        call.string(0),
        call.string(1),
        call.string(2),
        call.cell(3),
        4,
    )
}

fn send_lobby_message_ex(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let bearer = call.string(2);
    if !validate_bearer(&bearer) {
        return 0;
    }
    send_lobby_message_impl(
        call,
        state,
        host,
        Some(bearer),
        call.string(0),
        call.string(1),
        call.string(3),
        call.cell(4),
        5,
    )
}

fn set_lobby_moderation_metadata(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let lobby_id = call.string(0);
    let message_id = call.string(1);
    if !snowflake_ok(&lobby_id) || !snowflake_ok(&message_id) {
        return 0;
    }
    let text = call.string(2);
    if text.len() > 8 * 1024 {
        return 0;
    }
    let Ok(metadata) = serde_json::from_str::<serde_json::Value>(&text) else {
        return 0;
    };
    let Some(obj) = metadata.as_object() else {
        return 0;
    };
    if obj.len() > 5
        || obj
            .iter()
            .any(|(k, v)| k.len() > 1024 || v.as_str().map_or(true, |s| s.len() > 2000))
    {
        return 0;
    }
    queue_rest(
        call,
        host,
        state,
        Method::Put,
        format!("/lobbies/{lobby_id}/messages/{message_id}/moderation-metadata"),
        Some(metadata),
        3,
        None,
    )
}

// ---------------------------------------------------------------------------
// Misc: attachment CDN URL (natives_guild.cpp)
// ---------------------------------------------------------------------------

fn url_encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn attachment_cdn_url(
    channel_id: &str,
    attachment_id: &str,
    filename: &str,
    ex: &str,
    is: &str,
    hm: &str,
) -> Option<String> {
    if !snowflake_ok(channel_id) || !snowflake_ok(attachment_id) {
        return None;
    }
    if filename.is_empty()
        || filename.len() > 255
        || has_control_chars(filename)
        || filename.contains(['/', '\\'])
    {
        return None;
    }
    let is_hex = |value: &str, max: usize| {
        !value.is_empty() && value.len() <= max && value.bytes().all(|b| b.is_ascii_hexdigit())
    };
    let any_signature = !ex.is_empty() || !is.is_empty() || !hm.is_empty();
    if any_signature && !(is_hex(ex, 16) && is_hex(is, 16) && is_hex(hm, 128)) {
        return None;
    }
    let mut url = format!(
        "https://cdn.discordapp.com/attachments/{channel_id}/{attachment_id}/{}",
        url_encode_path_segment(filename)
    );
    if any_signature {
        url.push_str(&format!("?ex={ex}&is={is}&hm={hm}"));
    }
    Some(url)
}

fn get_attachment_cdn_url(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    let Some(url) = attachment_cdn_url(
        &call.string(0),
        &call.string(1),
        &call.string(2),
        &call.string(3),
        &call.string(4),
        &call.string(5),
    ) else {
        return 0;
    };
    write_str(call, 6, &url)
}

// ---------------------------------------------------------------------------
// Generic: REST bebas + upload + JSON helper (natives.cpp)
// ---------------------------------------------------------------------------

/// `NormalizeRestMethod`: uppercase lalu harus GET/POST/PUT/PATCH/DELETE.
fn normalize_rest_method(method: &str) -> Option<Method> {
    Method::parse(&method.to_ascii_uppercase()).ok()
}

/// `ValidateRestPath`: path relatif API v10; awalan `/api/v10` dibuang,
/// yang bisa keluar dari base / menyuntik request line ditolak.
fn validate_rest_path(path: &str) -> Option<String> {
    let mut path = path.to_string();
    if let Some(rest) = path.strip_prefix("/api/v10") {
        if rest.is_empty() || rest.starts_with('/') || rest.starts_with('?') {
            path = rest.to_string();
            if path.is_empty() || path.starts_with('?') {
                path = format!("/{path}");
            }
        }
    }
    let ok = !path.is_empty()
        && path.len() <= 2048
        && path.starts_with('/')
        && !path.starts_with("//")
        && !path.starts_with("/api/")
        && !path.contains('\\')
        && !path.contains('#')
        && !path.contains(' ')
        && !has_control_chars(&path)
        && !path.contains("/../")
        && !path.ends_with("/..");
    ok.then_some(path)
}

/// `ValidateRestJsonBody`: kosong boleh, selain itu JSON valid <= 1 MiB.
fn parse_rest_body(body: &str) -> Option<Option<serde_json::Value>> {
    if body.is_empty() {
        return Some(None);
    }
    if body.len() > 1024 * 1024 {
        return None;
    }
    serde_json::from_str(body).ok().map(Some)
}

fn send_rest_request_impl(
    call: &NativeCall,
    state: &Shared,
    host: &Host,
    audit_reason: String,
    cb_idx: usize,
) -> i32 {
    let Some(method) = normalize_rest_method(&call.string(0)) else {
        return 0;
    };
    let Some(path) = validate_rest_path(&call.string(1)) else {
        return 0;
    };
    let Some(body) = parse_rest_body(&call.string(2)) else {
        return 0;
    };
    if audit_reason.len() > 512 || has_control_chars(&audit_reason) {
        return 0;
    }
    let callback = call.string(cb_idx);
    let format = call.string(cb_idx + 1);
    let Some(extra) = callback_extra(call, cb_idx + 2, &format) else {
        return 0;
    };
    let mut options = RequestOptions::default();
    if !audit_reason.is_empty() {
        options = options.audit_reason(audit_reason);
    }
    rest_async_opts(
        host,
        state,
        method,
        path,
        body,
        callback,
        format,
        extra,
        options,
        |_, _| {},
    )
}

fn send_rest_request(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    send_rest_request_impl(call, state, host, String::new(), 3)
}

fn send_rest_request_ex(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let audit_reason = call.string(3);
    send_rest_request_impl(call, state, host, audit_reason, 4)
}

fn upload_rest_file(call: &mut NativeCall, state: &Shared, host: &Host) -> i32 {
    let Some(method) = normalize_rest_method(&call.string(0)) else {
        return 0;
    };
    let Some(path) = validate_rest_path(&call.string(1)) else {
        return 0;
    };
    let payload_json = call.string(2);
    if parse_rest_body(&payload_json).is_none() {
        return 0;
    }
    let file_path = call.string(3);
    if file_path.is_empty() || has_control_chars(&file_path) {
        return 0;
    }
    let mut filename = call.string(4);
    if filename.is_empty() {
        filename = file_path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .to_string();
    }
    if filename.is_empty()
        || filename.len() > 255
        || filename.contains(['/', '\\', '"'])
        || has_control_chars(&filename)
    {
        return 0;
    }
    let mut content_type = call.string(5);
    if content_type.is_empty() {
        content_type = "application/octet-stream".to_string();
    }
    if content_type.len() > 128
        || content_type.contains(['"', '\\'])
        || has_control_chars(&content_type)
    {
        return 0;
    }
    let callback = call.string(6);
    let format = call.string(7);
    let Some(extra) = callback_extra(call, 8, &format) else {
        return 0;
    };
    // Baca sinkron di main thread (cap 25 MiB); gagal baca dilaporkan
    // lewat callback status 0, tanpa callback native mengembalikan 0.
    let data = std::fs::metadata(&file_path)
        .ok()
        .filter(|m| m.is_file() && m.len() <= 25 * 1024 * 1024)
        .and_then(|_| std::fs::read(&file_path).ok());
    let Some(data) = data else {
        if callback.is_empty() {
            return 0;
        }
        let host = *host;
        host.post_main_thread(move || {
            deliver_callback(&host, &callback, &format, &extra, 0, "");
        });
        return 1;
    };
    let part = MultipartPart::file("files[0]", filename, Some(content_type), data);
    rest_multipart_async(
        host,
        state,
        method,
        path,
        if payload_json.is_empty() {
            None
        } else {
            Some(payload_json)
        },
        vec![part],
        callback,
        format,
        extra,
        RequestOptions::default(),
        |_, _| {},
    )
}

// --- JSON helper: path titik ("author.username", "embeds.0.title") ---

fn parse_json_for_native(text: &str) -> Option<serde_json::Value> {
    if text.is_empty() || text.len() > 1024 * 1024 {
        return None;
    }
    serde_json::from_str(text).ok()
}

/// `ResolveJsonPath` persis: "" = root, segmen kosong / path > 512 /
/// kedalaman > 64 / indeks array non-numerik atau di luar jangkauan /
/// segmen ke skalar = tidak ketemu.
fn resolve_json_path<'a>(root: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    if path.is_empty() {
        return Some(root);
    }
    if path.len() > 512 {
        return None;
    }
    let mut current = root;
    let mut depth = 0usize;
    for segment in path.split('.') {
        depth += 1;
        if segment.is_empty() || depth > 64 {
            return None;
        }
        current = match current {
            serde_json::Value::Object(map) => map.get(segment)?,
            serde_json::Value::Array(list) => {
                if !segment.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                // Indeks yang melampaui ukuran array gagal di tengah
                // jalan, sama seperti akumulasi C++.
                let mut index: usize = 0;
                for b in segment.bytes() {
                    index = index.checked_mul(10)?.checked_add((b - b'0') as usize)?;
                    if index >= list.len() {
                        return None;
                    }
                }
                &list[index]
            }
            _ => return None,
        };
    }
    Some(current)
}

fn json_value_at(call: &NativeCall) -> Option<serde_json::Value> {
    let root = parse_json_for_native(&call.string(0))?;
    resolve_json_path(&root, &call.string(1)).cloned()
}

fn json_get_string(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    // Dest dibersihkan saat gagal (WriteJsonDest C++).
    match json_value_at(call).and_then(|v| v.as_str().map(str::to_string)) {
        Some(text) => write_str(call, 2, &text),
        None => {
            write_str(call, 2, "");
            0
        }
    }
}

fn json_get_int(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    let default = call.cell(2);
    let Some(value) = json_value_at(call) else {
        return default;
    };
    // Unsigned dulu: snowflake u64 besar -> default, bukan wrap cell.
    if let Some(v) = value.as_u64() {
        return if v <= i32::MAX as u64 {
            v as i32
        } else {
            default
        };
    }
    if let Some(v) = value.as_i64() {
        return if (i32::MIN as i64..=i32::MAX as i64).contains(&v) {
            v as i32
        } else {
            default
        };
    }
    default
}

fn json_get_float(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    let default = call.float(2);
    let Some(v) = json_value_at(call).and_then(|v| v.as_f64()) else {
        return default.to_bits() as i32;
    };
    if !v.is_finite() || v > f32::MAX as f64 || v < -(f32::MAX as f64) {
        return default.to_bits() as i32;
    }
    (v as f32).to_bits() as i32
}

fn json_get_bool(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    match json_value_at(call).and_then(|v| v.as_bool()) {
        Some(b) => b as i32,
        None => (call.cell(2) != 0) as i32,
    }
}

fn json_has(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    // True juga bila nilainya JSON null: path-nya ada.
    json_value_at(call).is_some() as i32
}

fn json_array_size(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    match json_value_at(call) {
        Some(serde_json::Value::Array(list)) if list.len() <= i32::MAX as usize => {
            list.len() as i32
        }
        _ => -1,
    }
}

fn json_get_raw(call: &mut NativeCall, _state: &Shared, _host: &Host) -> i32 {
    match json_value_at(call) {
        Some(value) => write_str(call, 2, &value.to_string()),
        None => {
            write_str(call, 2, "");
            0
        }
    }
}

// ---------------------------------------------------------------------------
// Test
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Nama native domain bot/misc/generic dari QA-LEDGER.md: nama adalah
    /// token `DCC_...` yang diikuti `(` di signature.
    fn ledger_names() -> BTreeSet<String> {
        let ledger = include_str!("../QA-LEDGER.md");
        let mut domain = "";
        let mut names = BTreeSet::new();
        for line in ledger.lines() {
            if let Some(rest) = line.strip_prefix("## ") {
                domain = rest.split(' ').next().unwrap_or("");
            }
            if !matches!(domain, "bot" | "misc" | "generic") || !line.contains("| native |") {
                continue;
            }
            let signature = line.split('`').nth(1).unwrap_or("");
            for (i, _) in signature.match_indices("DCC_") {
                let tail = &signature[i..];
                let end = tail
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .unwrap_or(tail.len());
                if tail[end..].starts_with('(') {
                    names.insert(tail[..end].to_string());
                }
            }
        }
        names
    }

    #[test]
    fn daftar_native_persis_ledger_60() {
        let ledger = ledger_names();
        let ours: BTreeSet<String> = NATIVES.iter().map(|(n, _)| n.to_string()).collect();
        assert_eq!(ledger.len(), 60, "ledger bot+misc+generic harus 60");
        assert_eq!(NATIVES.len(), 60);
        assert_eq!(ours, ledger);
        // Semua punya handler dan signature token ABI yang valid.
        for (name, sig) in NATIVES {
            assert!(handler(name).is_some(), "{name} tanpa handler");
            let sig: String = sig.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(
                samp_plugin_sdk::abi::parse_signature(&sig).is_ok(),
                "{name} signature {sig} tidak valid"
            );
        }
    }

    #[test]
    fn escape_markdown_persis_cpp() {
        assert_eq!(escape_markdown("halo *dunia*"), "halo \\*dunia\\*");
        assert_eq!(
            escape_markdown("_a_ ~b~ `c` |d|"),
            "\\_a\\_ \\~b\\~ \\`c\\` \\|d\\|"
        );
        // Sudah di-escape: tidak dobel.
        assert_eq!(escape_markdown("\\*x"), "\\*x");
        // Keanehan skip C++: flag bertahan melewati char biasa.
        assert_eq!(escape_markdown("\\a*"), "\\a*");
        assert_eq!(escape_markdown("biasa"), "biasa");
        assert_eq!(escape_markdown(""), "");
    }

    #[test]
    fn embed_builder_json() {
        let mut embed = embed_value(
            "Judul",
            "Isi",
            "",
            "",
            0x00E676,
            "kaki",
            "",
            "https://x/t.png",
            "",
        );
        assert_eq!(
            embed,
            json!({
                "title": "Judul",
                "description": "Isi",
                "color": 0x00E676,
                "footer": {"text": "kaki"},
                "thumbnail": {"url": "https://x/t.png"},
            })
        );
        // Field + batas 25.
        let obj = embed.as_object_mut().unwrap();
        obj.insert("fields".into(), json!([]));
        let fields = obj["fields"].as_array_mut().unwrap();
        for i in 0..25 {
            fields.push(json!({"name": format!("n{i}"), "value": "v", "inline": true}));
        }
        assert_eq!(embed["fields"].as_array().unwrap().len(), 25);
        // Embed kosong: hanya color.
        assert_eq!(
            embed_value("", "", "", "", 0, "", "", "", ""),
            json!({"color": 0})
        );
    }

    #[test]
    fn json_helper_path_dan_tipe() {
        let root: serde_json::Value =
            serde_json::from_str(r#"{"author":{"username":"farhan"},"embeds":[{"title":"t"}],"n":null,"big":123456789012345678,"f":1.5,"b":true,"arr":[1,2,3]}"#)
                .unwrap();
        assert_eq!(
            resolve_json_path(&root, "author.username").unwrap(),
            &json!("farhan")
        );
        assert_eq!(
            resolve_json_path(&root, "embeds.0.title").unwrap(),
            &json!("t")
        );
        assert_eq!(resolve_json_path(&root, "").unwrap(), &root);
        assert!(resolve_json_path(&root, "n").is_some()); // null tetap ada
        assert!(resolve_json_path(&root, "author.missing").is_none());
        assert!(resolve_json_path(&root, "arr.3").is_none());
        assert!(resolve_json_path(&root, "arr.x").is_none());
        assert!(resolve_json_path(&root, "author..username").is_none());
        assert!(resolve_json_path(&root, "author.username.deep").is_none());
        assert_eq!(
            resolve_json_path(&root, "arr")
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            3
        );
        // Parse native: kosong / rusak / oversize ditolak.
        assert!(parse_json_for_native("").is_none());
        assert!(parse_json_for_native("{rusak").is_none());
        assert!(parse_json_for_native("{}").is_some());
    }

    #[test]
    fn permissions_dan_cdn_dan_rest_path() {
        assert_eq!(parse_u64_dec("0"), Some(0));
        assert_eq!(parse_u64_dec("18446744073709551615"), Some(u64::MAX));
        assert_eq!(parse_u64_dec("18446744073709551616"), None);
        assert_eq!(parse_u64_dec(""), None);
        assert_eq!(join_u64(-1, 0), 0xFFFF_FFFF);
        assert_eq!(join_u64(0, 1), 1 << 32);

        assert_eq!(
            attachment_cdn_url("111", "222", "a b.png", "", "", "").unwrap(),
            "https://cdn.discordapp.com/attachments/111/222/a%20b.png"
        );
        assert_eq!(
            attachment_cdn_url("111", "222", "a.png", "ab", "cd", "ef").unwrap(),
            "https://cdn.discordapp.com/attachments/111/222/a.png?ex=ab&is=cd&hm=ef"
        );
        assert!(attachment_cdn_url("0", "222", "a.png", "", "", "").is_none());
        assert!(attachment_cdn_url("111", "222", "x/y.png", "", "", "").is_none());
        assert!(attachment_cdn_url("111", "222", "a.png", "ab", "", "").is_none());

        assert_eq!(
            validate_rest_path("/channels/1/messages").unwrap(),
            "/channels/1/messages"
        );
        assert_eq!(validate_rest_path("/api/v10/gateway").unwrap(), "/gateway");
        assert_eq!(validate_rest_path("/api/v10").unwrap(), "/");
        assert!(validate_rest_path("https://evil.example/x").is_none());
        assert!(validate_rest_path("//evil.example/x").is_none());
        assert!(validate_rest_path("/channels/../users").is_none());
        assert!(validate_rest_path("/channels/1 messages").is_none());
        assert_eq!(normalize_rest_method("get"), Some(Method::Get));
        assert_eq!(normalize_rest_method("FETCH"), None);
    }

    #[test]
    fn activity_validasi_dan_json() {
        let mut a = Activity::new();
        a.kind = 1;
        a.name = "stream".into();
        a.url = "https://twitch.tv/x".into();
        a.start_ts = 100;
        assert!(a.validate());
        assert_eq!(
            a.to_json(),
            json!({"name": "stream", "type": 1, "url": "https://twitch.tv/x",
                   "timestamps": {"start": 100000}})
        );
        // Url hanya untuk streaming.
        a.kind = 0;
        assert!(!a.validate());
        // Custom butuh state; nama kosong dinormalisasi di apply/parse.
        let mut c = Activity::new();
        c.kind = 4;
        assert!(c.validate()); // kosong total = clear
        c.state = "sibuk".into();
        assert!(c.validate());
        // Party harus berpasangan.
        let mut p = Activity::new();
        p.name = "game".into();
        p.party_current = 1;
        assert!(!p.validate());
        p.party_max = 4;
        assert!(p.validate());
        assert_eq!(p.to_json()["party"], json!({"size": [1, 4]}));
        // Presence JSON patch + penolakan key asing.
        let (status, activities) =
            parse_presence_json(r#"{"status":"idle","activities":[]}"#).unwrap();
        assert_eq!(status, Some("idle"));
        assert_eq!(activities, Some(json!([])));
        assert!(parse_presence_json(r#"{"status":"tidur"}"#).is_none());
        assert!(parse_presence_json(r#"{"asing":1}"#).is_none());
        assert!(parse_presence_json(r#"{"activities":[{"type":4,"state":"halo"}]}"#).is_some());
        let (_, activities) =
            parse_presence_json(r#"{"activities":[{"type":4,"state":"halo"}]}"#).unwrap();
        assert_eq!(
            activities.unwrap(),
            json!([{"name": "Custom Status", "type": 4, "state": "halo"}])
        );
    }

    #[test]
    fn lobby_metadata_dan_members() {
        assert_eq!(parse_lobby_metadata(""), Some(None));
        assert_eq!(
            parse_lobby_metadata("null"),
            Some(Some(serde_json::Value::Null))
        );
        assert!(parse_lobby_metadata(r#"{"k":"v"}"#).unwrap().is_some());
        assert!(parse_lobby_metadata(r#"{"k":1}"#).is_none());
        assert!(parse_lobby_metadata(r#"[]"#).is_none());
        assert!(parse_lobby_members(r#"[{"id":"123"}]"#, 1, false).is_some());
        assert!(parse_lobby_members(r#"[]"#, 1, false).is_none());
        assert!(parse_lobby_members(r#"[{"id":"123","remove_member":true}]"#, 1, false).is_none());
        assert!(parse_lobby_members(r#"[{"id":"123","remove_member":true}]"#, 1, true).is_some());
        assert!(parse_lobby_members(r#"[{"metadata":{}}]"#, 1, false).is_none());
        assert!(validate_bearer("abc.DEF-123_~+/="));
        assert!(!validate_bearer(""));
        assert!(!validate_bearer("ada spasi"));
        assert!(validate_idle_timeout(-1));
        assert!(!validate_idle_timeout(4));
    }
}
