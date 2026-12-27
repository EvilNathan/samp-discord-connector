//! Native domain channel (82) + message (53) = 135 native `DCC_` dari
//! QA-LEDGER.md, signature persis `.inc` discord-connector 0.3.9,
//! perilaku meniru C++ samp-discord-api Farhan (`natives.cpp`,
//! `natives_channel.cpp`, `natives_message.cpp`, `natives_guild.cpp`,
//! `natives_member.cpp`, `natives_emoji.cpp`, `Channel.cpp`,
//! `Message.cpp`, `Bot.cpp`).
//!
//! Token signature ABI: `i` cell, `s` string masuk, `S` string keluar
//! (+ukuran, satu argumen logis), `a` array masuk (+ukuran), `r`
//! reference, `v` variadic. Argumen default `.inc` selalu dikirim Pawn,
//! jadi signature memuat semua parameter.
//!
//! Kontrak callback:
//! - Native fase-2 (`bool:` + `callback/format/...`): callback Pawn
//!   `(status, body, extra...)` lewat [`crate::ctx::rest_async`] /
//!   `rest_async_opts` (audit reason) / `rest_multipart_async`
//!   (attachment). Argumen invalid = return 0 sinkron, tanpa callback;
//!   kegagalan HTTP/lokal tetap callback dengan status apa adanya
//!   (0 = lokal/jaringan, semantik C++).
//! - Native legacy (`DCC_SendChannelMessage`, `DCC_SendChannelMessageEx`,
//!   `DCC_SendChannelEmbedMessage`, `DCC_CacheChannelMessage`,
//!   `DCC_CreateGuildChannel`, `DCC_CreatePrivateChannel`): callback
//!   Pawn hanya menerima argumen format (tanpa status/body) dan
//!   `DCC_GetCreatedMessage()`/`DCC_GetCreatedGuildChannel()`/
//!   `DCC_GetCreatedPrivateChannel()` terisi selama callback, persis
//!   C++. Itu sebabnya enam native ini memakai jalur async lokal di
//!   file ini, bukan `rest_async` yang selalu menaruh `(status, body)`
//!   di depan.
//! - Format callback `s`/`a` ditolak (ABI variadic hanya cell; lihat
//!   [`crate::ctx::callback_extra`]). `d`/`i`/`b`/`f` jalan persis C++.
//!
//! Penyimpangan / batas yang disengaja:
//! - Slot `DCC_GetCreated*` adalah statis proses (di-set `on_done`
//!   sebelum callback, di-restore sesudah callback legacy). Untuk
//!   native fase-2 slot tetap terbaca sesudah callback (C++
//!   men-scope-nya hanya selama callback); tidak ada hook
//!   sesudah-callback di `rest_async`.
//! - Message hasil kirim legacy tidak dihapus dari cache sesudah
//!   callback bila non-persistent (C++ menghapusnya); entri tetap
//!   ter-cache sampai evict FIFO / `DCC_DeleteInternalMessage`.
//! - `DCC_RequestChannelInfo` (gateway op 43) mengirim langsung
//!   lewat `crate::transport::send_gateway_payload` (return 1 bila
//!   terantre ke transport, 0 bila invalid / gateway belum jalan);
//!   antrean statis lama dikuras + dikirim lebih dulu pada panggilan
//!   berikutnya, yang gagal terkirim tetap terantre.
//! - `DCC_ListJoinedPrivateArchivedThreads` memakai path Discord
//!   yang benar `GET /users/@me/channels/{id}/threads/archived/private`;
//!   C++ membangun `/channels/{id}/users/@me/threads/archived/private`
//!   yang selalu 404.
//! - `DCC_CreateChannelInvite` tidak mengirim `target_application_id`
//!   kosong saat `target_type` bukan embedded-application (C++
//!   mengirim string kosong itu).
//! - Embed/action-row dibaca dari konvensi builder ctx:
//!   `builder_get(&inner.embeds, handle)` /
//!   `builder_get(&inner.components, row)` berisi objek JSON siap
//!   kirim (action row `{"type":1,"components":[...]}`). Slice
//!   interaction yang menulis builder wajib memakai konvensi yang sama.

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;

use samp_plugin_sdk::{ForwardTarget, Host, NativeCall, Value};
use serde_json::{json, Map, Value as Json};

use crate::cache::Cache;
use crate::ctx::{
    builder_delete, builder_get, callback_extra, lock, reg, rest_async, rest_async_opts,
    rest_multipart_async, snowflake_ok, write_str, Inner, Shared,
};
use crate::rest::{Method, MultipartPart, RequestOptions, RestResponse};

/// 135 native channel (82) + message (53): (nama, signature ABI).
/// Urutan mengikuti QA-LEDGER.md; test di bawah membuktikan daftar ini
/// persis sama dengan ledger (nama + hitungan per domain).
pub const NATIVES: &[(&str, &str)] = &[
    // channel (82)
    ("DCC_FindChannelByName", "s"),
    ("DCC_FindChannelById", "s"),
    ("DCC_GetChannelId", "iS"),
    ("DCC_GetChannelType", "ir"),
    ("DCC_GetChannelGuild", "ir"),
    ("DCC_GetChannelName", "iS"),
    ("DCC_GetChannelTopic", "iS"),
    ("DCC_GetChannelPosition", "ir"),
    ("DCC_IsChannelNsfw", "ir"),
    ("DCC_GetChannelParentCategory", "ir"),
    ("DCC_SetChannelName", "is"),
    ("DCC_SetChannelTopic", "is"),
    ("DCC_SetChannelPosition", "ii"),
    ("DCC_SetChannelNsfw", "ii"),
    ("DCC_SetChannelParentCategory", "ii"),
    ("DCC_DeleteChannel", "i"),
    ("DCC_GetGuildChannel", "iir"),
    ("DCC_GetGuildChannelCount", "ir"),
    ("DCC_CreateGuildChannel", "isissv"),
    ("DCC_GetCreatedGuildChannel", ""),
    ("DCC_CreatePrivateChannel", "issv"),
    ("DCC_GetCreatedPrivateChannel", ""),
    ("DCC_FetchGuildChannels", "sssv"),
    ("DCC_FetchGuildActiveThreads", "sssv"),
    ("DCC_FetchChannel", "sssv"),
    ("DCC_ModifyChannel", "issiisiiiisssv"),
    ("DCC_ModifyThread", "isiiiiissssv"),
    ("DCC_ModifyForumChannel", "iiiiissssssv"),
    ("DCC_DeleteChannelEx", "isssv"),
    ("DCC_PutChannelPermissionOverwrite", "isisssssv"),
    ("DCC_DeleteChannelPermissionOverwrite", "issssv"),
    ("DCC_GetChannelInvites", "issv"),
    ("DCC_CreateChannelInvite", "iiiiiisssssv"),
    ("DCC_FollowAnnouncementChannel", "iissv"),
    ("DCC_TriggerChannelTyping", "issv"),
    ("DCC_AddGroupDmRecipient", "isssssv"),
    ("DCC_RemoveGroupDmRecipient", "isssv"),
    ("DCC_ModifyGuildChannelPositions", "issssv"),
    ("DCC_SetVoiceChannelStatus", "isssv"),
    ("DCC_CreateThreadFromMessage", "issiisssv"),
    ("DCC_CreateThread", "isiiiisssv"),
    ("DCC_CreateForumThread", "isssiisssv"),
    ("DCC_JoinThread", "issv"),
    ("DCC_LeaveThread", "issv"),
    ("DCC_AddThreadMember", "isssv"),
    ("DCC_RemoveThreadMember", "isssv"),
    ("DCC_GetThreadMember", "isissv"),
    ("DCC_ListThreadMembers", "iisissv"),
    ("DCC_ListPublicArchivedThreads", "isissv"),
    ("DCC_ListPrivateArchivedThreads", "isissv"),
    ("DCC_ListJoinedPrivateArchivedThreads", "isissv"),
    ("DCC_ListActiveGuildThreads", "issv"),
    ("DCC_CreateStageInstance", "isiissssv"),
    ("DCC_GetStageInstance", "issv"),
    ("DCC_ModifyStageInstance", "isisssv"),
    ("DCC_DeleteStageInstance", "isssv"),
    ("DCC_GetCreatedChannel", ""),
    ("DCC_GetChannelBitrate", "ir"),
    ("DCC_GetChannelUserLimit", "ir"),
    ("DCC_GetChannelRateLimitPerUser", "ir"),
    ("DCC_GetChannelFlags", "ir"),
    ("DCC_IsChannelArchived", "ir"),
    ("DCC_IsChannelLocked", "ir"),
    ("DCC_GetChannelOwnerId", "iS"),
    ("DCC_GetChannelParentId", "iS"),
    ("DCC_GetStageInstanceTopic", "iS"),
    ("DCC_GetStageInstancePrivacyLevel", "ir"),
    ("DCC_CreateDMChannel", "sssv"),
    ("DCC_CreateGroupDMChannel", "ssssv"),
    ("DCC_AddGroupDMRecipient", "ssssssv"),
    ("DCC_RemoveGroupDMRecipient", "ssssv"),
    ("DCC_RequestChannelInfo", "ss"),
    ("DCC_CreateGuildChannelEx", "sssssv"),
    ("DCC_ModifyChannelEx", "sssssv"),
    ("DCC_FetchChannelMemberPermissions", "ssssv"),
    ("DCC_FetchChannelRolePermissions", "ssssv"),
    ("DCC_GetCachedVoiceServerEndpoint", "sS"),
    ("DCC_GetCachedVoiceChannelStatus", "sS"),
    ("DCC_GetCachedVoiceChannelStartTime", "sS"),
    ("DCC_GetCachedVoiceChannelId", "ssS"),
    ("DCC_GetCachedVoiceStateFlags", "ssr"),
    ("DCC_GetCachedVoiceRequestToSpeak", "ssS"),
    // message (53)
    ("DCC_SendChannelMessage", "isssv"),
    ("DCC_SendChannelMessageEx", "isiassv"),
    ("DCC_GetMessageId", "iS"),
    ("DCC_GetMessageChannel", "ir"),
    ("DCC_GetMessageAuthor", "ir"),
    ("DCC_GetMessageContent", "iS"),
    ("DCC_IsMessageTts", "ir"),
    ("DCC_IsMessageMentioningEveryone", "ir"),
    ("DCC_GetMessageUserMentionCount", "ir"),
    ("DCC_GetMessageUserMention", "iir"),
    ("DCC_GetMessageRoleMentionCount", "ir"),
    ("DCC_GetMessageRoleMention", "iir"),
    ("DCC_DeleteMessage", "i"),
    ("DCC_GetCreatedMessage", ""),
    ("DCC_DeleteInternalMessage", "i"),
    ("DCC_EditMessage", "isi"),
    ("DCC_SetMessagePersistent", "ii"),
    ("DCC_CacheChannelMessage", "ssssv"),
    ("DCC_SendChannelEmbedMessage", "iisssv"),
    ("DCC_CreateReaction", "ii"),
    ("DCC_DeleteMessageReaction", "ii"),
    ("DCC_FetchMessage", "ssssv"),
    ("DCC_FetchChannelMessages", "sisssssv"),
    ("DCC_SendMessageEx", "sssissiissv"),
    ("DCC_SendMessageWithAttachment", "ssssssssissv"),
    ("DCC_CreatePollMessage", "ssssiiissv"),
    ("DCC_EditMessageById", "sssississv"),
    ("DCC_DeleteMessageById", "sssssv"),
    ("DCC_BulkDeleteMessages", "sssssv"),
    ("DCC_CrosspostMessage", "ssssv"),
    ("DCC_PinMessage", "sssssv"),
    ("DCC_UnpinMessage", "sssssv"),
    ("DCC_FetchChannelPins", "ssissv"),
    ("DCC_AddMessageReaction", "sssssv"),
    ("DCC_RemoveOwnMessageReaction", "sssssv"),
    ("DCC_RemoveUserMessageReaction", "sssssssv"),
    ("DCC_RemoveMessageEmojiReactions", "ssssssv"),
    ("DCC_RemoveAllMessageReactions", "sssssv"),
    ("DCC_FetchMessageReactions", "sssisissv"),
    ("DCC_FetchPollAnswerVoters", "ssisissv"),
    ("DCC_EndPoll", "ssssv"),
    ("DCC_GetMessageType", "ir"),
    ("DCC_IsMessagePinned", "ir"),
    ("DCC_GetMessageTimestamp", "iS"),
    ("DCC_GetMessageEditedTimestamp", "iS"),
    ("DCC_GetMessageFlags", "ir"),
    ("DCC_GetMessageAttachmentCount", "ir"),
    ("DCC_GetMessageEmbedCount", "ir"),
    ("DCC_HasMessagePoll", "ir"),
    ("DCC_SearchGuildMessages", "ssssiissv"),
    ("DCC_SendMessageFull", "sssssv"),
    ("DCC_EditMessageFull", "sssssv"),
    ("DCC_SearchGuildMessagesEx", "ssssv"),
];

// ---------------------------------------------------------------------------
// Slot created + antrean gateway
// ---------------------------------------------------------------------------

/// `ChannelManager::m_CreatedGuildChannelId` C++ (juga dibaca
/// `DCC_GetCreatedChannel`).
static CREATED_CHANNEL: AtomicI32 = AtomicI32::new(0);
/// `ThisBot::m_CreatedChannelId` C++ (private/DM channel).
static CREATED_PRIVATE_CHANNEL: AtomicI32 = AtomicI32::new(0);
/// `MessageManager::m_CreatedMessageId` C++.
static CREATED_MESSAGE: AtomicI32 = AtomicI32::new(0);

/// Sisa antrean `DCC_RequestChannelInfo` lama (op 43) yang belum
/// terkirim karena gateway belum jalan saat dikuras.
static PENDING_CHANNEL_INFO: Mutex<Vec<(String, Vec<String>)>> = Mutex::new(Vec::new());

/// Ambil semua request `DCC_RequestChannelInfo` yang terantre:
/// `(guild_id, fields)` dengan fields subset `status` /
/// `voice_start_time` (kosong di Pawn = keduanya, sudah dinormalisasi).
pub fn take_pending_channel_info_requests() -> Vec<(String, Vec<String>)> {
    let mut queue = PENDING_CHANNEL_INFO
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut *queue)
}

/// Payload op 43 persis gateway.rs / C++ `RequestChannelInfo`.
fn channel_info_payload(guild_id: &str, fields: &[String]) -> Json {
    json!({ "op": 43, "d": { "guild_id": guild_id, "fields": fields } })
}

/// Kuras antrean lama (kirim per entri; yang gagal tetap terantre
/// di depan) lalu kirim request saat ini. Return = hasil kirim
/// request saat ini: 1 terantre ke transport, 0 gateway belum jalan.
fn send_channel_info(state: &Shared, guild_id: &str, fields: Vec<String>) -> i32 {
    let pending = take_pending_channel_info_requests();
    if !pending.is_empty() {
        let mut unsent: Vec<(String, Vec<String>)> = Vec::new();
        for (pending_guild, pending_fields) in pending {
            if !crate::transport::send_gateway_payload(
                state,
                channel_info_payload(&pending_guild, &pending_fields),
            ) {
                unsent.push((pending_guild, pending_fields));
            }
        }
        if !unsent.is_empty() {
            let mut queue = PENDING_CHANNEL_INFO
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            unsent.append(&mut queue);
            *queue = unsent;
        }
    }
    crate::transport::send_gateway_payload(state, channel_info_payload(guild_id, &fields)) as i32
}

// ---------------------------------------------------------------------------
// Validasi murni (paritas helper C++ natives_channel/natives_message)
// ---------------------------------------------------------------------------

fn has_control_chars(s: &str) -> bool {
    s.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f)
}

/// Audit reason: maks 512 char tanpa kontrol (`kMaxAuditReasonLength`).
fn audit_ok(s: &str) -> bool {
    s.len() <= 512 && !has_control_chars(s)
}

/// Tri-state Pawn: -1 abaikan, 0 false, 1 true.
fn tri_ok(v: i32) -> bool {
    matches!(v, -1 | 0 | 1)
}

/// -1 abaikan; selain itu harus dalam `min..=max`.
fn range_or_unchanged(v: i32, min: i32, max: i32) -> bool {
    v == -1 || (min..=max).contains(&v)
}

fn archive_ok(v: i32) -> bool {
    matches!(v, -1 | 60 | 1440 | 4320 | 10080)
}

fn is_thread_kind(kind: i32) -> bool {
    matches!(kind, 10 | 11 | 12)
}

/// Teks Discord dibatasi codepoint, bukan byte (`ValidateText` C++).
fn text_ok(s: &str, max_codepoints: usize, allow_empty: bool) -> bool {
    let count = s.chars().count();
    (allow_empty || count > 0) && count <= max_codepoints
}

/// Permission bitfield desimal; "" berarti "0" (`ValidPermissionString`).
fn permission_string(s: &str) -> Option<String> {
    if s.is_empty() {
        return Some("0".to_string());
    }
    if s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u64>().is_ok() {
        Some(s.to_string())
    } else {
        None
    }
}

/// CSV snowflake forum `applied_tags`: "" = tidak berubah (`None`),
/// "0" = kosongkan (`Some(vec![])`), selain itu daftar maks 5 unik.
fn parse_tag_list(csv: &str) -> Option<Option<Vec<String>>> {
    if csv.is_empty() {
        return Some(None);
    }
    if csv == "0" {
        return Some(Some(Vec::new()));
    }
    let mut tags: Vec<String> = Vec::new();
    for item in csv.split(',') {
        if !snowflake_ok(item) || tags.iter().any(|t| t == item) {
            return None;
        }
        tags.push(item.to_string());
    }
    if tags.len() > 5 {
        return None;
    }
    Some(Some(tags))
}

/// CSV snowflake umum (`ParseSnowflakeCsv`): spasi diabaikan,
/// duplikat dibuang, jumlah akhir harus `min..=max`.
fn parse_snowflake_csv(csv: &str, min: usize, max: usize) -> Option<Vec<String>> {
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

/// `allowed_mentions` JSON ketat (`ParseAllowedMentions` C++):
/// "" = omit (`Some(None)`).
fn parse_allowed_mentions(text: &str) -> Option<Option<Json>> {
    if text.is_empty() {
        return Some(None);
    }
    if text.len() > 8192 {
        return None;
    }
    let parsed: Json = serde_json::from_str(text).ok()?;
    let obj = parsed.as_object()?;
    for (key, value) in obj {
        match key.as_str() {
            "parse" => {
                let arr = value.as_array()?;
                if arr.len() > 3
                    || !arr
                        .iter()
                        .all(|e| matches!(e.as_str(), Some("roles" | "users" | "everyone")))
                {
                    return None;
                }
            }
            "roles" | "users" => {
                let arr = value.as_array()?;
                if arr.len() > 100 || !arr.iter().all(|e| e.as_str().is_some_and(snowflake_ok)) {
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

fn url_encode(s: &str, keep: impl Fn(u8) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || keep(b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `utils::UrlEncodePathSegment`: semua non-unreserved di-encode,
/// termasuk `:` pemisah emoji custom.
fn url_encode_segment(s: &str) -> String {
    url_encode(s, |b| matches!(b, b'-' | b'_' | b'.' | b'~'))
}

/// `utils::UrlEncodeQueryValue`.
fn url_encode_query(s: &str) -> String {
    url_encode(s, |b| matches!(b, b'-' | b'_' | b'.' | b'~'))
}

/// Emoji argumen -> segmen path (`NormalizeEmoji` C++): unicode,
/// `name:id`, atau mention `<:name:id>` / `<a:name:id>`.
fn normalize_emoji(emoji: &str) -> Option<String> {
    let mut value = emoji;
    if value.len() >= 2 && value.starts_with('<') && value.ends_with('>') {
        value = &value[1..value.len() - 1];
        value = value.strip_prefix('a').unwrap_or(value);
        value = value.strip_prefix(':').unwrap_or(value);
    }
    if let Some((name, id)) = value.split_once(':') {
        let name_ok = (2..=32).contains(&name.len())
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !name_ok || !snowflake_ok(id) {
            return None;
        }
        return Some(url_encode_segment(&format!("{name}:{id}")));
    }
    if value.is_empty()
        || value.len() > 64
        || has_control_chars(value)
        || value.contains(['/', '?', '#', '\\'])
    {
        return None;
    }
    Some(url_encode_segment(value))
}

/// Query list thread (`BuildListQuery` C++).
fn list_query(with_member: Option<bool>, before: &str, after: &str, limit: i32) -> String {
    let mut pairs: Vec<String> = Vec::new();
    if with_member == Some(true) {
        pairs.push("with_member=true".to_string());
    }
    if !before.is_empty() {
        pairs.push(format!("before={}", url_encode_query(before)));
    }
    if !after.is_empty() {
        pairs.push(format!("after={}", url_encode_query(after)));
    }
    if limit != -1 {
        pairs.push(format!("limit={limit}"));
    }
    if pairs.is_empty() {
        String::new()
    } else {
        format!("?{}", pairs.join("&"))
    }
}

fn list_limit_ok(limit: i32) -> bool {
    limit == -1 || (1..=100).contains(&limit)
}

/// `before` archived-thread: ISO8601 longgar, hanya jaga URL-safe.
fn iso8601_loose_ok(s: &str) -> bool {
    s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, 'T' | 'Z' | ':' | '-' | '.' | '+'))
}

/// Access token OAuth2 group DM: 1..=512 tanpa spasi/kontrol.
fn access_token_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && !has_control_chars(s) && !s.contains(' ')
}

// ---------------------------------------------------------------------------
// Payload builder murni (JSON Discord v10, diuji inline)
// ---------------------------------------------------------------------------

/// Body `PATCH /channels/{id}` dari `DCC_ModifyChannel`; `None` bila
/// argumen invalid atau tidak ada yang diubah.
#[allow(clippy::too_many_arguments)]
fn build_modify_channel(
    name: &str,
    topic: &str,
    nsfw: i32,
    rate_limit: i32,
    parent_id: &str,
    position: i32,
    bitrate: i32,
    user_limit: i32,
    flags: i32,
) -> Option<Json> {
    if !(name.is_empty() || (1..=100).contains(&name.len()))
        || topic.len() > 4096
        || !tri_ok(nsfw)
        || !range_or_unchanged(rate_limit, 0, 21600)
        || !range_or_unchanged(position, 0, 10000)
        || !range_or_unchanged(bitrate, 8000, 384000)
        || !range_or_unchanged(user_limit, 0, 99)
        || !(flags == -1 || flags >= 0)
        || (!parent_id.is_empty() && parent_id != "0" && !snowflake_ok(parent_id))
    {
        return None;
    }
    let mut body = Map::new();
    if !name.is_empty() {
        body.insert("name".into(), json!(name));
    }
    if !topic.is_empty() {
        body.insert("topic".into(), json!(topic));
    }
    if nsfw != -1 {
        body.insert("nsfw".into(), json!(nsfw != 0));
    }
    if rate_limit != -1 {
        body.insert("rate_limit_per_user".into(), json!(rate_limit));
    }
    if !parent_id.is_empty() {
        body.insert(
            "parent_id".into(),
            if parent_id == "0" {
                Json::Null
            } else {
                json!(parent_id)
            },
        );
    }
    if position != -1 {
        body.insert("position".into(), json!(position));
    }
    if bitrate != -1 {
        body.insert("bitrate".into(), json!(bitrate));
    }
    if user_limit != -1 {
        body.insert("user_limit".into(), json!(user_limit));
    }
    if flags != -1 {
        body.insert("flags".into(), json!(flags));
    }
    if body.is_empty() {
        return None;
    }
    Some(Json::Object(body))
}

/// Body kirim message bersama `DCC_SendMessageEx` /
/// `DCC_SendMessageWithAttachment` (`BuildSendPayload` C++).
fn build_send_payload(
    channel_id: &str,
    content: &str,
    reply_message_id: &str,
    fail_if_reply_missing: bool,
    allowed_mentions: &Option<Json>,
    sticker_ids: &[String],
    flags: i32,
    tts: bool,
) -> Json {
    let mut payload = Map::new();
    if !content.is_empty() {
        payload.insert("content".into(), json!(content));
    }
    if tts {
        payload.insert("tts".into(), json!(true));
    }
    if flags != 0 {
        payload.insert("flags".into(), json!(flags));
    }
    if !reply_message_id.is_empty() {
        payload.insert(
            "message_reference".into(),
            json!({
                "message_id": reply_message_id,
                "channel_id": channel_id,
                "fail_if_not_exists": fail_if_reply_missing,
            }),
        );
    }
    if let Some(mentions) = allowed_mentions {
        payload.insert("allowed_mentions".into(), mentions.clone());
    }
    if !sticker_ids.is_empty() {
        payload.insert("sticker_ids".into(), json!(sticker_ids));
    }
    Json::Object(payload)
}

/// Validasi bersama kirim message (`ValidateSendCommon` C++):
/// flags hanya SUPPRESS_EMBEDS (4) / SUPPRESS_NOTIFICATIONS (4096).
#[allow(clippy::too_many_arguments)]
fn validate_send_common(
    content: &str,
    reply_message_id: &str,
    allowed_mentions_json: &str,
    sticker_ids_csv: &str,
    flags: i32,
    attachment_present: bool,
) -> Option<(Option<Json>, Vec<String>)> {
    if !text_ok(content, 2000, true)
        || !(reply_message_id.is_empty() || snowflake_ok(reply_message_id))
        || flags < 0
        || flags & !((1 << 2) | (1 << 12)) != 0
    {
        return None;
    }
    let allowed_mentions = parse_allowed_mentions(allowed_mentions_json)?;
    let sticker_ids = parse_snowflake_csv(sticker_ids_csv, 0, 3)?;
    if content.is_empty() && sticker_ids.is_empty() && !attachment_present {
        return None;
    }
    Some((allowed_mentions, sticker_ids))
}

/// Body `PATCH /guilds/{id}/channels` dari CSV
/// `channel_id:position[:parent_id[:lock_permissions]]` per entri.
fn build_positions(positions: &str) -> Option<Json> {
    if positions.is_empty() || positions.len() > 32768 {
        return None;
    }
    let mut body = Vec::new();
    for entry in positions.split(',') {
        let fields: Vec<&str> = entry.split(':').collect();
        if !(2..=4).contains(&fields.len()) || !snowflake_ok(fields[0]) {
            return None;
        }
        let position: u64 = fields[1].parse().ok()?;
        if position > 10000 {
            return None;
        }
        let mut item = Map::new();
        item.insert("id".into(), json!(fields[0]));
        item.insert("position".into(), json!(position));
        if fields.len() >= 3 {
            if fields[2] == "0" {
                item.insert("parent_id".into(), Json::Null);
            } else if snowflake_ok(fields[2]) {
                item.insert("parent_id".into(), json!(fields[2]));
            } else {
                return None;
            }
        }
        if fields.len() >= 4 {
            if fields[3] != "0" && fields[3] != "1" {
                return None;
            }
            item.insert("lock_permissions".into(), json!(fields[3] == "1"));
        }
        body.push(Json::Object(item));
    }
    if body.is_empty() || body.len() > 500 {
        return None;
    }
    Some(Json::Array(body))
}

/// Objek JSON dari string options: non-kosong, maks 256 KiB
/// (`ParseChannelOptions` / `ParseFullOptions` C++).
fn parse_options_object(text: &str, allow_empty_text: bool) -> Option<Map<String, Json>> {
    if text.is_empty() {
        return if allow_empty_text {
            Some(Map::new())
        } else {
            None
        };
    }
    if text.len() > 256 * 1024 {
        return None;
    }
    let parsed: Json = serde_json::from_str(text).ok()?;
    let obj = parsed.as_object()?.clone();
    if obj.is_empty() && !allow_empty_text {
        return None;
    }
    Some(obj)
}

fn keys_allowed(obj: &Map<String, Json>, allowed: &[&str]) -> bool {
    obj.keys().all(|k| allowed.contains(&k.as_str()))
}

fn json_int_in(value: &Json, min: i64, max: i64) -> bool {
    value.as_i64().is_some_and(|v| (min..=max).contains(&v))
        || value.as_u64().is_some_and(|v| v <= max as u64 && min <= 0)
}

fn json_int_one_of(value: &Json, allowed: &[i64], nullable: bool) -> bool {
    if nullable && value.is_null() {
        return true;
    }
    value.as_i64().is_some_and(|v| allowed.contains(&v))
        || value
            .as_u64()
            .is_some_and(|v| allowed.contains(&(v as i64)))
}

/// Cek satu field options channel (`CheckChannelField` C++).
/// `kind`: string/nullable_string/snowflake/nullable_snowflake/bool/
/// int/nullable_int dengan batas panjang/nilai min..=max.
fn channel_field_ok(obj: &Map<String, Json>, key: &str, kind: &str, min: i64, max: i64) -> bool {
    let Some(value) = obj.get(key) else {
        return true;
    };
    match kind {
        "string" => value.as_str().is_some_and(|s| {
            (min as usize..=max as usize).contains(&s.len()) && !has_control_chars(s)
        }),
        "nullable_string" => {
            value.is_null() || value.as_str().is_some_and(|s| s.len() <= max as usize)
        }
        "snowflake" => value.as_str().is_some_and(snowflake_ok),
        "nullable_snowflake" => value.is_null() || value.as_str().is_some_and(snowflake_ok),
        "bool" => value.is_boolean(),
        "int" => json_int_in(value, min, max),
        "nullable_int" => value.is_null() || json_int_in(value, min, max),
        _ => false,
    }
}

/// Validasi `options_json` create/modify channel
/// (`ValidateChannelOptions` C++, termasuk permission_overwrites,
/// available_tags, default_reaction_emoji).
fn validate_channel_options(obj: &Map<String, Json>, create: bool) -> bool {
    let mut allowed: Vec<&str> = vec![
        "name",
        "type",
        "topic",
        "bitrate",
        "user_limit",
        "rate_limit_per_user",
        "position",
        "permission_overwrites",
        "parent_id",
        "nsfw",
        "rtc_region",
        "video_quality_mode",
        "default_auto_archive_duration",
        "default_reaction_emoji",
        "available_tags",
        "default_sort_order",
        "default_forum_layout",
        "default_thread_rate_limit_per_user",
        "default_tag_setting",
        "flags",
    ];
    if !create {
        allowed.extend([
            "archived",
            "locked",
            "invitable",
            "auto_archive_duration",
            "applied_tags",
        ]);
    }
    if !keys_allowed(obj, &allowed) {
        return false;
    }
    if create && !obj.contains_key("name") {
        return false;
    }
    if !channel_field_ok(obj, "name", "string", 1, 100)
        || !channel_field_ok(obj, "topic", "nullable_string", 0, 4096)
        || !channel_field_ok(obj, "bitrate", "nullable_int", 8000, 384000)
        || !channel_field_ok(obj, "user_limit", "nullable_int", 0, 10000)
        || !channel_field_ok(obj, "rate_limit_per_user", "int", 0, 21600)
        || !channel_field_ok(obj, "position", "int", 0, 10000)
        || !channel_field_ok(obj, "parent_id", "nullable_snowflake", 0, 0)
        || !channel_field_ok(obj, "nsfw", "bool", 0, 0)
        || !channel_field_ok(obj, "flags", "int", 0, 1 << 30)
        || !channel_field_ok(obj, "default_thread_rate_limit_per_user", "int", 0, 21600)
        || !channel_field_ok(obj, "rtc_region", "nullable_string", 0, 64)
    {
        return false;
    }
    if let Some(region) = obj.get("rtc_region").and_then(Json::as_str) {
        if region.is_empty()
            || !region
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return false;
        }
    }
    let type_ok = match obj.get("type") {
        None => true,
        Some(v) if create => json_int_one_of(v, &[0, 2, 4, 5, 13, 14, 15, 16], false),
        Some(v) => json_int_one_of(v, &[0, 5], false),
    };
    if !type_ok {
        return false;
    }
    for (key, values, nullable) in [
        ("video_quality_mode", &[1, 2][..], true),
        (
            "default_auto_archive_duration",
            &[60, 1440, 4320, 10080][..],
            true,
        ),
        ("default_sort_order", &[0, 1][..], true),
        ("default_forum_layout", &[0, 1, 2][..], false),
        ("default_tag_setting", &[0, 1][..], false),
    ] {
        if let Some(v) = obj.get(key) {
            if !json_int_one_of(v, values, nullable) {
                return false;
            }
        }
    }
    // permission_overwrites
    if let Some(overwrites) = obj.get("permission_overwrites") {
        if !overwrites.is_null() {
            let Some(arr) = overwrites.as_array() else {
                return false;
            };
            if arr.len() > 500 {
                return false;
            }
            for entry in arr {
                let Some(entry) = entry.as_object() else {
                    return false;
                };
                if !keys_allowed(entry, &["id", "type", "allow", "deny"])
                    || !entry.contains_key("id")
                    || !entry.contains_key("type")
                    || !channel_field_ok(entry, "id", "snowflake", 0, 0)
                    || !json_int_one_of(&entry["type"], &[0, 1], false)
                {
                    return false;
                }
                for key in ["allow", "deny"] {
                    if let Some(v) = entry.get(key) {
                        if v.as_str().and_then(permission_string).is_none() {
                            return false;
                        }
                    }
                }
            }
        }
    }
    // available_tags
    if let Some(tags) = obj.get("available_tags") {
        let Some(arr) = tags.as_array() else {
            return false;
        };
        if arr.len() > 20 {
            return false;
        }
        for entry in arr {
            let Some(entry) = entry.as_object() else {
                return false;
            };
            if !keys_allowed(entry, &["name", "moderated", "emoji_id", "emoji_name"])
                || !entry.contains_key("name")
                || !channel_field_ok(entry, "name", "string", 1, 20)
                || !channel_field_ok(entry, "moderated", "bool", 0, 0)
                || !channel_field_ok(entry, "emoji_id", "nullable_snowflake", 0, 0)
                || !channel_field_ok(entry, "emoji_name", "nullable_string", 0, 32)
            {
                return false;
            }
            let has_id = entry.get("emoji_id").is_some_and(|v| !v.is_null());
            let has_name = entry.get("emoji_name").is_some_and(|v| !v.is_null());
            if has_id && has_name {
                return false;
            }
        }
    }
    // default_reaction_emoji
    if let Some(emoji) = obj.get("default_reaction_emoji") {
        if !emoji.is_null() {
            let Some(emoji) = emoji.as_object() else {
                return false;
            };
            if !keys_allowed(emoji, &["emoji_id", "emoji_name"])
                || !channel_field_ok(emoji, "emoji_id", "nullable_snowflake", 0, 0)
                || !channel_field_ok(emoji, "emoji_name", "nullable_string", 0, 32)
            {
                return false;
            }
            let has_id = emoji.get("emoji_id").is_some_and(|v| !v.is_null());
            let has_name = emoji.get("emoji_name").is_some_and(|v| !v.is_null());
            if has_id == has_name {
                return false;
            }
        }
    }
    if !create {
        if !channel_field_ok(obj, "archived", "bool", 0, 0)
            || !channel_field_ok(obj, "locked", "bool", 0, 0)
            || !channel_field_ok(obj, "invitable", "bool", 0, 0)
        {
            return false;
        }
        if let Some(v) = obj.get("auto_archive_duration") {
            if !json_int_one_of(v, &[60, 1440, 4320, 10080], false) {
                return false;
            }
        }
        if let Some(tags) = obj.get("applied_tags") {
            let Some(arr) = tags.as_array() else {
                return false;
            };
            if arr.len() > 5 || !arr.iter().all(|t| t.as_str().is_some_and(snowflake_ok)) {
                return false;
            }
        }
    }
    true
}

/// Array objek JSON maks `max` (`ValidateObjectArray` C++).
fn object_array_ok(value: &Json, max: usize) -> bool {
    value
        .as_array()
        .is_some_and(|arr| arr.len() <= max && arr.iter().all(Json::is_object))
}

/// Normalisasi daftar snowflake options: string tunggal jadi array
/// satu elemen (`NormaliseSnowflakeList` C++).
fn normalise_snowflake_list(value: &mut Json, max: usize) -> bool {
    if value.is_string() {
        *value = Json::Array(vec![value.clone()]);
    }
    value.as_array().is_some_and(|arr| {
        arr.len() <= max && arr.iter().all(|e| e.as_str().is_some_and(snowflake_ok))
    })
}

/// Satu attachment dari `options_json` Full (`AttachmentSpec` C++).
struct AttachmentSpec {
    file_path: String,
    filename: String,
    content_type: String,
    keep_id: String,
    metadata: Map<String, Json>,
}

fn valid_attachment_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.contains(['/', '\\', '"'])
        && !has_control_chars(name)
}

fn base_name(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

/// Parse `files` + `attachments` options Full (`ParseAttachmentSpecs`
/// C++). Mengembalikan (specs, attachments_present).
fn parse_attachment_specs(
    obj: &Map<String, Json>,
    allow_keep: bool,
) -> Option<(Vec<AttachmentSpec>, bool)> {
    let present = obj.contains_key("attachments") || obj.contains_key("files");
    if !present {
        return Some((Vec::new(), false));
    }
    let mut file_paths: Vec<String> = Vec::new();
    if let Some(files) = obj.get("files") {
        if let Some(csv) = files.as_str() {
            for entry in csv.split(',') {
                let entry = entry.trim_matches([' ', '\t']);
                if entry.is_empty() {
                    if csv.is_empty() {
                        continue;
                    }
                    return None;
                }
                file_paths.push(entry.to_string());
            }
        } else if let Some(arr) = files.as_array() {
            for entry in arr {
                let path = entry.as_str()?;
                if path.is_empty() {
                    return None;
                }
                file_paths.push(path.to_string());
            }
        } else {
            return None;
        }
    }
    let mut specs: Vec<AttachmentSpec> = Vec::new();
    if let Some(attachments) = obj.get("attachments") {
        if !object_array_ok(attachments, 10) {
            return None;
        }
        for entry in attachments.as_array().expect("dicek object_array_ok") {
            let entry = entry.as_object().expect("dicek object_array_ok");
            if !keys_allowed(
                entry,
                &[
                    "id",
                    "file_path",
                    "filename",
                    "content_type",
                    "description",
                    "title",
                    "duration_secs",
                    "waveform",
                    "flags",
                ],
            ) {
                return None;
            }
            let mut spec = AttachmentSpec {
                file_path: String::new(),
                filename: String::new(),
                content_type: String::new(),
                keep_id: String::new(),
                metadata: Map::new(),
            };
            if let Some(id) = entry.get("id") {
                if !allow_keep || !id.as_str().is_some_and(snowflake_ok) {
                    return None;
                }
                spec.keep_id = id.as_str().expect("dicek snowflake").to_string();
            }
            if let Some(path) = entry.get("file_path") {
                spec.file_path = path.as_str()?.to_string();
            }
            if !spec.keep_id.is_empty() && !spec.file_path.is_empty() {
                return None;
            }
            if let Some(name) = entry.get("filename") {
                spec.filename = name.as_str()?.to_string();
            }
            if let Some(ct) = entry.get("content_type") {
                spec.content_type = ct.as_str()?.to_string();
            }
            for key in ["description", "title", "waveform"] {
                if let Some(v) = entry.get(key) {
                    if !v.as_str().is_some_and(|s| s.len() <= 1024) {
                        return None;
                    }
                    spec.metadata.insert(key.into(), v.clone());
                }
            }
            if let Some(duration) = entry.get("duration_secs") {
                let secs = duration.as_f64()?;
                if !(secs > 0.0 && secs <= 3600.0) {
                    return None;
                }
                spec.metadata
                    .insert("duration_secs".into(), duration.clone());
            }
            if let Some(flags) = entry.get("flags") {
                if !json_int_in(flags, 0, 1 << 30) {
                    return None;
                }
                spec.metadata.insert("flags".into(), flags.clone());
            }
            specs.push(spec);
        }
    }
    if !file_paths.is_empty() {
        let placeholders: Vec<usize> = specs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.keep_id.is_empty() && s.file_path.is_empty())
            .map(|(i, _)| i)
            .collect();
        if specs.is_empty() {
            for path in file_paths {
                specs.push(AttachmentSpec {
                    file_path: path,
                    filename: String::new(),
                    content_type: String::new(),
                    keep_id: String::new(),
                    metadata: Map::new(),
                });
            }
        } else if placeholders.len() == file_paths.len() {
            for (slot, path) in placeholders.into_iter().zip(file_paths) {
                specs[slot].file_path = path;
            }
        } else {
            return None;
        }
    }
    if specs.len() > 10 {
        return None;
    }
    for spec in &mut specs {
        if !spec.keep_id.is_empty() {
            continue;
        }
        if spec.file_path.is_empty()
            || spec.file_path.len() > 1024
            || has_control_chars(&spec.file_path)
        {
            return None;
        }
        if spec.filename.is_empty() {
            spec.filename = base_name(&spec.file_path).to_string();
        }
        if !valid_attachment_filename(&spec.filename) {
            return None;
        }
        if spec.content_type.is_empty() {
            spec.content_type = "application/octet-stream".to_string();
        }
        if spec.content_type.len() > 128
            || spec.content_type.contains(['"', '\\'])
            || has_control_chars(&spec.content_type)
        {
            return None;
        }
    }
    Some((specs, present))
}

/// Metadata `attachments` payload Full (`AttachmentMetadata` C++):
/// upload baru dapat id indeks, keep mempertahankan snowflake.
fn attachment_metadata(specs: &[AttachmentSpec]) -> Json {
    let mut upload_index = 0;
    let mut out = Vec::new();
    for spec in specs {
        let mut entry = spec.metadata.clone();
        if spec.keep_id.is_empty() {
            entry.insert("id".into(), json!(upload_index));
            upload_index += 1;
        } else {
            entry.insert("id".into(), json!(spec.keep_id));
        }
        entry.insert("filename".into(), json!(spec.filename));
        out.push(Json::Object(entry));
    }
    Json::Array(out)
}

/// Baca file upload maks 25 MiB (`ReadUploadFile` C++).
fn read_upload_file(path: &str) -> Option<Vec<u8>> {
    let data = std::fs::read(path).ok()?;
    if data.len() > 25 * 1024 * 1024 {
        return None;
    }
    Some(data)
}

// ---------------------------------------------------------------------------
// Resolve handle + getter cache murni
// ---------------------------------------------------------------------------

/// Handle channel -> (snowflake, type, guild handle).
fn resolve_channel(state: &Shared, handle: i32) -> Option<(String, i32, i32)> {
    let inner = lock(state);
    inner
        .cache
        .channel(handle)
        .map(|c| (c.id.clone(), c.kind, c.guild))
}

fn resolve_guild(state: &Shared, handle: i32) -> Option<String> {
    lock(state).cache.guild(handle).map(|g| g.id.clone())
}

fn resolve_user(state: &Shared, handle: i32) -> Option<String> {
    lock(state).cache.user(handle).map(|u| u.id.clone())
}

/// Handle message -> (message snowflake, channel snowflake).
/// Channel snowflake diambil dari message; bila kosong (payload
/// parsial) resolve lewat handle channel ter-cache.
fn resolve_message(state: &Shared, handle: i32) -> Option<(String, String)> {
    let inner = lock(state);
    let message = inner.cache.message(handle)?;
    let channel_id = if !message.channel_id.is_empty() {
        message.channel_id.clone()
    } else {
        inner.cache.channel(message.channel)?.id.clone()
    };
    Some((message.id.clone(), channel_id))
}

/// Getter string channel dari cache; `None` = handle invalid
/// (native return 0, dest tidak disentuh, persis C++).
fn channel_string(cache: &Cache, handle: i32, field: &str) -> Option<String> {
    let channel = cache.channel(handle)?;
    Some(match field {
        "id" => channel.id.clone(),
        "name" => channel.name.clone(),
        "topic" => channel.topic.clone(),
        "owner_id" => channel.owner_id.clone(),
        "parent_id" => channel.parent_id.clone(),
        "stage_topic" => channel.stage_topic.clone(),
        _ => return None,
    })
}

fn channel_int(cache: &Cache, handle: i32, field: &str) -> Option<i32> {
    let channel = cache.channel(handle)?;
    Some(match field {
        "type" => channel.kind,
        "guild" => channel.guild,
        "position" => channel.position,
        "nsfw" => channel.nsfw as i32,
        "parent" => cache.channel_parent(handle),
        "bitrate" => channel.bitrate,
        "user_limit" => channel.user_limit,
        "rate_limit" => channel.rate_limit_per_user,
        "flags" => channel.flags,
        "archived" => channel.archived as i32,
        "locked" => channel.locked as i32,
        "stage_privacy" => channel.stage_privacy_level,
        _ => return None,
    })
}

fn message_string(cache: &Cache, handle: i32, field: &str) -> Option<String> {
    let message = cache.message(handle)?;
    Some(match field {
        "id" => message.id.clone(),
        "content" => message.content.clone(),
        "timestamp" => message.timestamp.clone(),
        "edited_timestamp" => message.edited_timestamp.clone(),
        _ => return None,
    })
}

fn message_int(cache: &Cache, handle: i32, field: &str) -> Option<i32> {
    let message = cache.message(handle)?;
    Some(match field {
        "channel" => message.channel,
        "author" => message.author,
        "tts" => message.tts as i32,
        "mention_everyone" => message.mention_everyone as i32,
        "user_mention_count" => message.user_mentions.len() as i32,
        "role_mention_count" => message.role_mentions.len() as i32,
        "type" => message.kind,
        "pinned" => message.pinned as i32,
        "flags" => message.flags as i32,
        "attachment_count" => message.attachment_count as i32,
        "embed_count" => message.embed_count as i32,
        "has_poll" => message.has_poll as i32,
        _ => return None,
    })
}

fn get_channel_string(call: &mut NativeCall, state: &Shared, field: &str) -> i32 {
    let value = {
        let inner = lock(state);
        channel_string(&inner.cache, call.cell(0), field)
    };
    match value {
        Some(value) => write_str(call, 1, &value),
        None => 0,
    }
}

fn get_channel_int(call: &mut NativeCall, state: &Shared, field: &str) -> i32 {
    let value = {
        let inner = lock(state);
        channel_int(&inner.cache, call.cell(0), field)
    };
    match value {
        Some(value) => call.write_ref(1, value) as i32,
        None => 0,
    }
}

fn get_message_string(call: &mut NativeCall, state: &Shared, field: &str) -> i32 {
    let value = {
        let inner = lock(state);
        message_string(&inner.cache, call.cell(0), field)
    };
    match value {
        Some(value) => write_str(call, 1, &value),
        None => 0,
    }
}

fn get_message_int(call: &mut NativeCall, state: &Shared, field: &str) -> i32 {
    let value = {
        let inner = lock(state);
        message_int(&inner.cache, call.cell(0), field)
    };
    match value {
        Some(value) => call.write_ref(1, value) as i32,
        None => 0,
    }
}

// ---------------------------------------------------------------------------
// Antre REST
// ---------------------------------------------------------------------------

type OnDone = Box<dyn Fn(&mut Inner, &RestResponse) + Send + 'static>;

fn no_done() -> OnDone {
    Box::new(|_, _| {})
}

/// Ekstrak extra callback; callback kosong = fire-and-forget dan
/// format diabaikan (paritas `PrepareRestCallback` C++).
fn extra_for(call: &NativeCall, cb_idx: usize) -> Option<(String, String, Vec<Value>)> {
    let callback = call.string(cb_idx);
    if callback.is_empty() {
        return Some((callback, String::new(), Vec::new()));
    }
    let format = call.string(cb_idx + 1);
    let extra = callback_extra(call, cb_idx + 2, &format)?;
    Some((callback, format, extra))
}

/// Antre request fase-2: callback di `cb_idx`, format sesudahnya.
/// `audit_reason` kosong = tanpa header audit.
#[allow(clippy::too_many_arguments)]
fn queue(
    call: &NativeCall,
    host: &Host,
    state: &Shared,
    method: Method,
    path: String,
    body: Option<Json>,
    cb_idx: usize,
    audit_reason: &str,
    on_done: OnDone,
) -> i32 {
    if !audit_ok(audit_reason) {
        return 0;
    }
    let Some((callback, format, extra)) = extra_for(call, cb_idx) else {
        return 0;
    };
    if audit_reason.is_empty() {
        rest_async(
            host, state, method, path, body, callback, format, extra, on_done,
        )
    } else {
        rest_async_opts(
            host,
            state,
            method,
            path,
            body,
            callback,
            format,
            extra,
            RequestOptions::default().audit_reason(audit_reason.to_string()),
            on_done,
        )
    }
}

/// Antre request tanpa callback Pawn (native legacy setter/delete).
fn queue_ff(
    host: &Host,
    state: &Shared,
    method: Method,
    path: String,
    body: Option<Json>,
    on_done: OnDone,
) -> i32 {
    rest_async(
        host,
        state,
        method,
        path,
        body,
        String::new(),
        String::new(),
        Vec::new(),
        on_done,
    )
}

/// Antre request legacy: callback Pawn hanya argumen format, slot
/// created terisi selama callback (lihat doc modul). `slot` menunjuk
/// statis yang di-set `on_done` sebelum callback dan di-restore
/// sesudahnya. Callback selalu dipanggil bila diberikan, termasuk
/// kegagalan lokal/jaringan (status 0, slot invalid dari `on_done`).
#[allow(clippy::too_many_arguments)]
fn queue_legacy(
    call: &NativeCall,
    host: &Host,
    state: &Shared,
    method: Method,
    path: String,
    body: Option<Json>,
    cb_idx: usize,
    slot: &'static AtomicI32,
    on_done: OnDone,
) -> i32 {
    let Some((callback, format, extra)) = extra_for(call, cb_idx) else {
        return 0;
    };
    let rest = {
        let inner = lock(state);
        if inner.rest.is_none() || inner.token.is_empty() {
            return 0;
        }
        inner.rest.clone().expect("rest dicek di atas")
    };
    let host = *host;
    let state = Shared::clone(state);
    host.spawn_async(move || {
        let response = rest
            .request_with_options(method, &path, body.as_ref(), &RequestOptions::default())
            .unwrap_or_else(|_| RestResponse {
                status: 0,
                reason: String::new(),
                headers: Vec::new(),
                body: String::new(),
            });
        host.post_main_thread(move || {
            let previous = slot.load(Ordering::SeqCst);
            {
                let mut inner = lock(&state);
                on_done(&mut inner, &response);
            }
            if !callback.is_empty() {
                let mut sig = String::new();
                for ch in format.chars() {
                    sig.push(match ch {
                        'f' => 'f',
                        _ => 'i',
                    });
                }
                let _ = host.call_forward(ForwardTarget::All, &callback, &sig, &extra);
            }
            slot.store(previous, Ordering::SeqCst);
        });
    });
    1
}

/// Antre upload multipart fase-2 (attachment). File dibaca pemanggil
/// sebelum ini; kegagalan baca ditangani pemanggil (callback status
/// 0 lewat [`deliver_status_zero`], paritas C++).
#[allow(clippy::too_many_arguments)]
fn queue_multipart(
    call: &NativeCall,
    host: &Host,
    state: &Shared,
    method: Method,
    path: String,
    payload: Json,
    parts: Vec<MultipartPart>,
    cb_idx: usize,
    on_done: OnDone,
) -> i32 {
    let Some((callback, format, extra)) = extra_for(call, cb_idx) else {
        return 0;
    };
    rest_multipart_async(
        host,
        state,
        method,
        path,
        Some(payload.to_string()),
        parts,
        callback,
        format,
        extra,
        RequestOptions::default(),
        on_done,
    )
}

/// Callback `(0, "", extra...)` untuk kegagalan lokal sebelum request
/// (mis. file attachment tidak terbaca): return 1 bila callback ada,
/// 0 bila fire-and-forget (paritas `DispatchMsgResult` C++).
fn deliver_status_zero(call: &NativeCall, host: &Host, cb_idx: usize) -> i32 {
    let Some((callback, format, extra)) = extra_for(call, cb_idx) else {
        return 0;
    };
    if callback.is_empty() {
        return 0;
    }
    crate::ctx::deliver_callback(host, &callback, &format, &extra, 0, "");
    1
}

// ---------------------------------------------------------------------------
// Efek cache on_done (sebelum callback, paritas CacheMode/hook C++)
// ---------------------------------------------------------------------------

fn response_json(response: &RestResponse) -> Option<Json> {
    if !response.is_success() || response.body.is_empty() || response.body.len() > 1024 * 1024 {
        return None;
    }
    serde_json::from_str(&response.body).ok()
}

/// Objek channel -> upsert cache + slot created (guild/generic).
fn on_channel_object(guild_hint: i32) -> OnDone {
    Box::new(move |inner, response| {
        let handle = match response_json(response) {
            Some(data) if data.is_object() => inner.cache.upsert_channel(&data, guild_hint),
            _ => 0,
        };
        CREATED_CHANNEL.store(handle, Ordering::SeqCst);
    })
}

/// Objek channel DM -> upsert cache + slot private (+ generic).
fn on_private_channel_object() -> OnDone {
    Box::new(move |inner, response| {
        let handle = match response_json(response) {
            Some(data) if data.is_object() => inner.cache.upsert_channel(&data, 0),
            _ => 0,
        };
        CREATED_PRIVATE_CHANNEL.store(handle, Ordering::SeqCst);
        CREATED_CHANNEL.store(handle, Ordering::SeqCst);
    })
}

/// Daftar thread `{threads: [...]}` -> upsert semua.
fn on_thread_list() -> OnDone {
    Box::new(move |inner, response| {
        if let Some(data) = response_json(response) {
            if let Some(threads) = data.get("threads").and_then(Json::as_array) {
                for thread in threads {
                    if thread.is_object() {
                        inner.cache.upsert_channel(thread, 0);
                    }
                }
            }
        }
    })
}

/// Array channel guild / `{threads}` aktif (`ChannelArrayHook` C++).
fn on_channel_array(guild_id: String, threads_key: bool) -> OnDone {
    Box::new(move |inner, response| {
        let Some(data) = response_json(response) else {
            return;
        };
        let guild = inner.cache.guild_handle(&guild_id);
        let items: Vec<Json> = if threads_key {
            data.get("threads")
                .and_then(Json::as_array)
                .cloned()
                .unwrap_or_default()
        } else {
            data.as_array().cloned().unwrap_or_default()
        };
        for item in &items {
            if item.is_object() {
                inner.cache.upsert_channel(item, guild);
            }
        }
    })
}

/// Stage instance -> simpan topic/privacy di channel stage
/// (sintesis entri stage bila belum ter-cache, paritas C++).
fn on_stage_instance() -> OnDone {
    Box::new(move |inner, response| {
        let Some(data) = response_json(response) else {
            return;
        };
        let Some(channel_id) = data.get("channel_id").and_then(Json::as_str) else {
            return;
        };
        if channel_id.is_empty() {
            return;
        }
        let topic = data
            .get("topic")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        let privacy = data
            .get("privacy_level")
            .and_then(Json::as_i64)
            .map(|v| v as i32)
            .unwrap_or(-1);
        let mut handle = inner.cache.channel_handle(channel_id);
        if handle == 0 {
            let mut synth = json!({ "id": channel_id, "type": 13 });
            if let Some(guild_id) = data.get("guild_id").and_then(Json::as_str) {
                if !guild_id.is_empty() {
                    synth["guild_id"] = json!(guild_id);
                }
            }
            handle = inner.cache.upsert_channel(&synth, 0);
        }
        if let Some(channel) = inner.cache.channel_mut(handle) {
            channel.stage_topic = topic;
            channel.stage_privacy_level = privacy;
        }
        CREATED_CHANNEL.store(handle, Ordering::SeqCst);
    })
}

fn on_stage_deleted(channel_id: String) -> OnDone {
    Box::new(move |inner, response| {
        if !response.is_success() {
            return;
        }
        let handle = inner.cache.channel_handle(&channel_id);
        if let Some(channel) = inner.cache.channel_mut(handle) {
            channel.stage_topic = String::new();
            channel.stage_privacy_level = -1;
        }
    })
}

/// Posisi bulk terkirim -> terapkan ke cache lokal (respons 204).
fn on_positions(sent: Json) -> OnDone {
    Box::new(move |inner, response| {
        if !response.is_success() {
            return;
        }
        let Some(items) = sent.as_array() else {
            return;
        };
        for item in items {
            let Some(channel_id) = item.get("id").and_then(Json::as_str) else {
                continue;
            };
            let handle = inner.cache.channel_handle(channel_id);
            if let Some(channel) = inner.cache.channel_mut(handle) {
                if let Some(position) = item.get("position").and_then(Json::as_i64) {
                    channel.position = position as i32;
                }
                if let Some(parent) = item.get("parent_id") {
                    channel.parent_id = parent.as_str().unwrap_or("").to_string();
                }
            }
        }
    })
}

/// Objek message -> merge ke entri ter-cache saja, tidak membuat
/// entri baru (`CacheRefreshHook` C++).
fn on_message_refresh() -> OnDone {
    Box::new(move |inner, response| {
        if let Some(data) = response_json(response) {
            if data.is_object() {
                inner.cache.upsert_message(&data, false);
            }
        }
    })
}

/// Objek message legacy -> entri cache baru + slot created.
fn on_message_created() -> OnDone {
    Box::new(move |inner, response| {
        let handle = match response_json(response) {
            Some(data) if data.is_object() => inner.cache.add_message(&data),
            _ => 0,
        };
        CREATED_MESSAGE.store(handle, Ordering::SeqCst);
    })
}

fn on_messages_deleted(message_ids: Vec<String>) -> OnDone {
    Box::new(move |inner, response| {
        if response.is_success() {
            for id in &message_ids {
                inner.cache.remove_messages_by_snowflake(id);
            }
        }
    })
}

fn on_message_pinned(message_id: String, pinned: bool) -> OnDone {
    Box::new(move |inner, response| {
        if response.is_success() {
            inner
                .cache
                .upsert_message(&json!({ "id": message_id, "pinned": pinned }), false);
        }
    })
}

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

fn dispatch(name: &str, call: &mut NativeCall, state: &Shared) -> i32 {
    let host = call.host();
    match name {
        // -- Channel: find + getter legacy -------------------------------
        "DCC_FindChannelByName" => {
            let inner = lock(state);
            inner
                .cache
                .find_channel_by_name(&call.string(0))
                .map_or(0, |c| c.handle)
        }
        "DCC_FindChannelById" => {
            let inner = lock(state);
            inner
                .cache
                .find_channel_by_snowflake(&call.string(0))
                .map_or(0, |c| c.handle)
        }
        "DCC_GetChannelId" => get_channel_string(call, state, "id"),
        "DCC_GetChannelType" => get_channel_int(call, state, "type"),
        "DCC_GetChannelGuild" => get_channel_int(call, state, "guild"),
        "DCC_GetChannelName" => get_channel_string(call, state, "name"),
        "DCC_GetChannelTopic" => get_channel_string(call, state, "topic"),
        "DCC_GetChannelPosition" => get_channel_int(call, state, "position"),
        "DCC_IsChannelNsfw" => {
            // C++ menolak channel bukan guild-text.
            let value = {
                let inner = lock(state);
                inner.cache.channel(call.cell(0)).and_then(|c| {
                    if c.kind == 0 {
                        Some(c.nsfw as i32)
                    } else {
                        None
                    }
                })
            };
            match value {
                Some(value) => call.write_ref(1, value) as i32,
                None => 0,
            }
        }
        "DCC_GetChannelParentCategory" => get_channel_int(call, state, "parent"),
        "DCC_GetChannelBitrate" => get_channel_int(call, state, "bitrate"),
        "DCC_GetChannelUserLimit" => get_channel_int(call, state, "user_limit"),
        "DCC_GetChannelRateLimitPerUser" => get_channel_int(call, state, "rate_limit"),
        "DCC_GetChannelFlags" => get_channel_int(call, state, "flags"),
        "DCC_IsChannelArchived" => get_channel_int(call, state, "archived"),
        "DCC_IsChannelLocked" => get_channel_int(call, state, "locked"),
        "DCC_GetChannelOwnerId" => get_channel_string(call, state, "owner_id"),
        "DCC_GetChannelParentId" => get_channel_string(call, state, "parent_id"),
        "DCC_GetStageInstanceTopic" => get_channel_string(call, state, "stage_topic"),
        "DCC_GetStageInstancePrivacyLevel" => get_channel_int(call, state, "stage_privacy"),
        "DCC_GetGuildChannel" => {
            let value = {
                let inner = lock(state);
                let offset = call.cell(1);
                inner.cache.guild(call.cell(0)).and_then(|guild| {
                    if offset < 0 {
                        None
                    } else {
                        guild.channels.get(offset as usize).copied()
                    }
                })
            };
            match value {
                Some(value) => call.write_ref(2, value) as i32,
                None => 0,
            }
        }
        "DCC_GetGuildChannelCount" => {
            let value = {
                let inner = lock(state);
                inner
                    .cache
                    .guild(call.cell(0))
                    .map(|guild| guild.channels.len() as i32)
            };
            match value {
                Some(value) => call.write_ref(1, value) as i32,
                None => 0,
            }
        }
        "DCC_GetCreatedGuildChannel" | "DCC_GetCreatedChannel" => {
            CREATED_CHANNEL.load(Ordering::SeqCst)
        }
        "DCC_GetCreatedPrivateChannel" => CREATED_PRIVATE_CHANNEL.load(Ordering::SeqCst),
        "DCC_GetCreatedMessage" => CREATED_MESSAGE.load(Ordering::SeqCst),

        // -- Channel: setter legacy (fire-and-forget PATCH/DELETE) -------
        "DCC_SetChannelName" => {
            let Some((sfid, _, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let name = call.string(1);
            if !(2..=100).contains(&name.len()) {
                return 0;
            }
            queue_ff(
                &host,
                state,
                Method::Patch,
                format!("/channels/{sfid}"),
                Some(json!({ "name": name })),
                no_done(),
            )
        }
        "DCC_SetChannelTopic" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let topic = call.string(1);
            if kind != 0 || topic.len() > 1024 {
                return 0;
            }
            queue_ff(
                &host,
                state,
                Method::Patch,
                format!("/channels/{sfid}"),
                Some(json!({ "topic": topic })),
                no_done(),
            )
        }
        "DCC_SetChannelPosition" => {
            let Some((sfid, _, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            queue_ff(
                &host,
                state,
                Method::Patch,
                format!("/channels/{sfid}"),
                Some(json!({ "position": call.cell(1) })),
                no_done(),
            )
        }
        "DCC_SetChannelNsfw" => {
            let Some((sfid, _, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            queue_ff(
                &host,
                state,
                Method::Patch,
                format!("/channels/{sfid}"),
                Some(json!({ "nsfw": call.cell(1) != 0 })),
                no_done(),
            )
        }
        "DCC_SetChannelParentCategory" => {
            let Some((sfid, _, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let Some((parent_id, parent_kind, _)) = resolve_channel(state, call.cell(1)) else {
                return 0;
            };
            if parent_kind != 4 {
                return 0;
            }
            queue_ff(
                &host,
                state,
                Method::Patch,
                format!("/channels/{sfid}"),
                Some(json!({ "parent_id": parent_id })),
                no_done(),
            )
        }
        "DCC_DeleteChannel" => {
            let Some((sfid, _, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            queue_ff(
                &host,
                state,
                Method::Delete,
                format!("/channels/{sfid}"),
                None,
                no_done(),
            )
        }
        "DCC_CreateGuildChannel" => {
            let guild_handle = call.cell(0);
            let Some(guild_id) = resolve_guild(state, guild_handle) else {
                return 0;
            };
            let name = call.string(1);
            let kind = call.cell(2);
            if !(2..=100).contains(&name.len()) || !matches!(kind, 0 | 2 | 4) {
                return 0;
            }
            queue_legacy(
                call,
                &host,
                state,
                Method::Post,
                format!("/guilds/{guild_id}/channels"),
                Some(json!({ "name": name, "type": kind })),
                3,
                &CREATED_CHANNEL,
                on_channel_object(guild_handle),
            )
        }
        "DCC_CreatePrivateChannel" => {
            let Some(user_id) = resolve_user(state, call.cell(0)) else {
                return 0;
            };
            queue_legacy(
                call,
                &host,
                state,
                Method::Post,
                "/users/@me/channels".to_string(),
                Some(json!({ "recipient_id": user_id })),
                1,
                &CREATED_PRIVATE_CHANNEL,
                on_private_channel_object(),
            )
        }

        // -- Channel: fetch/list fase-2 ----------------------------------
        "DCC_FetchGuildChannels" => {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Get,
                format!("/guilds/{guild_id}/channels"),
                None,
                1,
                "",
                on_channel_array(guild_id, false),
            )
        }
        "DCC_FetchGuildActiveThreads" => {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Get,
                format!("/guilds/{guild_id}/threads/active"),
                None,
                1,
                "",
                on_channel_array(guild_id, true),
            )
        }
        "DCC_FetchChannel" => {
            let channel_id = call.string(0);
            if !snowflake_ok(&channel_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Get,
                format!("/channels/{channel_id}"),
                None,
                1,
                "",
                on_channel_object(0),
            )
        }
        "DCC_ModifyChannel" => {
            let Some((sfid, _, guild)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let Some(body) = build_modify_channel(
                &call.string(1),
                &call.string(2),
                call.cell(3),
                call.cell(4),
                &call.string(5),
                call.cell(6),
                call.cell(7),
                call.cell(8),
                call.cell(9),
            ) else {
                return 0;
            };
            queue(
                call,
                &host,
                state,
                Method::Patch,
                format!("/channels/{sfid}"),
                Some(body),
                11,
                &call.string(10),
                on_channel_object(guild),
            )
        }
        "DCC_ModifyThread" => {
            let Some((sfid, kind, guild)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            if !is_thread_kind(kind) {
                return 0;
            }
            let name = call.string(1);
            let (archived, locked, invitable) = (call.cell(2), call.cell(3), call.cell(4));
            let (auto_archive, rate_limit) = (call.cell(5), call.cell(6));
            let Some(tags) = parse_tag_list(&call.string(7)) else {
                return 0;
            };
            if !(name.is_empty() || name.len() <= 100)
                || !tri_ok(archived)
                || !tri_ok(locked)
                || !tri_ok(invitable)
                || !archive_ok(auto_archive)
                || !range_or_unchanged(rate_limit, 0, 21600)
            {
                return 0;
            }
            let mut body = Map::new();
            if !name.is_empty() {
                body.insert("name".into(), json!(name));
            }
            if archived != -1 {
                body.insert("archived".into(), json!(archived != 0));
            }
            if locked != -1 {
                body.insert("locked".into(), json!(locked != 0));
            }
            if invitable != -1 {
                body.insert("invitable".into(), json!(invitable != 0));
            }
            if auto_archive != -1 {
                body.insert("auto_archive_duration".into(), json!(auto_archive));
            }
            if rate_limit != -1 {
                body.insert("rate_limit_per_user".into(), json!(rate_limit));
            }
            if let Some(tags) = tags {
                body.insert("applied_tags".into(), json!(tags));
            }
            if body.is_empty() {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Patch,
                format!("/channels/{sfid}"),
                Some(Json::Object(body)),
                9,
                &call.string(8),
                on_channel_object(guild),
            )
        }
        "DCC_ModifyForumChannel" => {
            let Some((sfid, kind, guild)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            if !matches!(kind, 15 | 16) {
                return 0;
            }
            let (auto_archive, thread_rate, sort, layout) =
                (call.cell(1), call.cell(2), call.cell(3), call.cell(4));
            let emoji_id = call.string(5);
            let emoji_name = call.string(6);
            let tags_json = call.string(7);
            if !archive_ok(auto_archive)
                || !range_or_unchanged(thread_rate, 0, 21600)
                || !range_or_unchanged(sort, 0, 1)
                || !range_or_unchanged(layout, 0, 2)
                || (!emoji_id.is_empty() && emoji_id != "0" && !snowflake_ok(&emoji_id))
                || emoji_name.len() > 100
            {
                return 0;
            }
            let mut body = Map::new();
            if auto_archive != -1 {
                body.insert("default_auto_archive_duration".into(), json!(auto_archive));
            }
            if thread_rate != -1 {
                body.insert(
                    "default_thread_rate_limit_per_user".into(),
                    json!(thread_rate),
                );
            }
            if sort != -1 {
                body.insert("default_sort_order".into(), json!(sort));
            }
            if layout != -1 {
                body.insert("default_forum_layout".into(), json!(layout));
            }
            if emoji_id == "0" {
                body.insert("default_reaction_emoji".into(), Json::Null);
            } else if !emoji_id.is_empty() || !emoji_name.is_empty() {
                body.insert(
                    "default_reaction_emoji".into(),
                    json!({
                        "emoji_id": if emoji_id.is_empty() { Json::Null } else { json!(emoji_id) },
                        "emoji_name": if emoji_name.is_empty() { Json::Null } else { json!(emoji_name) },
                    }),
                );
            }
            if !tags_json.is_empty() {
                let Ok(tags) = serde_json::from_str::<Json>(&tags_json) else {
                    return 0;
                };
                let Some(arr) = tags.as_array() else {
                    return 0;
                };
                if arr.len() > 20
                    || !arr.iter().all(|tag| {
                        tag.get("name")
                            .and_then(Json::as_str)
                            .is_some_and(|n| (1..=20).contains(&n.len()))
                    })
                {
                    return 0;
                }
                body.insert("available_tags".into(), tags);
            }
            if body.is_empty() {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Patch,
                format!("/channels/{sfid}"),
                Some(Json::Object(body)),
                9,
                &call.string(8),
                on_channel_object(guild),
            )
        }
        "DCC_DeleteChannelEx" => {
            let Some((sfid, _, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            queue(
                call,
                &host,
                state,
                Method::Delete,
                format!("/channels/{sfid}"),
                None,
                2,
                &call.string(1),
                no_done(),
            )
        }
        "DCC_PutChannelPermissionOverwrite" => {
            let Some((sfid, _, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let overwrite_id = call.string(1);
            let overwrite_type = call.cell(2);
            let (Some(allow), Some(deny)) = (
                permission_string(&call.string(3)),
                permission_string(&call.string(4)),
            ) else {
                return 0;
            };
            if !snowflake_ok(&overwrite_id) || !matches!(overwrite_type, 0 | 1) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Put,
                format!("/channels/{sfid}/permissions/{overwrite_id}"),
                Some(json!({ "type": overwrite_type, "allow": allow, "deny": deny })),
                6,
                &call.string(5),
                no_done(),
            )
        }
        "DCC_DeleteChannelPermissionOverwrite" => {
            let Some((sfid, _, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let overwrite_id = call.string(1);
            if !snowflake_ok(&overwrite_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Delete,
                format!("/channels/{sfid}/permissions/{overwrite_id}"),
                None,
                3,
                &call.string(2),
                no_done(),
            )
        }
        "DCC_GetChannelInvites" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            if matches!(kind, 1 | 3) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Get,
                format!("/channels/{sfid}/invites"),
                None,
                1,
                "",
                no_done(),
            )
        }
        "DCC_CreateChannelInvite" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            if matches!(kind, 1 | 3) {
                return 0;
            }
            let (max_age, max_uses) = (call.cell(1), call.cell(2));
            let (temporary, unique) = (call.cell(3) != 0, call.cell(4) != 0);
            let target_type = call.cell(5);
            let target_user_id = call.string(6);
            let target_application_id = call.string(7);
            if !(0..=604800).contains(&max_age)
                || !(0..=100).contains(&max_uses)
                || !matches!(target_type, -1 | 1 | 2)
                || (target_type == 1 && !snowflake_ok(&target_user_id))
                || (target_type == 2 && !snowflake_ok(&target_application_id))
            {
                return 0;
            }
            let mut body = json!({
                "max_age": max_age,
                "max_uses": max_uses,
                "temporary": temporary,
                "unique": unique,
            });
            if target_type != -1 {
                body["target_type"] = json!(target_type);
            }
            if target_type == 1 {
                body["target_user_id"] = json!(target_user_id);
            } else if target_type == 2 {
                body["target_application_id"] = json!(target_application_id);
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{sfid}/invites"),
                Some(body),
                9,
                &call.string(8),
                no_done(),
            )
        }
        "DCC_FollowAnnouncementChannel" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let Some((webhook_id, webhook_kind, _)) = resolve_channel(state, call.cell(1)) else {
                return 0;
            };
            if kind != 5 || !matches!(webhook_kind, 0 | 5) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{sfid}/followers"),
                Some(json!({ "webhook_channel_id": webhook_id })),
                2,
                "",
                no_done(),
            )
        }
        "DCC_TriggerChannelTyping" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            if !matches!(kind, 0 | 1 | 3 | 5) && !is_thread_kind(kind) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{sfid}/typing"),
                None,
                1,
                "",
                no_done(),
            )
        }
        "DCC_AddGroupDmRecipient" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let user_id = call.string(1);
            let access_token = call.string(2);
            let nick = call.string(3);
            if kind != 3
                || !snowflake_ok(&user_id)
                || access_token.len() > 512
                || has_control_chars(&access_token)
                || nick.len() > 32
            {
                return 0;
            }
            let mut body = Map::new();
            if !access_token.is_empty() {
                body.insert("access_token".into(), json!(access_token));
            }
            if !nick.is_empty() {
                body.insert("nick".into(), json!(nick));
            }
            queue(
                call,
                &host,
                state,
                Method::Put,
                format!("/channels/{sfid}/recipients/{user_id}"),
                Some(Json::Object(body)),
                4,
                "",
                no_done(),
            )
        }
        "DCC_RemoveGroupDmRecipient" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let user_id = call.string(1);
            if kind != 3 || !snowflake_ok(&user_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Delete,
                format!("/channels/{sfid}/recipients/{user_id}"),
                None,
                2,
                "",
                no_done(),
            )
        }
        "DCC_ModifyGuildChannelPositions" => {
            let Some(guild_id) = resolve_guild(state, call.cell(0)) else {
                return 0;
            };
            let Some(body) = build_positions(&call.string(1)) else {
                return 0;
            };
            let sent = body.clone();
            queue(
                call,
                &host,
                state,
                Method::Patch,
                format!("/guilds/{guild_id}/channels"),
                Some(body),
                3,
                &call.string(2),
                on_positions(sent),
            )
        }
        "DCC_SetVoiceChannelStatus" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let status = call.string(1);
            if !matches!(kind, 2 | 13) || status.len() > 500 {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Put,
                format!("/channels/{sfid}/voice-status"),
                Some(json!({
                    "status": if status.is_empty() { Json::Null } else { json!(status) }
                })),
                2,
                "",
                no_done(),
            )
        }

        // -- Thread -------------------------------------------------------
        "DCC_CreateThreadFromMessage" => {
            let Some((sfid, kind, guild)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let message_id = call.string(1);
            let name = call.string(2);
            let (auto_archive, rate_limit) = (call.cell(3), call.cell(4));
            if !matches!(kind, 0 | 5)
                || !snowflake_ok(&message_id)
                || !(1..=100).contains(&name.len())
                || !matches!(auto_archive, 60 | 1440 | 4320 | 10080)
                || !range_or_unchanged(rate_limit, 0, 21600)
            {
                return 0;
            }
            let mut body = json!({ "name": name, "auto_archive_duration": auto_archive });
            if rate_limit != -1 {
                body["rate_limit_per_user"] = json!(rate_limit);
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{sfid}/messages/{message_id}/threads"),
                Some(body),
                6,
                &call.string(5),
                on_channel_object(guild),
            )
        }
        "DCC_CreateThread" => {
            let Some((sfid, kind, guild)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let name = call.string(1);
            let thread_type = call.cell(2);
            let (auto_archive, invitable, rate_limit) = (call.cell(3), call.cell(4), call.cell(5));
            if !matches!(kind, 0 | 5)
                || !(1..=100).contains(&name.len())
                || !is_thread_kind(thread_type)
                || (thread_type == 10 && kind != 5)
                || !matches!(auto_archive, 60 | 1440 | 4320 | 10080)
                || !tri_ok(invitable)
                || !range_or_unchanged(rate_limit, 0, 21600)
            {
                return 0;
            }
            let mut body = json!({
                "name": name,
                "type": thread_type,
                "auto_archive_duration": auto_archive,
            });
            if invitable != -1 {
                body["invitable"] = json!(invitable != 0);
            }
            if rate_limit != -1 {
                body["rate_limit_per_user"] = json!(rate_limit);
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{sfid}/threads"),
                Some(body),
                7,
                &call.string(6),
                on_channel_object(guild),
            )
        }
        "DCC_CreateForumThread" => {
            let Some((sfid, kind, guild)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let name = call.string(1);
            let content = call.string(2);
            let Some(tags) = parse_tag_list(&call.string(3)) else {
                return 0;
            };
            let (auto_archive, rate_limit) = (call.cell(4), call.cell(5));
            if !matches!(kind, 15 | 16)
                || !(1..=100).contains(&name.len())
                || !(1..=2000).contains(&content.len())
                || !archive_ok(auto_archive)
                || !range_or_unchanged(rate_limit, 0, 21600)
            {
                return 0;
            }
            let mut body = json!({
                "name": name,
                "message": { "content": content },
            });
            if let Some(tags) = tags {
                if !tags.is_empty() {
                    body["applied_tags"] = json!(tags);
                }
            }
            if auto_archive != -1 {
                body["auto_archive_duration"] = json!(auto_archive);
            }
            if rate_limit != -1 {
                body["rate_limit_per_user"] = json!(rate_limit);
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{sfid}/threads"),
                Some(body),
                7,
                &call.string(6),
                on_channel_object(guild),
            )
        }
        "DCC_JoinThread" | "DCC_LeaveThread" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            if !is_thread_kind(kind) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                if name == "DCC_JoinThread" {
                    Method::Put
                } else {
                    Method::Delete
                },
                format!("/channels/{sfid}/thread-members/@me"),
                None,
                1,
                "",
                no_done(),
            )
        }
        "DCC_AddThreadMember" | "DCC_RemoveThreadMember" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let user_id = call.string(1);
            if !is_thread_kind(kind) || !snowflake_ok(&user_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                if name == "DCC_AddThreadMember" {
                    Method::Put
                } else {
                    Method::Delete
                },
                format!("/channels/{sfid}/thread-members/{user_id}"),
                None,
                2,
                "",
                no_done(),
            )
        }
        "DCC_GetThreadMember" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let user_id = call.string(1);
            if !is_thread_kind(kind) || !snowflake_ok(&user_id) {
                return 0;
            }
            let query = list_query(Some(call.cell(2) != 0), "", "", -1);
            queue(
                call,
                &host,
                state,
                Method::Get,
                format!("/channels/{sfid}/thread-members/{user_id}{query}"),
                None,
                3,
                "",
                no_done(),
            )
        }
        "DCC_ListThreadMembers" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let after = call.string(2);
            let limit = call.cell(3);
            if !is_thread_kind(kind)
                || !list_limit_ok(limit)
                || !(after.is_empty() || snowflake_ok(&after))
            {
                return 0;
            }
            let query = list_query(Some(call.cell(1) != 0), "", &after, limit);
            queue(
                call,
                &host,
                state,
                Method::Get,
                format!("/channels/{sfid}/thread-members{query}"),
                None,
                4,
                "",
                no_done(),
            )
        }
        "DCC_ListPublicArchivedThreads"
        | "DCC_ListPrivateArchivedThreads"
        | "DCC_ListJoinedPrivateArchivedThreads" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let before = call.string(1);
            let limit = call.cell(2);
            let joined = name == "DCC_ListJoinedPrivateArchivedThreads";
            let before_ok = if joined {
                before.is_empty() || snowflake_ok(&before)
            } else {
                iso8601_loose_ok(&before)
            };
            if !matches!(kind, 0 | 5 | 15 | 16) || !list_limit_ok(limit) || !before_ok {
                return 0;
            }
            let query = list_query(None, &before, "", limit);
            let path = match name {
                "DCC_ListPublicArchivedThreads" => {
                    format!("/channels/{sfid}/threads/archived/public{query}")
                }
                "DCC_ListPrivateArchivedThreads" => {
                    format!("/channels/{sfid}/threads/archived/private{query}")
                }
                // Path C++ salah (lihat doc modul); ini path Discord v10.
                _ => format!("/users/@me/channels/{sfid}/threads/archived/private{query}"),
            };
            queue(
                call,
                &host,
                state,
                Method::Get,
                path,
                None,
                3,
                "",
                on_thread_list(),
            )
        }
        "DCC_ListActiveGuildThreads" => {
            let Some(guild_id) = resolve_guild(state, call.cell(0)) else {
                return 0;
            };
            queue(
                call,
                &host,
                state,
                Method::Get,
                format!("/guilds/{guild_id}/threads/active"),
                None,
                1,
                "",
                on_thread_list(),
            )
        }

        // -- Stage instance ----------------------------------------------
        "DCC_CreateStageInstance" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let topic = call.string(1);
            let privacy = call.cell(2);
            let scheduled_event_id = call.string(4);
            if kind != 13
                || !(1..=120).contains(&topic.len())
                || !matches!(privacy, 1 | 2)
                || !(scheduled_event_id.is_empty() || snowflake_ok(&scheduled_event_id))
            {
                return 0;
            }
            let mut body = json!({
                "channel_id": sfid,
                "topic": topic,
                "privacy_level": privacy,
                "send_start_notification": call.cell(3) != 0,
            });
            if !scheduled_event_id.is_empty() {
                body["guild_scheduled_event_id"] = json!(scheduled_event_id);
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                "/stage-instances".to_string(),
                Some(body),
                6,
                &call.string(5),
                on_stage_instance(),
            )
        }
        "DCC_GetStageInstance" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            if kind != 13 {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Get,
                format!("/stage-instances/{sfid}"),
                None,
                1,
                "",
                on_stage_instance(),
            )
        }
        "DCC_ModifyStageInstance" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let topic = call.string(1);
            let privacy = call.cell(2);
            if kind != 13 || topic.len() > 120 || !matches!(privacy, -1 | 1 | 2) {
                return 0;
            }
            let mut body = Map::new();
            if !topic.is_empty() {
                body.insert("topic".into(), json!(topic));
            }
            if privacy != -1 {
                body.insert("privacy_level".into(), json!(privacy));
            }
            if body.is_empty() {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Patch,
                format!("/stage-instances/{sfid}"),
                Some(Json::Object(body)),
                4,
                &call.string(3),
                on_stage_instance(),
            )
        }
        "DCC_DeleteStageInstance" => {
            let Some((sfid, kind, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            if kind != 13 {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Delete,
                format!("/stage-instances/{sfid}"),
                None,
                2,
                &call.string(1),
                on_stage_deleted(sfid),
            )
        }

        // -- DM / group DM fase-2 -----------------------------------------
        "DCC_CreateDMChannel" => {
            let user_id = call.string(0);
            if !snowflake_ok(&user_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                "/users/@me/channels".to_string(),
                Some(json!({ "recipient_id": user_id })),
                1,
                "",
                on_private_channel_object(),
            )
        }
        "DCC_CreateGroupDMChannel" => {
            let tokens_text = call.string(0);
            let nicks_text = call.string(1);
            if tokens_text.is_empty() || tokens_text.len() > 256 * 1024 {
                return 0;
            }
            let Ok(tokens) = serde_json::from_str::<Json>(&tokens_text) else {
                return 0;
            };
            let Some(token_arr) = tokens.as_array() else {
                return 0;
            };
            if token_arr.is_empty()
                || token_arr.len() > 10
                || !token_arr
                    .iter()
                    .all(|t| t.as_str().is_some_and(access_token_ok))
            {
                return 0;
            }
            let mut body = json!({ "access_tokens": tokens });
            if !nicks_text.is_empty() {
                let Ok(nicks) = serde_json::from_str::<Json>(&nicks_text) else {
                    return 0;
                };
                let Some(nick_obj) = nicks.as_object() else {
                    return 0;
                };
                if nick_obj.len() > 10
                    || !nick_obj.iter().all(|(id, nick)| {
                        snowflake_ok(id)
                            && nick
                                .as_str()
                                .is_some_and(|n| n.len() <= 32 && !has_control_chars(n))
                    })
                {
                    return 0;
                }
                body["nicks"] = nicks;
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                "/users/@me/channels".to_string(),
                Some(body),
                2,
                "",
                on_private_channel_object(),
            )
        }
        "DCC_AddGroupDMRecipient" => {
            let channel_id = call.string(0);
            let user_id = call.string(1);
            let access_token = call.string(2);
            let nick = call.string(3);
            if !snowflake_ok(&channel_id)
                || !snowflake_ok(&user_id)
                || !access_token_ok(&access_token)
                || nick.len() > 32
                || has_control_chars(&nick)
            {
                return 0;
            }
            let mut body = json!({ "access_token": access_token });
            if !nick.is_empty() {
                body["nick"] = json!(nick);
            }
            queue(
                call,
                &host,
                state,
                Method::Put,
                format!("/channels/{channel_id}/recipients/{user_id}"),
                Some(body),
                4,
                "",
                no_done(),
            )
        }
        "DCC_RemoveGroupDMRecipient" => {
            let channel_id = call.string(0);
            let user_id = call.string(1);
            if !snowflake_ok(&channel_id) || !snowflake_ok(&user_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Delete,
                format!("/channels/{channel_id}/recipients/{user_id}"),
                None,
                2,
                "",
                no_done(),
            )
        }
        "DCC_RequestChannelInfo" => {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            let mut fields: Vec<String> = Vec::new();
            for entry in call.string(1).split(',') {
                let entry = entry.trim_matches([' ', '\t']);
                if entry.is_empty() {
                    continue;
                }
                if entry != "status" && entry != "voice_start_time" {
                    return 0;
                }
                if !fields.iter().any(|f| f == entry) {
                    fields.push(entry.to_string());
                }
            }
            if fields.is_empty() {
                fields = vec!["status".to_string(), "voice_start_time".to_string()];
            }
            // Kuras antrean lama + kirim op 43 langsung; 0 bila
            // gateway belum jalan (lihat doc modul).
            send_channel_info(state, &guild_id, fields)
        }
        "DCC_CreateGuildChannelEx" => {
            let guild_id = call.string(0);
            let Some(options) = parse_options_object(&call.string(1), false) else {
                return 0;
            };
            if !snowflake_ok(&guild_id) || !validate_channel_options(&options, true) {
                return 0;
            }
            let guild = lock(state).cache.guild_handle(&guild_id);
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/guilds/{guild_id}/channels"),
                Some(Json::Object(options)),
                3,
                &call.string(2),
                on_channel_object(guild),
            )
        }
        "DCC_ModifyChannelEx" => {
            let channel_id = call.string(0);
            let Some(options) = parse_options_object(&call.string(1), false) else {
                return 0;
            };
            if !snowflake_ok(&channel_id) || !validate_channel_options(&options, false) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Patch,
                format!("/channels/{channel_id}"),
                Some(Json::Object(options)),
                3,
                &call.string(2),
                on_channel_object(0),
            )
        }
        "DCC_FetchChannelMemberPermissions" | "DCC_FetchChannelRolePermissions" => {
            let channel_id = call.string(0);
            let target_id = call.string(1);
            if !snowflake_ok(&channel_id) || !snowflake_ok(&target_id) {
                return 0;
            }
            let kind = if name == "DCC_FetchChannelMemberPermissions" {
                "member"
            } else {
                "role"
            };
            queue(
                call,
                &host,
                state,
                Method::Get,
                format!("/channels/{channel_id}/permissions/{kind}/{target_id}"),
                None,
                2,
                "",
                no_done(),
            )
        }

        // -- Cached voice getter ------------------------------------------
        "DCC_GetCachedVoiceServerEndpoint" => {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            let value = {
                let inner = lock(state);
                inner
                    .cache
                    .voice_server_endpoint(&guild_id)
                    .map(str::to_string)
            };
            match value {
                Some(value) => write_str(call, 1, &value),
                None => 0,
            }
        }
        "DCC_GetCachedVoiceChannelStatus" | "DCC_GetCachedVoiceChannelStartTime" => {
            let channel_id = call.string(0);
            if !snowflake_ok(&channel_id) {
                return 0;
            }
            let value = {
                let inner = lock(state);
                inner
                    .cache
                    .voice_channel_info(&channel_id)
                    .and_then(|(_, status, start)| {
                        if name == "DCC_GetCachedVoiceChannelStatus" {
                            status.map(str::to_string)
                        } else {
                            start.map(str::to_string)
                        }
                    })
            };
            match value {
                Some(value) => write_str(call, 1, &value),
                None => 0,
            }
        }
        "DCC_GetCachedVoiceChannelId" | "DCC_GetCachedVoiceRequestToSpeak" => {
            let guild_id = call.string(0);
            let user_id = call.string(1);
            if !snowflake_ok(&guild_id) || !snowflake_ok(&user_id) {
                return 0;
            }
            let value = {
                let inner = lock(state);
                inner.cache.voice_state(&guild_id, &user_id).map(|s| {
                    if name == "DCC_GetCachedVoiceChannelId" {
                        s.channel_id.clone()
                    } else {
                        s.request_to_speak_timestamp.clone()
                    }
                })
            };
            match value {
                Some(value) => write_str(call, 2, &value),
                None => 0,
            }
        }
        "DCC_GetCachedVoiceStateFlags" => {
            let guild_id = call.string(0);
            let user_id = call.string(1);
            if !snowflake_ok(&guild_id) || !snowflake_ok(&user_id) {
                return 0;
            }
            let value = {
                let inner = lock(state);
                inner
                    .cache
                    .voice_state(&guild_id, &user_id)
                    .map(|s| s.flags)
            };
            match value {
                Some(value) => call.write_ref(2, value) as i32,
                None => 0,
            }
        }

        // -- Message: kirim legacy ----------------------------------------
        "DCC_SendChannelMessage" => {
            let Some((sfid, _, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let message = call.string(1);
            if message.len() > 2000 {
                return 0;
            }
            let mut body = Map::new();
            if !message.is_empty() {
                body.insert("content".into(), json!(message));
            }
            queue_legacy(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{sfid}/messages"),
                Some(Json::Object(body)),
                2,
                &CREATED_MESSAGE,
                on_message_created(),
            )
        }
        "DCC_SendChannelMessageEx" => {
            let Some((sfid, _, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let message = call.string(1);
            if message.len() > 2000 {
                return 0;
            }
            let embed_handle = call.cell(2);
            let rows = call.array(3);
            if rows.len() > 5 {
                return 0;
            }
            let mut body = Map::new();
            if !message.is_empty() {
                body.insert("content".into(), json!(message));
            }
            {
                let inner = lock(state);
                if embed_handle != 0 {
                    // C++ mengabaikan embed invalid di jalur ini.
                    if let Some(embed) = builder_get(&inner.embeds, embed_handle) {
                        body.insert("embeds".into(), json!([embed.clone()]));
                    }
                }
                if !rows.is_empty() {
                    let mut components = Vec::new();
                    for row in &rows {
                        let Some(row_json) = builder_get(&inner.components, *row) else {
                            return 0;
                        };
                        components.push(row_json.clone());
                    }
                    body.insert("components".into(), Json::Array(components));
                }
            }
            queue_legacy(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{sfid}/messages"),
                Some(Json::Object(body)),
                4,
                &CREATED_MESSAGE,
                on_message_created(),
            )
        }
        "DCC_SendChannelEmbedMessage" => {
            let Some((sfid, _, _)) = resolve_channel(state, call.cell(0)) else {
                return 0;
            };
            let embed_handle = call.cell(1);
            let message = call.string(2);
            if message.len() > 2000 {
                return 0;
            }
            let embed = {
                let inner = lock(state);
                match builder_get(&inner.embeds, embed_handle) {
                    Some(embed) => embed.clone(),
                    None => return 0,
                }
            };
            let mut body = Map::new();
            if !message.is_empty() {
                body.insert("content".into(), json!(message));
            }
            body.insert("embeds".into(), json!([embed]));
            let queued = queue_legacy(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{sfid}/messages"),
                Some(Json::Object(body)),
                3,
                &CREATED_MESSAGE,
                on_message_created(),
            );
            if queued == 1 {
                // C++ menghapus embed sesudah kirim.
                builder_delete(&mut lock(state).embeds, embed_handle);
            }
            queued
        }

        // -- Message: getter ----------------------------------------------
        "DCC_GetMessageId" => get_message_string(call, state, "id"),
        "DCC_GetMessageChannel" => get_message_int(call, state, "channel"),
        "DCC_GetMessageAuthor" => get_message_int(call, state, "author"),
        "DCC_GetMessageContent" => get_message_string(call, state, "content"),
        "DCC_IsMessageTts" => get_message_int(call, state, "tts"),
        "DCC_IsMessageMentioningEveryone" => get_message_int(call, state, "mention_everyone"),
        "DCC_GetMessageUserMentionCount" => get_message_int(call, state, "user_mention_count"),
        "DCC_GetMessageRoleMentionCount" => get_message_int(call, state, "role_mention_count"),
        "DCC_GetMessageUserMention" | "DCC_GetMessageRoleMention" => {
            let value = {
                let inner = lock(state);
                let offset = call.cell(1);
                inner.cache.message(call.cell(0)).and_then(|message| {
                    if offset < 0 {
                        return None;
                    }
                    let mentions = if name == "DCC_GetMessageUserMention" {
                        &message.user_mentions
                    } else {
                        &message.role_mentions
                    };
                    mentions.get(offset as usize).copied()
                })
            };
            match value {
                Some(value) => call.write_ref(2, value) as i32,
                None => 0,
            }
        }
        "DCC_GetMessageType" => get_message_int(call, state, "type"),
        "DCC_IsMessagePinned" => get_message_int(call, state, "pinned"),
        "DCC_GetMessageTimestamp" => get_message_string(call, state, "timestamp"),
        "DCC_GetMessageEditedTimestamp" => get_message_string(call, state, "edited_timestamp"),
        "DCC_GetMessageFlags" => get_message_int(call, state, "flags"),
        "DCC_GetMessageAttachmentCount" => get_message_int(call, state, "attachment_count"),
        "DCC_GetMessageEmbedCount" => get_message_int(call, state, "embed_count"),
        "DCC_HasMessagePoll" => get_message_int(call, state, "has_poll"),

        // -- Message: aksi legacy ------------------------------------------
        "DCC_DeleteMessage" => {
            let Some((message_id, channel_id)) = resolve_message(state, call.cell(0)) else {
                return 0;
            };
            queue_ff(
                &host,
                state,
                Method::Delete,
                format!("/channels/{channel_id}/messages/{message_id}"),
                None,
                no_done(),
            )
        }
        "DCC_DeleteInternalMessage" => {
            let mut inner = lock(state);
            inner.cache.remove_message(call.cell(0)) as i32
        }
        "DCC_EditMessage" => {
            let Some((message_id, channel_id)) = resolve_message(state, call.cell(0)) else {
                return 0;
            };
            let content = call.string(1);
            if content.len() > 2000 {
                return 0;
            }
            let embed_handle = call.cell(2);
            let mut body = Map::new();
            if !content.is_empty() {
                body.insert("content".into(), json!(content));
            }
            if embed_handle != 0 {
                let embed = {
                    let inner = lock(state);
                    match builder_get(&inner.embeds, embed_handle) {
                        Some(embed) => embed.clone(),
                        None => return 0,
                    }
                };
                body.insert("embeds".into(), json!([embed]));
            }
            let queued = queue_ff(
                &host,
                state,
                Method::Patch,
                format!("/channels/{channel_id}/messages/{message_id}"),
                Some(Json::Object(body)),
                no_done(),
            );
            if queued == 1 && embed_handle != 0 {
                builder_delete(&mut lock(state).embeds, embed_handle);
            }
            queued
        }
        "DCC_SetMessagePersistent" => {
            let mut inner = lock(state);
            inner
                .cache
                .set_message_persistent(call.cell(0), call.cell(1) != 0) as i32
        }
        "DCC_CacheChannelMessage" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            if channel_id.is_empty() || message_id.is_empty() {
                return 0;
            }
            {
                let inner = lock(state);
                // C++: channel harus ter-cache, message belum ter-cache.
                if inner.cache.find_channel_by_snowflake(&channel_id).is_none()
                    || inner.cache.find_message_by_snowflake(&message_id).is_some()
                {
                    return 0;
                }
            }
            queue_legacy(
                call,
                &host,
                state,
                Method::Get,
                format!("/channels/{channel_id}/messages/{message_id}"),
                None,
                2,
                &CREATED_MESSAGE,
                on_message_created(),
            )
        }
        "DCC_CreateReaction" | "DCC_DeleteMessageReaction" => {
            let Some((message_id, channel_id)) = resolve_message(state, call.cell(0)) else {
                return 0;
            };
            let emoji_handle = call.cell(1);
            if name == "DCC_DeleteMessageReaction" && emoji_handle == 0 {
                // Hapus semua reaksi.
                return queue_ff(
                    &host,
                    state,
                    Method::Delete,
                    format!("/channels/{channel_id}/messages/{message_id}/reactions"),
                    None,
                    no_done(),
                );
            }
            let emoji = {
                let inner = lock(state);
                match inner.cache.emoji(emoji_handle) {
                    Some(emoji) => {
                        if emoji.id.is_empty() {
                            emoji.name.clone()
                        } else {
                            format!("{}:{}", emoji.name, emoji.id)
                        }
                    }
                    None => return 0,
                }
            };
            let segment = url_encode_segment(&emoji);
            if name == "DCC_CreateReaction" {
                queue_ff(
                    &host,
                    state,
                    Method::Put,
                    format!("/channels/{channel_id}/messages/{message_id}/reactions/{segment}/@me"),
                    None,
                    no_done(),
                )
            } else {
                queue_ff(
                    &host,
                    state,
                    Method::Delete,
                    format!("/channels/{channel_id}/messages/{message_id}/reactions/{segment}"),
                    None,
                    no_done(),
                )
            }
        }

        // -- Message: fetch/history fase-2 ---------------------------------
        "DCC_FetchMessage" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            if !snowflake_ok(&channel_id) || !snowflake_ok(&message_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Get,
                format!("/channels/{channel_id}/messages/{message_id}"),
                None,
                2,
                "",
                on_message_refresh(),
            )
        }
        "DCC_FetchChannelMessages" => {
            let channel_id = call.string(0);
            let limit = call.cell(1);
            let before = call.string(2);
            let after = call.string(3);
            let around = call.string(4);
            let cursors = [!before.is_empty(), !after.is_empty(), !around.is_empty()]
                .iter()
                .filter(|set| **set)
                .count();
            if !snowflake_ok(&channel_id)
                || !(1..=100).contains(&limit)
                || !(before.is_empty() || snowflake_ok(&before))
                || !(after.is_empty() || snowflake_ok(&after))
                || !(around.is_empty() || snowflake_ok(&around))
                || cursors > 1
            {
                return 0;
            }
            let mut path = format!("/channels/{channel_id}/messages?limit={limit}");
            if !before.is_empty() {
                path.push_str(&format!("&before={before}"));
            }
            if !after.is_empty() {
                path.push_str(&format!("&after={after}"));
            }
            if !around.is_empty() {
                path.push_str(&format!("&around={around}"));
            }
            queue(
                call,
                &host,
                state,
                Method::Get,
                path,
                None,
                5,
                "",
                no_done(),
            )
        }
        "DCC_SendMessageEx" => {
            let channel_id = call.string(0);
            let content = call.string(1);
            let reply_id = call.string(2);
            if !snowflake_ok(&channel_id) {
                return 0;
            }
            let Some((allowed_mentions, sticker_ids)) = validate_send_common(
                &content,
                &reply_id,
                &call.string(4),
                &call.string(5),
                call.cell(6),
                false,
            ) else {
                return 0;
            };
            let payload = build_send_payload(
                &channel_id,
                &content,
                &reply_id,
                call.cell(3) != 0,
                &allowed_mentions,
                &sticker_ids,
                call.cell(6),
                call.cell(7) != 0,
            );
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{channel_id}/messages"),
                Some(payload),
                8,
                "",
                on_message_refresh(),
            )
        }
        "DCC_SendMessageWithAttachment" => {
            let channel_id = call.string(0);
            let content = call.string(1);
            let file_path = call.string(2);
            let mut filename = call.string(3);
            let mut content_type = call.string(4);
            let reply_id = call.string(5);
            if !snowflake_ok(&channel_id) {
                return 0;
            }
            let Some((allowed_mentions, sticker_ids)) = validate_send_common(
                &content,
                &reply_id,
                &call.string(6),
                &call.string(7),
                call.cell(8),
                true,
            ) else {
                return 0;
            };
            if file_path.is_empty() || has_control_chars(&file_path) {
                return 0;
            }
            if filename.is_empty() {
                filename = base_name(&file_path).to_string();
            }
            if !valid_attachment_filename(&filename) {
                return 0;
            }
            if content_type.is_empty() {
                content_type = "application/octet-stream".to_string();
            }
            if content_type.len() > 128
                || content_type.contains(['"', '\\'])
                || has_control_chars(&content_type)
            {
                return 0;
            }
            // Validasi callback dulu: file gagal baca tetap callback 0.
            if extra_for(call, 9).is_none() {
                return 0;
            }
            let Some(data) = read_upload_file(&file_path) else {
                return deliver_status_zero(call, &host, 9);
            };
            let mut payload = build_send_payload(
                &channel_id,
                &content,
                &reply_id,
                true,
                &allowed_mentions,
                &sticker_ids,
                call.cell(8),
                false,
            );
            payload["attachments"] = json!([{ "id": 0, "filename": filename }]);
            let part = MultipartPart::file("files[0]", filename, Some(content_type), data);
            queue_multipart(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{channel_id}/messages"),
                payload,
                vec![part],
                9,
                on_message_refresh(),
            )
        }
        "DCC_CreatePollMessage" => {
            let channel_id = call.string(0);
            let question = call.string(1);
            let answers_text = call.string(2);
            let content = call.string(3);
            let duration = call.cell(4);
            let layout = call.cell(6);
            if !snowflake_ok(&channel_id)
                || !text_ok(&question, 300, false)
                || !text_ok(&content, 2000, true)
                || !(1..=768).contains(&duration)
                || layout != 1
            {
                return 0;
            }
            let mut answers = Vec::new();
            for answer in answers_text.split('|') {
                if !text_ok(answer, 55, false) {
                    return 0;
                }
                answers.push(json!({ "poll_media": { "text": answer } }));
            }
            if answers.is_empty() || answers.len() > 10 {
                return 0;
            }
            let mut payload = Map::new();
            if !content.is_empty() {
                payload.insert("content".into(), json!(content));
            }
            payload.insert(
                "poll".into(),
                json!({
                    "question": { "text": question },
                    "answers": answers,
                    "duration": duration,
                    "allow_multiselect": call.cell(5) != 0,
                    "layout_type": layout,
                }),
            );
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{channel_id}/messages"),
                Some(Json::Object(payload)),
                7,
                "",
                on_message_refresh(),
            )
        }
        "DCC_EditMessageById" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            let content = call.string(2);
            let set_content = call.cell(3) != 0;
            let embeds_json = call.string(4);
            let flags = call.cell(6);
            let Some(allowed_mentions) = parse_allowed_mentions(&call.string(5)) else {
                return 0;
            };
            if !snowflake_ok(&channel_id)
                || !snowflake_ok(&message_id)
                || (set_content && !text_ok(&content, 2000, true))
                || (flags != -1 && (flags < 0 || flags & !(1 << 2) != 0))
            {
                return 0;
            }
            let mut payload = Map::new();
            if set_content {
                payload.insert("content".into(), json!(content));
            }
            if !embeds_json.is_empty() {
                if embeds_json.len() > 32768 {
                    return 0;
                }
                let Ok(embeds) = serde_json::from_str::<Json>(&embeds_json) else {
                    return 0;
                };
                if !object_array_ok(&embeds, 10) {
                    return 0;
                }
                payload.insert("embeds".into(), embeds);
            }
            if let Some(mentions) = allowed_mentions {
                payload.insert("allowed_mentions".into(), mentions);
            }
            if flags != -1 {
                payload.insert("flags".into(), json!(flags));
            }
            if payload.is_empty() {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Patch,
                format!("/channels/{channel_id}/messages/{message_id}"),
                Some(Json::Object(payload)),
                7,
                "",
                on_message_refresh(),
            )
        }
        "DCC_DeleteMessageById" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            if !snowflake_ok(&channel_id) || !snowflake_ok(&message_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Delete,
                format!("/channels/{channel_id}/messages/{message_id}"),
                None,
                3,
                &call.string(2),
                on_messages_deleted(vec![message_id]),
            )
        }
        "DCC_BulkDeleteMessages" => {
            let channel_id = call.string(0);
            let Some(message_ids) = parse_snowflake_csv(&call.string(1), 2, 100) else {
                return 0;
            };
            if !snowflake_ok(&channel_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{channel_id}/messages/bulk-delete"),
                Some(json!({ "messages": message_ids })),
                3,
                &call.string(2),
                on_messages_deleted(message_ids),
            )
        }
        "DCC_CrosspostMessage" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            if !snowflake_ok(&channel_id) || !snowflake_ok(&message_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{channel_id}/messages/{message_id}/crosspost"),
                None,
                2,
                "",
                on_message_refresh(),
            )
        }
        "DCC_PinMessage" | "DCC_UnpinMessage" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            if !snowflake_ok(&channel_id) || !snowflake_ok(&message_id) {
                return 0;
            }
            let pinned = name == "DCC_PinMessage";
            queue(
                call,
                &host,
                state,
                if pinned { Method::Put } else { Method::Delete },
                format!("/channels/{channel_id}/messages/pins/{message_id}"),
                None,
                3,
                &call.string(2),
                on_message_pinned(message_id, pinned),
            )
        }
        "DCC_FetchChannelPins" => {
            let channel_id = call.string(0);
            let before = call.string(1);
            let limit = call.cell(2);
            if !snowflake_ok(&channel_id)
                || !(1..=50).contains(&limit)
                || (!before.is_empty()
                    && (before.len() > 64
                        || has_control_chars(&before)
                        || before.contains([' ', '?', '#'])))
            {
                return 0;
            }
            let mut path = format!("/channels/{channel_id}/messages/pins?limit={limit}");
            if !before.is_empty() {
                path.push_str(&format!("&before={}", url_encode_query(&before)));
            }
            queue(
                call,
                &host,
                state,
                Method::Get,
                path,
                None,
                3,
                "",
                no_done(),
            )
        }

        // -- Message: reaksi/poll fase-2 -----------------------------------
        "DCC_AddMessageReaction"
        | "DCC_RemoveOwnMessageReaction"
        | "DCC_RemoveUserMessageReaction"
        | "DCC_RemoveMessageEmojiReactions" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            let Some(segment) = normalize_emoji(&call.string(2)) else {
                return 0;
            };
            if !snowflake_ok(&channel_id) || !snowflake_ok(&message_id) {
                return 0;
            }
            let base = format!("/channels/{channel_id}/messages/{message_id}/reactions/{segment}");
            match name {
                "DCC_AddMessageReaction" => queue(
                    call,
                    &host,
                    state,
                    Method::Put,
                    format!("{base}/@me"),
                    None,
                    3,
                    "",
                    no_done(),
                ),
                "DCC_RemoveOwnMessageReaction" => queue(
                    call,
                    &host,
                    state,
                    Method::Delete,
                    format!("{base}/@me"),
                    None,
                    3,
                    "",
                    no_done(),
                ),
                "DCC_RemoveUserMessageReaction" => {
                    let user_id = call.string(3);
                    if !snowflake_ok(&user_id) {
                        return 0;
                    }
                    queue(
                        call,
                        &host,
                        state,
                        Method::Delete,
                        format!("{base}/{user_id}"),
                        None,
                        5,
                        &call.string(4),
                        no_done(),
                    )
                }
                _ => queue(
                    call,
                    &host,
                    state,
                    Method::Delete,
                    base,
                    None,
                    4,
                    &call.string(3),
                    no_done(),
                ),
            }
        }
        "DCC_RemoveAllMessageReactions" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            if !snowflake_ok(&channel_id) || !snowflake_ok(&message_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Delete,
                format!("/channels/{channel_id}/messages/{message_id}/reactions"),
                None,
                3,
                &call.string(2),
                no_done(),
            )
        }
        "DCC_FetchMessageReactions" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            let Some(segment) = normalize_emoji(&call.string(2)) else {
                return 0;
            };
            let reaction_type = call.cell(3);
            let after = call.string(4);
            let limit = call.cell(5);
            if !snowflake_ok(&channel_id)
                || !snowflake_ok(&message_id)
                || !(-1..=1).contains(&reaction_type)
                || !(after.is_empty() || snowflake_ok(&after))
                || !(1..=100).contains(&limit)
            {
                return 0;
            }
            let mut path = format!(
                "/channels/{channel_id}/messages/{message_id}/reactions/{segment}?limit={limit}"
            );
            if reaction_type != -1 {
                path.push_str(&format!("&type={reaction_type}"));
            }
            if !after.is_empty() {
                path.push_str(&format!("&after={after}"));
            }
            queue(
                call,
                &host,
                state,
                Method::Get,
                path,
                None,
                6,
                "",
                no_done(),
            )
        }
        "DCC_FetchPollAnswerVoters" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            let answer_id = call.cell(2);
            let after = call.string(3);
            let limit = call.cell(4);
            if !snowflake_ok(&channel_id)
                || !snowflake_ok(&message_id)
                || !(1..=10).contains(&answer_id)
                || !(after.is_empty() || snowflake_ok(&after))
                || !(1..=100).contains(&limit)
            {
                return 0;
            }
            let mut path = format!(
                "/channels/{channel_id}/polls/{message_id}/answers/{answer_id}?limit={limit}"
            );
            if !after.is_empty() {
                path.push_str(&format!("&after={after}"));
            }
            queue(
                call,
                &host,
                state,
                Method::Get,
                path,
                None,
                5,
                "",
                no_done(),
            )
        }
        "DCC_EndPoll" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            if !snowflake_ok(&channel_id) || !snowflake_ok(&message_id) {
                return 0;
            }
            queue(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{channel_id}/polls/{message_id}/expire"),
                None,
                2,
                "",
                on_message_refresh(),
            )
        }
        "DCC_SearchGuildMessages" => {
            let guild_id = call.string(0);
            let content = call.string(1);
            let author_id = call.string(2);
            let channel_id = call.string(3);
            let limit = call.cell(4);
            let offset = call.cell(5);
            if !snowflake_ok(&guild_id)
                || !text_ok(&content, 1024, true)
                || !(author_id.is_empty() || snowflake_ok(&author_id))
                || !(channel_id.is_empty() || snowflake_ok(&channel_id))
                || !(1..=25).contains(&limit)
                || !(0..=9975).contains(&offset)
                || (content.is_empty() && author_id.is_empty() && channel_id.is_empty())
            {
                return 0;
            }
            let mut pairs: Vec<String> = Vec::new();
            if !content.is_empty() {
                pairs.push(format!("content={}", url_encode_query(&content)));
            }
            if !author_id.is_empty() {
                pairs.push(format!("author_id={author_id}"));
            }
            if !channel_id.is_empty() {
                pairs.push(format!("channel_id={channel_id}"));
            }
            pairs.push(format!("limit={limit}"));
            if offset != 0 {
                pairs.push(format!("offset={offset}"));
            }
            queue(
                call,
                &host,
                state,
                Method::Get,
                format!("/guilds/{guild_id}/messages/search?{}", pairs.join("&")),
                None,
                6,
                "",
                no_done(),
            )
        }

        // -- Message: Full (options_json) ----------------------------------
        "DCC_SendMessageFull" => {
            let channel_id = call.string(0);
            let mut content = call.string(1);
            let Some(mut options) = parse_options_object(&call.string(2), true) else {
                return 0;
            };
            if !snowflake_ok(&channel_id)
                || !keys_allowed(
                    &options,
                    &[
                        "content",
                        "embeds",
                        "components",
                        "allowed_mentions",
                        "message_reference",
                        "sticker_ids",
                        "flags",
                        "tts",
                        "nonce",
                        "enforce_nonce",
                        "thread_name",
                        "applied_tags",
                        "soundboard_sound_id",
                        "soundboard_source_guild_id",
                        "poll",
                        "shared_client_theme",
                        "files",
                        "attachments",
                    ],
                )
            {
                return 0;
            }
            if let Some(option_content) = options.remove("content") {
                if !option_content.is_null() && !option_content.is_string() {
                    return 0;
                }
                let option_content = option_content.as_str().unwrap_or("");
                if !content.is_empty() && !option_content.is_empty() && content != option_content {
                    return 0;
                }
                if content.is_empty() {
                    content = option_content.to_string();
                }
            }
            if !text_ok(&content, 2000, true) {
                return 0;
            }
            let Some((specs, attachments_present)) = parse_attachment_specs(&options, false) else {
                return 0;
            };
            options.remove("files");
            options.remove("attachments");
            if !validate_send_full_options(&mut options, &specs) {
                return 0;
            }
            let has_body = !content.is_empty()
                || options
                    .get("embeds")
                    .and_then(Json::as_array)
                    .is_some_and(|a| !a.is_empty())
                || options
                    .get("components")
                    .and_then(Json::as_array)
                    .is_some_and(|a| !a.is_empty())
                || options
                    .get("sticker_ids")
                    .and_then(Json::as_array)
                    .is_some_and(|a| !a.is_empty())
                || options.contains_key("poll")
                || options.contains_key("message_reference")
                || options.contains_key("soundboard_sound_id")
                || !specs.is_empty();
            if !has_body {
                return 0;
            }
            let mut payload = options;
            if !content.is_empty() {
                payload.insert("content".into(), json!(content));
            }
            queue_full_message(
                call,
                &host,
                state,
                Method::Post,
                format!("/channels/{channel_id}/messages"),
                payload,
                &specs,
                attachments_present,
                3,
            )
        }
        "DCC_EditMessageFull" => {
            let channel_id = call.string(0);
            let message_id = call.string(1);
            let Some(mut options) = parse_options_object(&call.string(2), false) else {
                return 0;
            };
            if !snowflake_ok(&channel_id)
                || !snowflake_ok(&message_id)
                || !keys_allowed(
                    &options,
                    &[
                        "content",
                        "embeds",
                        "components",
                        "allowed_mentions",
                        "flags",
                        "files",
                        "attachments",
                    ],
                )
            {
                return 0;
            }
            if let Some(content) = options.get("content") {
                if !content.is_null() && !content.as_str().is_some_and(|s| text_ok(s, 2000, true)) {
                    return 0;
                }
            }
            for (key, max) in [("embeds", 10), ("components", 40)] {
                if let Some(value) = options.get(key) {
                    if !value.is_null() && !object_array_ok(value, max) {
                        return 0;
                    }
                }
            }
            if let Some(mentions) = options.get("allowed_mentions") {
                if parse_allowed_mentions(&mentions.to_string()).is_none() {
                    return 0;
                }
            }
            if let Some(flags) = options.get("flags") {
                if !json_int_in(flags, 0, 1 << 2)
                    || flags.as_i64().is_some_and(|f| f & !(1 << 2) != 0)
                {
                    return 0;
                }
            }
            let Some((specs, attachments_present)) = parse_attachment_specs(&options, true) else {
                return 0;
            };
            options.remove("files");
            options.remove("attachments");
            if options.is_empty() && !attachments_present {
                return 0;
            }
            queue_full_message(
                call,
                &host,
                state,
                Method::Patch,
                format!("/channels/{channel_id}/messages/{message_id}"),
                options,
                &specs,
                attachments_present,
                3,
            )
        }
        "DCC_SearchGuildMessagesEx" => {
            let guild_id = call.string(0);
            let Some(mut options) = parse_options_object(&call.string(1), false) else {
                return 0;
            };
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            let Some(path) = build_search_ex_path(&guild_id, &mut options) else {
                return 0;
            };
            queue(
                call,
                &host,
                state,
                Method::Get,
                path,
                None,
                2,
                "",
                no_done(),
            )
        }
        _ => 0,
    }
}

/// Validasi options `DCC_SendMessageFull` di luar content/attachment
/// (`DCC_SendMessageFull` C++). `options` dinormalisasi di tempat
/// (sticker_ids/applied_tags jadi array).
fn validate_send_full_options(options: &mut Map<String, Json>, specs: &[AttachmentSpec]) -> bool {
    if let Some(embeds) = options.get("embeds") {
        if !object_array_ok(embeds, 10) {
            return false;
        }
    }
    if let Some(components) = options.get("components") {
        if !object_array_ok(components, 40) {
            return false;
        }
    }
    if let Some(mentions) = options.get("allowed_mentions") {
        if parse_allowed_mentions(&mentions.to_string()).is_none() {
            return false;
        }
    }
    if let Some(reference) = options.get("message_reference") {
        let Some(reference) = reference.as_object() else {
            return false;
        };
        if !keys_allowed(
            reference,
            &[
                "message_id",
                "channel_id",
                "guild_id",
                "fail_if_not_exists",
                "type",
            ],
        ) || !reference
            .get("message_id")
            .and_then(Json::as_str)
            .is_some_and(snowflake_ok)
        {
            return false;
        }
        for key in ["channel_id", "guild_id"] {
            if let Some(v) = reference.get(key) {
                if !v.as_str().is_some_and(snowflake_ok) {
                    return false;
                }
            }
        }
        if let Some(v) = reference.get("fail_if_not_exists") {
            if !v.is_boolean() {
                return false;
            }
        }
        if let Some(v) = reference.get("type") {
            if !json_int_in(v, 0, 1) {
                return false;
            }
        }
    }
    if let Some(stickers) = options.get_mut("sticker_ids") {
        if !normalise_snowflake_list(stickers, 3) {
            return false;
        }
    }
    let flags_mask: i64 = (1 << 2) | (1 << 12) | (1 << 13) | (1 << 15);
    let mut flags: i64 = 0;
    if let Some(value) = options.get("flags") {
        if !json_int_in(value, 0, flags_mask) {
            return false;
        }
        flags = value.as_i64().unwrap_or(0);
        if flags & !flags_mask != 0 {
            return false;
        }
    }
    if let Some(tts) = options.get("tts") {
        if !tts.is_boolean() {
            return false;
        }
    }
    if let Some(nonce) = options.get("nonce") {
        let ok = nonce
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= 25 && !has_control_chars(s))
            || nonce.is_i64()
            || nonce.is_u64();
        if !ok {
            return false;
        }
    }
    if let Some(enforce) = options.get("enforce_nonce") {
        if !enforce.is_boolean() {
            return false;
        }
        if enforce.as_bool() == Some(true) && !options.contains_key("nonce") {
            return false;
        }
    }
    if let Some(thread_name) = options.get("thread_name") {
        if !thread_name.as_str().is_some_and(|s| text_ok(s, 100, false)) {
            return false;
        }
    }
    if options.contains_key("applied_tags") {
        if !options.contains_key("thread_name") {
            return false;
        }
        let tags = options.get_mut("applied_tags").expect("dicek contains");
        if !normalise_snowflake_list(tags, 5) {
            return false;
        }
    }
    for key in ["soundboard_sound_id", "soundboard_source_guild_id"] {
        if let Some(v) = options.get(key) {
            if !v.as_str().is_some_and(snowflake_ok) {
                return false;
            }
        }
    }
    if options.contains_key("soundboard_source_guild_id")
        && !options.contains_key("soundboard_sound_id")
    {
        return false;
    }
    if let Some(poll) = options.get("poll") {
        if !poll.is_object() {
            return false;
        }
    }
    if let Some(theme) = options.get("shared_client_theme") {
        if !theme.is_object() {
            return false;
        }
    }
    if flags & (1 << 13) != 0 {
        let voice_ready = specs.iter().any(|spec| {
            spec.metadata.contains_key("duration_secs") && spec.metadata.contains_key("waveform")
        });
        if !voice_ready {
            return false;
        }
    }
    true
}

/// Kirim Full: JSON biasa bila tidak ada upload, multipart bila ada
/// (`QueueFullMessage` C++). File gagal baca = callback status 0.
#[allow(clippy::too_many_arguments)]
fn queue_full_message(
    call: &NativeCall,
    host: &Host,
    state: &Shared,
    method: Method,
    path: String,
    mut payload: Map<String, Json>,
    specs: &[AttachmentSpec],
    attachments_present: bool,
    cb_idx: usize,
) -> i32 {
    if attachments_present {
        payload.insert("attachments".into(), attachment_metadata(specs));
    }
    let payload = Json::Object(payload);
    if specs.iter().all(|spec| !spec.keep_id.is_empty()) {
        return queue(
            call,
            host,
            state,
            method,
            path,
            Some(payload),
            cb_idx,
            "",
            on_message_refresh(),
        );
    }
    if extra_for(call, cb_idx).is_none() {
        return 0;
    }
    let mut parts = Vec::new();
    let mut total = 0usize;
    let mut upload_index = 0;
    for spec in specs {
        if !spec.keep_id.is_empty() {
            continue;
        }
        let Some(data) = read_upload_file(&spec.file_path) else {
            return deliver_status_zero(call, host, cb_idx);
        };
        total += data.len();
        if total > 25 * 1024 * 1024 - 64 * 1024 {
            return deliver_status_zero(call, host, cb_idx);
        }
        parts.push(MultipartPart::file(
            format!("files[{upload_index}]"),
            spec.filename.clone(),
            Some(spec.content_type.clone()),
            data,
        ));
        upload_index += 1;
    }
    queue_multipart(
        call,
        host,
        state,
        method,
        path,
        payload,
        parts,
        cb_idx,
        on_message_refresh(),
    )
}

/// Path search Ex dari options (`DCC_SearchGuildMessagesEx` C++).
fn build_search_ex_path(guild_id: &str, options: &mut Map<String, Json>) -> Option<String> {
    if !keys_allowed(
        options,
        &[
            "content",
            "author_id",
            "channel_id",
            "mentions",
            "mention_everyone",
            "has",
            "embed_type",
            "link_hostname",
            "embed_provider",
            "attachment_filename",
            "attachment_extension",
            "author_type",
            "pinned",
            "include_nsfw",
            "min_id",
            "max_id",
            "sort_by",
            "sort_order",
            "offset",
            "limit",
            "slop",
        ],
    ) {
        return None;
    }
    let mut pairs: Vec<String> = Vec::new();
    let mut any_filter = false;
    if let Some(content) = options.get("content") {
        let content = content.as_str()?;
        if !text_ok(content, 1024, false) {
            return None;
        }
        pairs.push(format!("content={}", url_encode_query(content)));
        any_filter = true;
    }
    for key in ["author_id", "channel_id", "mentions"] {
        if let Some(value) = options.get_mut(key) {
            if !normalise_snowflake_list(value, 100)
                || value.as_array().is_some_and(|a| a.is_empty())
            {
                return None;
            }
            for entry in value.as_array().expect("dinormalisasi") {
                pairs.push(format!("{key}={}", entry.as_str().expect("snowflake")));
            }
            any_filter = true;
        }
    }
    for key in ["mention_everyone", "pinned", "include_nsfw"] {
        if let Some(value) = options.get(key) {
            let flag = value.as_bool()?;
            pairs.push(format!("{key}={flag}"));
            if key != "include_nsfw" {
                any_filter = true;
            }
        }
    }
    // Daftar string berulang dengan whitelist opsional + negasi `-`.
    let string_lists: [(&str, usize, usize, &[&str], bool); 7] = [
        (
            "has",
            20,
            32,
            &[
                "link", "embed", "file", "image", "video", "sound", "sticker", "poll", "snapshot",
            ],
            true,
        ),
        (
            "embed_type",
            20,
            32,
            &["image", "video", "gif", "sound", "article"],
            true,
        ),
        ("author_type", 20, 32, &["user", "bot", "webhook"], true),
        ("link_hostname", 100, 255, &[], false),
        ("embed_provider", 100, 256, &[], false),
        ("attachment_filename", 100, 1024, &[], false),
        ("attachment_extension", 100, 32, &[], false),
    ];
    for (key, max_count, max_len, allowed, allow_negation) in string_lists {
        let Some(value) = options.get(key) else {
            continue;
        };
        let values: Vec<String> = if let Some(single) = value.as_str() {
            vec![single.to_string()]
        } else if let Some(arr) = value.as_array() {
            let mut values = Vec::new();
            for entry in arr {
                values.push(entry.as_str()?.to_string());
            }
            values
        } else {
            return None;
        };
        if values.is_empty() || values.len() > max_count {
            return None;
        }
        for text in &values {
            if text.is_empty() || text.len() > max_len || has_control_chars(text) {
                return None;
            }
            if !allowed.is_empty() {
                let bare = if allow_negation {
                    text.strip_prefix('-').unwrap_or(text)
                } else {
                    text
                };
                if !allowed.contains(&bare) {
                    return None;
                }
            }
            pairs.push(format!("{key}={}", url_encode_query(text)));
            any_filter = true;
        }
    }
    for key in ["min_id", "max_id"] {
        if let Some(value) = options.get(key) {
            let id = value.as_str()?;
            if !snowflake_ok(id) {
                return None;
            }
            pairs.push(format!("{key}={id}"));
            any_filter = true;
        }
    }
    if let Some(sort_by) = options.get("sort_by") {
        let sort_by = sort_by.as_str()?;
        if sort_by != "timestamp" && sort_by != "relevance" {
            return None;
        }
        pairs.push(format!("sort_by={sort_by}"));
    }
    if let Some(sort_order) = options.get("sort_order") {
        let sort_order = sort_order.as_str()?;
        if sort_order != "asc" && sort_order != "desc" {
            return None;
        }
        pairs.push(format!("sort_order={sort_order}"));
    }
    let limit = match options.get("limit") {
        None => 25,
        Some(v) if json_int_in(v, 1, 25) => v.as_i64()?,
        Some(_) => return None,
    };
    let offset = match options.get("offset") {
        None => 0,
        Some(v) if json_int_in(v, 0, 9975) => v.as_i64()?,
        Some(_) => return None,
    };
    let slop = match options.get("slop") {
        None => -1,
        Some(v) if json_int_in(v, 0, 100) => v.as_i64()?,
        Some(_) => return None,
    };
    if !any_filter {
        return None;
    }
    pairs.push(format!("limit={limit}"));
    if offset != 0 {
        pairs.push(format!("offset={offset}"));
    }
    if slop != -1 {
        pairs.push(format!("slop={slop}"));
    }
    Some(format!(
        "/guilds/{guild_id}/messages/search?{}",
        pairs.join("&")
    ))
}

/// Daftarkan semua 135 native channel + message.
pub fn register(host: &Host, state: &Shared) -> Result<(), String> {
    for (name, sig) in NATIVES {
        reg(host, name, sig, state, move |call, state| {
            dispatch(name, call, state)
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Nama native channel+message persis QA-LEDGER.md (82 + 53).
    const LEDGER_NAMES: &[&str] = &[
        "DCC_FindChannelByName",
        "DCC_FindChannelById",
        "DCC_GetChannelId",
        "DCC_GetChannelType",
        "DCC_GetChannelGuild",
        "DCC_GetChannelName",
        "DCC_GetChannelTopic",
        "DCC_GetChannelPosition",
        "DCC_IsChannelNsfw",
        "DCC_GetChannelParentCategory",
        "DCC_SetChannelName",
        "DCC_SetChannelTopic",
        "DCC_SetChannelPosition",
        "DCC_SetChannelNsfw",
        "DCC_SetChannelParentCategory",
        "DCC_DeleteChannel",
        "DCC_GetGuildChannel",
        "DCC_GetGuildChannelCount",
        "DCC_CreateGuildChannel",
        "DCC_GetCreatedGuildChannel",
        "DCC_CreatePrivateChannel",
        "DCC_GetCreatedPrivateChannel",
        "DCC_FetchGuildChannels",
        "DCC_FetchGuildActiveThreads",
        "DCC_FetchChannel",
        "DCC_ModifyChannel",
        "DCC_ModifyThread",
        "DCC_ModifyForumChannel",
        "DCC_DeleteChannelEx",
        "DCC_PutChannelPermissionOverwrite",
        "DCC_DeleteChannelPermissionOverwrite",
        "DCC_GetChannelInvites",
        "DCC_CreateChannelInvite",
        "DCC_FollowAnnouncementChannel",
        "DCC_TriggerChannelTyping",
        "DCC_AddGroupDmRecipient",
        "DCC_RemoveGroupDmRecipient",
        "DCC_ModifyGuildChannelPositions",
        "DCC_SetVoiceChannelStatus",
        "DCC_CreateThreadFromMessage",
        "DCC_CreateThread",
        "DCC_CreateForumThread",
        "DCC_JoinThread",
        "DCC_LeaveThread",
        "DCC_AddThreadMember",
        "DCC_RemoveThreadMember",
        "DCC_GetThreadMember",
        "DCC_ListThreadMembers",
        "DCC_ListPublicArchivedThreads",
        "DCC_ListPrivateArchivedThreads",
        "DCC_ListJoinedPrivateArchivedThreads",
        "DCC_ListActiveGuildThreads",
        "DCC_CreateStageInstance",
        "DCC_GetStageInstance",
        "DCC_ModifyStageInstance",
        "DCC_DeleteStageInstance",
        "DCC_GetCreatedChannel",
        "DCC_GetChannelBitrate",
        "DCC_GetChannelUserLimit",
        "DCC_GetChannelRateLimitPerUser",
        "DCC_GetChannelFlags",
        "DCC_IsChannelArchived",
        "DCC_IsChannelLocked",
        "DCC_GetChannelOwnerId",
        "DCC_GetChannelParentId",
        "DCC_GetStageInstanceTopic",
        "DCC_GetStageInstancePrivacyLevel",
        "DCC_CreateDMChannel",
        "DCC_CreateGroupDMChannel",
        "DCC_AddGroupDMRecipient",
        "DCC_RemoveGroupDMRecipient",
        "DCC_RequestChannelInfo",
        "DCC_CreateGuildChannelEx",
        "DCC_ModifyChannelEx",
        "DCC_FetchChannelMemberPermissions",
        "DCC_FetchChannelRolePermissions",
        "DCC_GetCachedVoiceServerEndpoint",
        "DCC_GetCachedVoiceChannelStatus",
        "DCC_GetCachedVoiceChannelStartTime",
        "DCC_GetCachedVoiceChannelId",
        "DCC_GetCachedVoiceStateFlags",
        "DCC_GetCachedVoiceRequestToSpeak",
        "DCC_SendChannelMessage",
        "DCC_SendChannelMessageEx",
        "DCC_GetMessageId",
        "DCC_GetMessageChannel",
        "DCC_GetMessageAuthor",
        "DCC_GetMessageContent",
        "DCC_IsMessageTts",
        "DCC_IsMessageMentioningEveryone",
        "DCC_GetMessageUserMentionCount",
        "DCC_GetMessageUserMention",
        "DCC_GetMessageRoleMentionCount",
        "DCC_GetMessageRoleMention",
        "DCC_DeleteMessage",
        "DCC_GetCreatedMessage",
        "DCC_DeleteInternalMessage",
        "DCC_EditMessage",
        "DCC_SetMessagePersistent",
        "DCC_CacheChannelMessage",
        "DCC_SendChannelEmbedMessage",
        "DCC_CreateReaction",
        "DCC_DeleteMessageReaction",
        "DCC_FetchMessage",
        "DCC_FetchChannelMessages",
        "DCC_SendMessageEx",
        "DCC_SendMessageWithAttachment",
        "DCC_CreatePollMessage",
        "DCC_EditMessageById",
        "DCC_DeleteMessageById",
        "DCC_BulkDeleteMessages",
        "DCC_CrosspostMessage",
        "DCC_PinMessage",
        "DCC_UnpinMessage",
        "DCC_FetchChannelPins",
        "DCC_AddMessageReaction",
        "DCC_RemoveOwnMessageReaction",
        "DCC_RemoveUserMessageReaction",
        "DCC_RemoveMessageEmojiReactions",
        "DCC_RemoveAllMessageReactions",
        "DCC_FetchMessageReactions",
        "DCC_FetchPollAnswerVoters",
        "DCC_EndPoll",
        "DCC_GetMessageType",
        "DCC_IsMessagePinned",
        "DCC_GetMessageTimestamp",
        "DCC_GetMessageEditedTimestamp",
        "DCC_GetMessageFlags",
        "DCC_GetMessageAttachmentCount",
        "DCC_GetMessageEmbedCount",
        "DCC_HasMessagePoll",
        "DCC_SearchGuildMessages",
        "DCC_SendMessageFull",
        "DCC_EditMessageFull",
        "DCC_SearchGuildMessagesEx",
    ];

    #[test]
    fn hitungan_135_cocok_ledger() {
        assert_eq!(LEDGER_NAMES.len(), 135);
        assert_eq!(NATIVES.len(), 135);
        // 82 channel pertama, 53 message sesudahnya (urutan ledger).
        assert_eq!(NATIVES[81].0, "DCC_GetCachedVoiceRequestToSpeak");
        assert_eq!(NATIVES[82].0, "DCC_SendChannelMessage");
        let table: Vec<&str> = NATIVES.iter().map(|(name, _)| *name).collect();
        assert_eq!(table, LEDGER_NAMES);
        let unique: HashSet<&str> = table.iter().copied().collect();
        assert_eq!(unique.len(), 135);
        // Signature hanya token ABI dikenal, `v` hanya di akhir.
        for (name, sig) in NATIVES {
            for (i, ch) in sig.chars().enumerate() {
                assert!(
                    matches!(ch, 'i' | 'f' | 's' | 'S' | 'a' | 'A' | 'r' | 'v'),
                    "{name} sig {sig} token {ch} tidak dikenal"
                );
                if ch == 'v' {
                    assert_eq!(i, sig.len() - 1, "{name} v bukan terakhir");
                }
            }
        }
    }

    #[test]
    fn getter_fixture_cache() {
        let mut cache = Cache::new();
        let guild = cache.upsert_guild(&json!({
            "id": "111111111111111111",
            "name": "Guild Uji",
        }));
        assert_ne!(guild, 0);
        let channel = cache.upsert_channel(
            &json!({
                "id": "222222222222222222",
                "guild_id": "111111111111111111",
                "type": 0,
                "name": "umum",
                "topic": "topik uji",
                "position": 3,
                "nsfw": true,
                "parent_id": "333333333333333333",
                "rate_limit_per_user": 5,
            }),
            guild,
        );
        assert_ne!(channel, 0);
        let category = cache.upsert_channel(
            &json!({
                "id": "333333333333333333",
                "guild_id": "111111111111111111",
                "type": 4,
                "name": "Kategori",
            }),
            guild,
        );
        assert_eq!(
            channel_string(&cache, channel, "id").as_deref(),
            Some("222222222222222222")
        );
        assert_eq!(
            channel_string(&cache, channel, "name").as_deref(),
            Some("umum")
        );
        assert_eq!(
            channel_string(&cache, channel, "topic").as_deref(),
            Some("topik uji")
        );
        assert_eq!(channel_int(&cache, channel, "type"), Some(0));
        assert_eq!(channel_int(&cache, channel, "guild"), Some(guild));
        assert_eq!(channel_int(&cache, channel, "position"), Some(3));
        assert_eq!(channel_int(&cache, channel, "nsfw"), Some(1));
        assert_eq!(channel_int(&cache, channel, "parent"), Some(category));
        assert_eq!(channel_int(&cache, channel, "rate_limit"), Some(5));
        // Handle invalid -> None (native return 0).
        assert_eq!(channel_string(&cache, 9999, "name"), None);
        assert_eq!(channel_int(&cache, 0, "type"), None);

        // Role mention hanya terhitung bila role-nya ter-cache (C++).
        let role = cache.upsert_role(
            &json!({ "id": "777777777777777777", "name": "disebut" }),
            guild,
        );
        assert_ne!(role, 0);
        let message = cache.add_message(&json!({
            "id": "444444444444444444",
            "channel_id": "222222222222222222",
            "guild_id": "111111111111111111",
            "author": { "id": "555555555555555555", "username": "penguji" },
            "content": "halo dunia",
            "tts": false,
            "mention_everyone": true,
            "mentions": [{ "id": "666666666666666666", "username": "disebut" }],
            "mention_roles": ["777777777777777777"],
            "type": 0,
            "pinned": true,
            "flags": 4,
            "timestamp": "2026-12-27T16:00:00.000000+00:00",
            "edited_timestamp": null,
            "attachments": [{ "id": "888888888888888888" }],
            "embeds": [],
        }));
        assert_ne!(message, 0);
        assert_eq!(
            message_string(&cache, message, "content").as_deref(),
            Some("halo dunia")
        );
        assert_eq!(message_int(&cache, message, "channel"), Some(channel));
        assert_ne!(message_int(&cache, message, "author"), Some(0));
        assert_eq!(message_int(&cache, message, "tts"), Some(0));
        assert_eq!(message_int(&cache, message, "mention_everyone"), Some(1));
        assert_eq!(message_int(&cache, message, "user_mention_count"), Some(1));
        assert_eq!(message_int(&cache, message, "role_mention_count"), Some(1));
        assert_eq!(message_int(&cache, message, "pinned"), Some(1));
        assert_eq!(message_int(&cache, message, "flags"), Some(4));
        assert_eq!(message_int(&cache, message, "attachment_count"), Some(1));
        assert_eq!(message_int(&cache, message, "embed_count"), Some(0));
        assert_eq!(message_int(&cache, message, "has_poll"), Some(0));
        assert_eq!(message_string(&cache, 9999, "content"), None);
    }

    #[test]
    fn payload_builder_modify_channel() {
        let body = build_modify_channel("nama-baru", "", 1, 10, "0", 2, -1, -1, -1).expect("valid");
        assert_eq!(
            body,
            json!({
                "name": "nama-baru",
                "nsfw": true,
                "rate_limit_per_user": 10,
                "parent_id": null,
                "position": 2,
            })
        );
        // Semua sentinel = tidak ada yang diubah.
        assert!(build_modify_channel("", "", -1, -1, "", -1, -1, -1, -1).is_none());
        // Tri-state / range / parent invalid.
        assert!(build_modify_channel("x", "", 2, -1, "", -1, -1, -1, -1).is_none());
        assert!(build_modify_channel("", "", -1, 21601, "", -1, -1, -1, -1).is_none());
        assert!(build_modify_channel("", "", -1, -1, "bukan-id", -1, -1, -1, -1).is_none());
        assert!(build_modify_channel("", "", -1, -1, "", -1, 100, -1, -1).is_none());
    }

    #[test]
    fn payload_builder_send_message() {
        let (mentions, stickers) = validate_send_common(
            "halo <@555555555555555555>",
            "444444444444444444",
            r#"{"parse":[],"users":["555555555555555555"],"replied_user":false}"#,
            "999999999999999999",
            4096,
            false,
        )
        .expect("valid");
        let payload = build_send_payload(
            "222222222222222222",
            "halo <@555555555555555555>",
            "444444444444444444",
            true,
            &mentions,
            &stickers,
            4096,
            false,
        );
        assert_eq!(
            payload,
            json!({
                "content": "halo <@555555555555555555>",
                "flags": 4096,
                "message_reference": {
                    "message_id": "444444444444444444",
                    "channel_id": "222222222222222222",
                    "fail_if_not_exists": true,
                },
                "allowed_mentions": {
                    "parse": [],
                    "users": ["555555555555555555"],
                    "replied_user": false,
                },
                "sticker_ids": ["999999999999999999"],
            })
        );
        // Kosong tanpa sticker/attachment ditolak; flags asing ditolak.
        assert!(validate_send_common("", "", "", "", 0, false).is_none());
        assert!(validate_send_common("x", "", "", "", 64, false).is_none());
        assert!(validate_send_common("x", "", r#"{"parse":["semua"]}"#, "", 0, false).is_none());
        // Embed + component payload bentuk Discord v10.
        let embed = json!({ "title": "Judul", "description": "Isi", "color": 65280 });
        let row = json!({
            "type": 1,
            "components": [{
                "type": 2, "style": 1, "label": "Klik", "custom_id": "klik_1"
            }]
        });
        let mut body = Map::new();
        body.insert("content".into(), json!("lihat ini"));
        body.insert("embeds".into(), json!([embed]));
        body.insert("components".into(), json!([row]));
        let body = Json::Object(body);
        assert_eq!(body["embeds"][0]["title"], json!("Judul"));
        assert_eq!(body["components"][0]["type"], json!(1));
        assert_eq!(
            body["components"][0]["components"][0]["custom_id"],
            json!("klik_1")
        );
    }

    #[test]
    fn payload_builder_positions_dan_options() {
        let body = build_positions(
            "222222222222222222:0,333333333333333333:1:444444444444444444:1,555555555555555555:2:0",
        )
        .expect("valid");
        assert_eq!(
            body,
            json!([
                { "id": "222222222222222222", "position": 0 },
                {
                    "id": "333333333333333333",
                    "position": 1,
                    "parent_id": "444444444444444444",
                    "lock_permissions": true
                },
                { "id": "555555555555555555", "position": 2, "parent_id": null },
            ])
        );
        assert!(build_positions("").is_none());
        assert!(build_positions("bukan-id:0").is_none());
        assert!(build_positions("222222222222222222:10001").is_none());

        let options = parse_options_object(
            r#"{"name":"forum","type":15,"available_tags":[{"name":"umum"}],
                "default_reaction_emoji":{"emoji_name":"🔥"}}"#,
            false,
        )
        .expect("objek");
        assert!(validate_channel_options(&options, true));
        let bad = parse_options_object(r#"{"name":"x","type":1}"#, false).expect("objek");
        assert!(!validate_channel_options(&bad, true));
        let bad = parse_options_object(r#"{"name":"x","asing":1}"#, false).expect("objek");
        assert!(!validate_channel_options(&bad, true));
        // Modify thread lewat options: archived + applied_tags.
        let modify = parse_options_object(
            r#"{"archived":true,"applied_tags":["222222222222222222"]}"#,
            false,
        )
        .expect("objek");
        assert!(validate_channel_options(&modify, false));
        assert!(!validate_channel_options(&modify, true));
    }

    #[test]
    fn validasi_emoji_dan_search_ex() {
        assert_eq!(
            normalize_emoji("<:pepe:123456789012345678>").as_deref(),
            Some("pepe%3A123456789012345678")
        );
        assert_eq!(normalize_emoji("🔥").as_deref(), Some("%F0%9F%94%A5"));
        assert!(normalize_emoji("x:123").is_none());
        assert!(normalize_emoji("").is_none());
        assert!(normalize_emoji("a/b").is_none());

        let mut options = parse_options_object(
            r#"{"content":"halo dunia","author_id":"555555555555555555",
                "has":["link","-embed"],"limit":10}"#,
            false,
        )
        .expect("objek");
        let path = build_search_ex_path("111111111111111111", &mut options).expect("valid");
        assert_eq!(
            path,
            "/guilds/111111111111111111/messages/search?content=halo%20dunia\
             &author_id=555555555555555555&has=link&has=-embed&limit=10"
        );
        let mut no_filter = parse_options_object(r#"{"limit":10}"#, false).expect("objek");
        assert!(build_search_ex_path("111111111111111111", &mut no_filter).is_none());
    }

    #[test]
    fn antrean_channel_info() {
        // Bersihkan sisa test lain (statis proses).
        let _ = take_pending_channel_info_requests();
        PENDING_CHANNEL_INFO
            .lock()
            .unwrap()
            .push(("111111111111111111".to_string(), vec!["status".to_string()]));
        let taken = take_pending_channel_info_requests();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].0, "111111111111111111");
        assert!(take_pending_channel_info_requests().is_empty());
        // Payload op 43 persis gateway.rs/C++.
        let payload = channel_info_payload(
            "111111111111111111",
            &["status".to_string(), "voice_start_time".to_string()],
        );
        assert_eq!(payload["op"], 43);
        assert_eq!(payload["d"]["guild_id"], "111111111111111111");
        assert_eq!(payload["d"]["fields"][0], "status");
        assert_eq!(payload["d"]["fields"][1], "voice_start_time");
    }
}
