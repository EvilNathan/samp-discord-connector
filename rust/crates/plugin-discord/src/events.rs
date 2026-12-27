//! Dispatch gateway -> cache + forward Pawn `DCC_On*` (Fase 8 P2,
//! slice forwards). Satu-satunya pintu masuknya [`dispatch_event`],
//! dipanggil transport di main thread untuk tiap
//! [`GatewayAction::Dispatch`](crate::gateway::GatewayAction::Dispatch).
//!
//! # Pemetaan dan urutan (bukti C++ samp-discord-api Farhan)
//!
//! 79 varian typed [`GatewayEvent`] dipetakan ke 83 forward ledger
//! ([`FORWARD_NAMES`]); beberapa dispatch menyalakan lebih dari satu
//! forward, persis handler multimap C++:
//!
//! - `MESSAGE_DELETE`/`MESSAGE_REACTION_*`: forward legacy (hanya
//!   bila message/user ter-cache) dulu, lalu varian `Ex` yang selalu
//!   menyala membawa snowflake.
//! - `VOICE_STATE_UPDATE`: `DCC_OnGuildMemberVoiceUpdate` (handler
//!   Guild, hanya bila guild/user/channel ter-cache) lalu
//!   `DCC_OnVoiceStateUpdate` (handler User, selalu bila `user_id`
//!   valid).
//! - `PRESENCE_UPDATE`: `DCC_OnGuildMemberUpdate` (Guild, ter-cache
//!   saja) lalu `DCC_OnPresenceUpdate` (User, selalu), catatan
//!   presence cache sesudah keduanya (handler WebSocket terdaftar
//!   terakhir di C++).
//! - `GUILD_MEMBERS_CHUNK`: isi cache member, `DCC_OnGuildMembersChunk`,
//!   simpan `presences[]`, lalu `DCC_OnGuildMembersChunkEx` (getter
//!   presence sudah menjawab di dalam forward Ex).
//! - `INTERACTION_CREATE`: `DCC_OnInteractionCreate` generik dulu
//!   untuk semua type yang disurface (2/3/4/5; parameter terakhir
//!   `command_name` untuk type 2/4, `custom_id` untuk type 3/5),
//!   baru spesifiknya: callback command ter-cache (type 2, nama
//!   bebas dari `DCC_CreateCommand`), `DCC_OnAutocomplete` (type 4),
//!   atau `DCC_OnInteraction` (type 3/5). Type 2 dengan auto-defer
//!   menyala mengirim REST defer `{"type":5}` sebelum forward dan
//!   interaction ditandai `responded`.
//! - Forward typed selalu sebelum `DCC_OnRawGatewayEvent`; hook raw
//!   hanya bila `raw_enabled` (config `discord_raw_gateway_events 1`)
//!   dan menyala juga untuk event `Unknown`. Payload raw adalah objek
//!   `d` apa adanya dipotong 64 KiB (prefix JSON, bukan JSON valid
//!   bila terpotong) — sama seperti C++, termasuk token interaction/
//!   voice di dalamnya; itu sebabnya opt-in.
//! - `VOICE_SERVER_UPDATE`: token voice hanya diteruskan bila
//!   `expose_voice_token` (config `discord_expose_voice_token 1`),
//!   selain itu `""`; token tidak pernah di-cache/di-log di sini.
//!
//! # Semantik cache yang disengaja sama dengan C++
//!
//! - `READY` tidak membuat guild dari stub `guilds[]`; guild awal
//!   yang menyusul lewat `GUILD_CREATE` mengisi cache **tanpa**
//!   `DCC_OnGuildCreate` (jalur lazy-load inisialisasi C++), dan
//!   `GUILD_CREATE` untuk guild yang sudah ter-cache juga tidak
//!   menyalakan forward (hanya emoji/sticker yang di-refresh).
//!   Guild baru sesudah inisialisasi selesai menyalakan forward.
//! - `MESSAGE_CREATE`/`MESSAGE_UPDATE` (payload penuh untuk message
//!   belum ter-cache): message di-cache untuk forward lalu dihapus
//!   sesudahnya kecuali script membuatnya persistent di dalam
//!   forward.
//! - Forward delete (channel/thread/guild/role/member/message)
//!   menyala selagi entri masih ter-cache; penghapusan sesudahnya.
//! - Handler yang di C++ mensyaratkan entri ter-cache (guild update/
//!   delete, member update/remove, role update/delete, legacy
//!   message) diam bila belum ter-cache; handler snowflake fase-2
//!   menyala tanpa cache dengan handle `INVALID_*` (0).
//!
//! Kunci `Inner` tidak pernah dipegang melintasi `call_forward`:
//! script Pawn memanggil native (yang mengunci state yang sama) dari
//! dalam forward. Tiap handler mengunci, menghitung argumen,
//! melepas, menyalakan forward, lalu mengunci lagi untuk cleanup
//! dengan re-resolve (forward bisa saja sudah menghapus entrinya).
//!
//! Penyimpangan kecil yang disengaja (cache lebih lengkap, forward
//! tetap persis): `GUILD_CREATE` juga mencatat `presences[]` ke
//! cache presence member dan `stage_instances[]` ke channel stage,
//! dan `CHANNEL_INFO` tidak mengubah cache (sama seperti C++).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::Mutex;

use samp_plugin_sdk::{ForwardTarget, Host, Value};
use serde_json::{json, Value as Json};

use crate::cache::{
    is_valid_snowflake, voice_state_flag, Invite, MemberPresence, VoiceState, INVALID_CHANNEL_ID,
    INVALID_EMOJI_ID, INVALID_GUILD_ID, INVALID_MESSAGE_ID, INVALID_USER_ID,
};
use crate::ctx::{lock, Shared};
use crate::gateway::GatewayEvent;
use crate::rest::Method;

/// 83 nama forward ledger QA (urutan domain ledger). Test fixture
/// membuktikan dispatch di modul ini menyalakan semuanya.
pub const FORWARD_NAMES: &[&str] = &[
    // channel (17)
    "DCC_OnChannelCreate",
    "DCC_OnChannelUpdate",
    "DCC_OnChannelDelete",
    "DCC_OnThreadCreate",
    "DCC_OnThreadUpdate",
    "DCC_OnThreadDelete",
    "DCC_OnThreadListSync",
    "DCC_OnThreadMemberUpdate",
    "DCC_OnThreadMembersUpdate",
    "DCC_OnStageInstanceCreate",
    "DCC_OnStageInstanceUpdate",
    "DCC_OnStageInstanceDelete",
    "DCC_OnChannelInfo",
    "DCC_OnVoiceServerUpdate",
    "DCC_OnVoiceChannelEffectSend",
    "DCC_OnVoiceChannelStatusUpdate",
    "DCC_OnVoiceChannelStartTimeUpdate",
    // message (11)
    "DCC_OnMessageCreate",
    "DCC_OnMessageDelete",
    "DCC_OnMessageReaction",
    "DCC_OnMessageUpdate",
    "DCC_OnMessageDeleteBulk",
    "DCC_OnChannelPinsUpdate",
    "DCC_OnMessagePollVoteAdd",
    "DCC_OnMessagePollVoteRemove",
    "DCC_OnTypingStart",
    "DCC_OnMessageDeleteEx",
    "DCC_OnMessageReactionEx",
    // user (1)
    "DCC_OnUserUpdate",
    // role (3)
    "DCC_OnGuildRoleCreate",
    "DCC_OnGuildRoleUpdate",
    "DCC_OnGuildRoleDelete",
    // guild (15)
    "DCC_OnGuildCreate",
    "DCC_OnGuildUpdate",
    "DCC_OnGuildDelete",
    "DCC_OnGuildBanAdd",
    "DCC_OnGuildBanRemove",
    "DCC_OnGuildIntegrationsUpdate",
    "DCC_OnIntegrationCreate",
    "DCC_OnIntegrationUpdate",
    "DCC_OnIntegrationDelete",
    "DCC_OnGuildAuditLogEntryCreate",
    "DCC_OnGuildScheduledEventCreate",
    "DCC_OnGuildScheduledEventUpdate",
    "DCC_OnGuildScheduledEventDelete",
    "DCC_OnGuildScheduledEventUserAdd",
    "DCC_OnGuildScheduledEventUserRemove",
    // member (8)
    "DCC_OnGuildMemberAdd",
    "DCC_OnGuildMemberUpdate",
    "DCC_OnGuildMemberVoiceUpdate",
    "DCC_OnGuildMemberRemove",
    "DCC_OnVoiceStateUpdate",
    "DCC_OnPresenceUpdate",
    "DCC_OnGuildMembersChunk",
    "DCC_OnGuildMembersChunkEx",
    // emoji (7)
    "DCC_OnGuildEmojisUpdate",
    "DCC_OnGuildStickersUpdate",
    "DCC_OnGuildSoundboardSoundCreate",
    "DCC_OnGuildSoundboardSoundUpdate",
    "DCC_OnGuildSoundboardSoundDelete",
    "DCC_OnGuildSoundboardSoundsUpdate",
    "DCC_OnSoundboardSounds",
    // webhook (3)
    "DCC_OnWebhooksUpdate",
    "DCC_OnInviteCreate",
    "DCC_OnInviteDelete",
    // interaction (4)
    "DCC_OnInteraction",
    "DCC_OnAutocomplete",
    "DCC_OnApplicationCommandPermissionsUpdate",
    "DCC_OnInteractionCreate",
    // automod (4)
    "DCC_OnAutoModerationRuleCreate",
    "DCC_OnAutoModerationRuleUpdate",
    "DCC_OnAutoModerationRuleDelete",
    "DCC_OnAutoModerationActionExecution",
    // application (6)
    "DCC_OnEntitlementCreate",
    "DCC_OnEntitlementUpdate",
    "DCC_OnEntitlementDelete",
    "DCC_OnSubscriptionCreate",
    "DCC_OnSubscriptionUpdate",
    "DCC_OnSubscriptionDelete",
    // bot (3)
    "DCC_OnReady",
    "DCC_OnResumed",
    "DCC_OnRateLimited",
    // generic (1)
    "DCC_OnRawGatewayEvent",
];

/// Cap payload `DCC_OnRawGatewayEvent` (main.cpp C++).
const MAX_RAW_PAYLOAD_BYTES: usize = 64 * 1024;
/// Cap JSON `DCC_OnChannelInfo` / permissions update.
const MAX_JSON_FORWARD_BYTES: usize = 64 * 1024;
/// Cap JSON activities/client_status presence (User.cpp C++).
const MAX_PRESENCE_JSON_BYTES: usize = 8192;

// ---------------------------------------------------------------------------
// State dispatch global (tidak ada field di Inner untuk ini)
// ---------------------------------------------------------------------------

struct InitialGuilds {
    /// Latch inisialisasi C++ (`GuildManager::m_IsInitialized`):
    /// sekali true tidak pernah kembali false, termasuk reconnect.
    initialized: bool,
    /// GUILD_CREATE awal yang masih ditunggu dari READY terakhir.
    pending: usize,
}

static INITIAL_GUILDS: Mutex<InitialGuilds> = Mutex::new(InitialGuilds {
    initialized: false,
    pending: 0,
});

/// `application.flags` READY terakhir (`DCC_GetBotApplicationFlags`
/// di C++ membaca ini; `Inner` Rust belum punya field-nya, jadi
/// integrator/natives_bot membaca dari sini).
static APPLICATION_FLAGS: AtomicU64 = AtomicU64::new(0);
static APPLICATION_FLAGS_KNOWN: AtomicBool = AtomicBool::new(false);

/// Handle interaction yang forward-nya sedang berjalan
/// (`CurrentInteractionSlot` C++), 0 di luar forward interaction.
static CURRENT_INTERACTION: AtomicI32 = AtomicI32::new(0);

pub fn application_flags() -> Option<u64> {
    APPLICATION_FLAGS_KNOWN
        .load(Ordering::Relaxed)
        .then(|| APPLICATION_FLAGS.load(Ordering::Relaxed))
}

pub fn current_interaction() -> i32 {
    CURRENT_INTERACTION.load(Ordering::Relaxed)
}

/// Reset state dispatch global (unload plugin / test). Sesudah ini
/// GUILD_CREATE awal berikutnya kembali diperlakukan sebagai
/// lazy-load inisialisasi tanpa forward.
pub fn reset_dispatch_state() {
    let mut initial = INITIAL_GUILDS.lock().unwrap_or_else(|e| e.into_inner());
    initial.initialized = false;
    initial.pending = 0;
    APPLICATION_FLAGS_KNOWN.store(false, Ordering::Relaxed);
    APPLICATION_FLAGS.store(0, Ordering::Relaxed);
    CURRENT_INTERACTION.store(0, Ordering::Relaxed);
}

// ---------------------------------------------------------------------------
// Helper payload (semantik utils.hpp / Get*Field C++)
// ---------------------------------------------------------------------------

fn field<'a>(data: &'a Json, key: &str) -> Option<&'a Json> {
    data.as_object()?.get(key)
}

fn str_field(data: &Json, key: &str) -> String {
    field(data, key)
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string()
}

/// String wajib ada (boleh kosong), `None` bila absen/bukan string.
fn req_string(data: &Json, key: &str) -> Option<String> {
    field(data, key).and_then(Json::as_str).map(str::to_string)
}

/// Snowflake wajib valid (`GetSnowflakeField` C++).
fn req_snowflake(data: &Json, key: &str) -> Option<String> {
    let value = req_string(data, key)?;
    is_valid_snowflake(&value).then_some(value)
}

/// Snowflake opsional (`GetOptionalSnowflakeField` C++): absen/null
/// -> `Ok("")`, hadir tapi invalid -> `Err(())` (event dibuang).
fn opt_snowflake(data: &Json, key: &str) -> Result<String, ()> {
    match field(data, key) {
        None | Some(Json::Null) => Ok(String::new()),
        Some(Json::String(value)) if is_valid_snowflake(value) => Ok(value.clone()),
        Some(_) => Err(()),
    }
}

fn truncate_bytes(mut text: String, cap: usize) -> String {
    if text.len() > cap {
        let mut end = cap;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

/// String opsional dipotong `cap` byte (`GetOptionalStringField`).
fn capped_field(data: &Json, key: &str, cap: usize) -> String {
    truncate_bytes(str_field(data, key), cap)
}

/// Int opsional dengan rentang `GetOptionalIntField` C++
/// (±1_000_000_000), selain itu `fallback`.
fn int_field(data: &Json, key: &str, fallback: i32) -> i32 {
    match field(data, key).and_then(Json::as_i64) {
        Some(value) if (-1_000_000_000..=1_000_000_000).contains(&value) => value as i32,
        _ => fallback,
    }
}

/// Int opsional tanpa rentang sempit (timestamp typing, chunk index):
/// C++ `TryGetJsonInt` + `static_cast<int>`.
fn int_field_wide(data: &Json, key: &str, fallback: i32) -> i32 {
    match field(data, key).and_then(Json::as_i64) {
        Some(value) => value as i32,
        None => fallback,
    }
}

fn bool_field(data: &Json, key: &str) -> bool {
    field(data, key).and_then(Json::as_bool).unwrap_or(false)
}

fn array_field<'a>(data: &'a Json, key: &str) -> Option<&'a Vec<Json>> {
    field(data, key).and_then(Json::as_array)
}

fn is_presence_status(status: &str) -> bool {
    matches!(status, "online" | "idle" | "dnd" | "invisible" | "offline")
}

/// JSON ringkas satu sub-objek presence, cap 8 KiB
/// (`DumpPresencePart` WebSocket.cpp).
fn presence_part(data: &Json, key: &str, fallback: &str, want_array: bool) -> String {
    let mut text = fallback.to_string();
    if let Some(value) = field(data, key) {
        if (want_array && value.is_array()) || (!want_array && value.is_object()) {
            text = value.to_string();
        }
    }
    truncate_bytes(text, MAX_PRESENCE_JSON_BYTES)
}

// ---------------------------------------------------------------------------
// Menyalakan forward
// ---------------------------------------------------------------------------

fn cell(value: i32) -> Value {
    Value::Cell(value)
}

fn text(value: impl Into<String>) -> Value {
    Value::Str(value.into())
}

fn boolean(value: bool) -> Value {
    Value::Cell(value as i32)
}

/// Panggil forward Pawn ke semua script. Forward yang tidak
/// didefinisikan script mana pun mengembalikan Err dari host dan
/// diabaikan (C++ mencatatnya sampled). Pemanggil wajib TIDAK
/// memegang kunci `Inner`.
fn fire(host: &Host, name: &str, sig: &str, args: Vec<Value>) {
    debug_assert_eq!(sig.len(), args.len(), "sig/args {name}");
    let _ = host.call_forward(ForwardTarget::All, name, sig, &args);
}

// ---------------------------------------------------------------------------
// Pintu masuk
// ---------------------------------------------------------------------------

/// Jalankan satu dispatch gateway: update cache, nyalakan forward
/// typed yang cocok (signature persis `.inc`), lalu hook raw bila
/// `raw_enabled`. Hanya boleh dari main thread (forward Pawn).
pub fn dispatch_event(
    host: &Host,
    state: &Shared,
    ev: GatewayEvent,
    raw_enabled: bool,
    expose_voice_token: bool,
) {
    match &ev {
        GatewayEvent::Unknown { .. } => {}
        GatewayEvent::Ready { data } => on_ready(host, state, data),
        GatewayEvent::Resumed { .. } => {
            lock(state).ready = true;
            fire(host, "DCC_OnResumed", "", vec![]);
        }
        GatewayEvent::GuildCreate { data } => on_guild_create(host, state, data),
        GatewayEvent::GuildUpdate { data } => on_guild_update(host, state, data),
        GatewayEvent::GuildDelete { data } => on_guild_delete(host, state, data),
        GatewayEvent::GuildRoleCreate { data } => on_role_create(host, state, data),
        GatewayEvent::GuildRoleUpdate { data } => on_role_update(host, state, data),
        GatewayEvent::GuildRoleDelete { data } => on_role_delete(host, state, data),
        GatewayEvent::ChannelCreate { data } => on_channel_create(host, state, data),
        GatewayEvent::ChannelUpdate { data } => {
            let handle = lock(state).cache.upsert_channel(data, INVALID_GUILD_ID);
            if handle != INVALID_CHANNEL_ID {
                fire(host, "DCC_OnChannelUpdate", "i", vec![cell(handle)]);
            }
        }
        GatewayEvent::ChannelDelete { data } => on_channel_delete(host, state, data),
        GatewayEvent::ChannelPinsUpdate { data } => on_channel_pins_update(host, state, data),
        GatewayEvent::ThreadCreate { data } => {
            on_thread_upsert(host, state, data, "DCC_OnThreadCreate")
        }
        GatewayEvent::ThreadUpdate { data } => {
            on_thread_upsert(host, state, data, "DCC_OnThreadUpdate")
        }
        GatewayEvent::ThreadDelete { data } => on_thread_delete(host, state, data),
        GatewayEvent::ThreadListSync { data } => on_thread_list_sync(host, state, data),
        GatewayEvent::ThreadMemberUpdate { data } => on_thread_member_update(host, state, data),
        GatewayEvent::ThreadMembersUpdate { data } => on_thread_members_update(host, state, data),
        GatewayEvent::StageInstanceCreate { data } => {
            on_stage_instance(host, state, data, "DCC_OnStageInstanceCreate", false)
        }
        GatewayEvent::StageInstanceUpdate { data } => {
            on_stage_instance(host, state, data, "DCC_OnStageInstanceUpdate", false)
        }
        GatewayEvent::StageInstanceDelete { data } => {
            on_stage_instance(host, state, data, "DCC_OnStageInstanceDelete", true)
        }
        GatewayEvent::GuildMemberAdd { data } => on_member_add(host, state, data),
        GatewayEvent::GuildMemberUpdate { data } => on_member_update(host, state, data),
        GatewayEvent::GuildMemberRemove { data } => on_member_remove(host, state, data),
        GatewayEvent::GuildAuditLogEntryCreate { data } => on_audit_log(host, data),
        GatewayEvent::GuildBanAdd { data } => on_ban(host, state, data, true),
        GatewayEvent::GuildBanRemove { data } => on_ban(host, state, data, false),
        GatewayEvent::GuildEmojisUpdate { data } => on_emojis_update(host, state, data),
        GatewayEvent::GuildStickersUpdate { data } => on_stickers_update(host, state, data),
        GatewayEvent::GuildIntegrationsUpdate { data } => {
            if let Some(guild_id) = req_snowflake(data, "guild_id") {
                fire(
                    host,
                    "DCC_OnGuildIntegrationsUpdate",
                    "s",
                    vec![text(guild_id)],
                );
            }
        }
        GatewayEvent::GuildMembersChunk { data } => on_members_chunk(host, state, data),
        GatewayEvent::IntegrationCreate { data } => {
            on_integration(host, data, "DCC_OnIntegrationCreate")
        }
        GatewayEvent::IntegrationUpdate { data } => {
            on_integration(host, data, "DCC_OnIntegrationUpdate")
        }
        GatewayEvent::IntegrationDelete { data } => on_integration_delete(host, data),
        GatewayEvent::WebhooksUpdate { data } => {
            if let (Some(guild_id), Some(channel_id)) = (
                req_snowflake(data, "guild_id"),
                req_snowflake(data, "channel_id"),
            ) {
                fire(
                    host,
                    "DCC_OnWebhooksUpdate",
                    "ss",
                    vec![text(guild_id), text(channel_id)],
                );
            }
        }
        GatewayEvent::InviteCreate { data } => on_invite_create(host, state, data),
        GatewayEvent::InviteDelete { data } => on_invite_delete(host, state, data),
        GatewayEvent::VoiceStateUpdate { data } => on_voice_state(host, state, data),
        GatewayEvent::PresenceUpdate { data } => on_presence(host, state, data),
        GatewayEvent::MessageCreate { data } => on_message_create(host, state, data),
        GatewayEvent::MessageUpdate { data } => on_message_update(host, state, data),
        GatewayEvent::MessageDelete { data } => on_message_delete(host, state, data),
        GatewayEvent::MessageDeleteBulk { data } => on_message_delete_bulk(host, state, data),
        GatewayEvent::MessageReactionAdd { data } => {
            on_message_reaction(host, state, data, 0, true, true)
        }
        GatewayEvent::MessageReactionRemove { data } => {
            on_message_reaction(host, state, data, 1, true, true)
        }
        GatewayEvent::MessageReactionRemoveAll { data } => {
            on_message_reaction(host, state, data, 2, false, false)
        }
        GatewayEvent::MessageReactionRemoveEmoji { data } => {
            on_message_reaction(host, state, data, 3, false, true)
        }
        GatewayEvent::TypingStart { data } => on_typing_start(host, state, data),
        GatewayEvent::GuildScheduledEventCreate { data } => {
            on_scheduled_event(host, data, "DCC_OnGuildScheduledEventCreate")
        }
        GatewayEvent::GuildScheduledEventUpdate { data } => {
            on_scheduled_event(host, data, "DCC_OnGuildScheduledEventUpdate")
        }
        GatewayEvent::GuildScheduledEventDelete { data } => {
            on_scheduled_event(host, data, "DCC_OnGuildScheduledEventDelete")
        }
        GatewayEvent::GuildScheduledEventUserAdd { data } => {
            on_scheduled_event_user(host, data, "DCC_OnGuildScheduledEventUserAdd")
        }
        GatewayEvent::GuildScheduledEventUserRemove { data } => {
            on_scheduled_event_user(host, data, "DCC_OnGuildScheduledEventUserRemove")
        }
        GatewayEvent::AutoModerationRuleCreate { data } => {
            on_automod_rule(host, data, "DCC_OnAutoModerationRuleCreate")
        }
        GatewayEvent::AutoModerationRuleUpdate { data } => {
            on_automod_rule(host, data, "DCC_OnAutoModerationRuleUpdate")
        }
        GatewayEvent::AutoModerationRuleDelete { data } => {
            on_automod_rule(host, data, "DCC_OnAutoModerationRuleDelete")
        }
        GatewayEvent::AutoModerationActionExecution { data } => on_automod_action(host, data),
        GatewayEvent::InteractionCreate { data } => on_interaction_create(host, state, data),
        GatewayEvent::UserUpdate { data } => on_user_update(host, state, data),
        GatewayEvent::VoiceServerUpdate { data } => {
            on_voice_server(host, state, data, expose_voice_token)
        }
        GatewayEvent::RateLimited { data } => on_rate_limited(host, data),
        GatewayEvent::ApplicationCommandPermissionsUpdate { data } => {
            on_app_command_permissions(host, data)
        }
        GatewayEvent::ChannelInfo { data } => on_channel_info(host, data),
        GatewayEvent::EntitlementCreate { data } => {
            on_entitlement(host, data, "DCC_OnEntitlementCreate")
        }
        GatewayEvent::EntitlementUpdate { data } => {
            on_entitlement(host, data, "DCC_OnEntitlementUpdate")
        }
        GatewayEvent::EntitlementDelete { data } => {
            on_entitlement(host, data, "DCC_OnEntitlementDelete")
        }
        GatewayEvent::GuildSoundboardSoundCreate { data } => {
            on_sound(host, state, data, "DCC_OnGuildSoundboardSoundCreate")
        }
        GatewayEvent::GuildSoundboardSoundUpdate { data } => {
            on_sound(host, state, data, "DCC_OnGuildSoundboardSoundUpdate")
        }
        GatewayEvent::GuildSoundboardSoundDelete { data } => on_sound_delete(host, state, data),
        GatewayEvent::GuildSoundboardSoundsUpdate { data } => {
            on_sounds(host, state, data, "DCC_OnGuildSoundboardSoundsUpdate")
        }
        GatewayEvent::SoundboardSounds { data } => {
            on_sounds(host, state, data, "DCC_OnSoundboardSounds")
        }
        GatewayEvent::MessagePollVoteAdd { data } => {
            on_poll_vote(host, state, data, "DCC_OnMessagePollVoteAdd")
        }
        GatewayEvent::MessagePollVoteRemove { data } => {
            on_poll_vote(host, state, data, "DCC_OnMessagePollVoteRemove")
        }
        GatewayEvent::SubscriptionCreate { data } => {
            on_subscription(host, data, "DCC_OnSubscriptionCreate")
        }
        GatewayEvent::SubscriptionUpdate { data } => {
            on_subscription(host, data, "DCC_OnSubscriptionUpdate")
        }
        GatewayEvent::SubscriptionDelete { data } => {
            on_subscription(host, data, "DCC_OnSubscriptionDelete")
        }
        GatewayEvent::VoiceChannelEffectSend { data } => on_voice_effect(host, data),
        GatewayEvent::VoiceChannelStatusUpdate { data } => {
            on_voice_channel_status(host, state, data)
        }
        GatewayEvent::VoiceChannelStartTimeUpdate { data } => {
            on_voice_channel_start_time(host, state, data)
        }
    }

    // Typed dulu, raw sesudah (urutan C++), termasuk Unknown.
    if raw_enabled {
        let payload = truncate_bytes(ev.data().to_string(), MAX_RAW_PAYLOAD_BYTES);
        fire(
            host,
            "DCC_OnRawGatewayEvent",
            "ss",
            vec![text(ev.name().to_string()), text(payload)],
        );
    }
}

// ---------------------------------------------------------------------------
// READY / guild
// ---------------------------------------------------------------------------

fn on_ready(host: &Host, state: &Shared, data: &Json) {
    let session_id = str_field(data, "session_id");
    let resume_gateway_url = str_field(data, "resume_gateway_url");
    let application_id = field(data, "application")
        .and_then(|app| req_snowflake(app, "id"))
        .unwrap_or_default();
    if let Some(flags) = field(data, "application")
        .and_then(|app| field(app, "flags"))
        .and_then(Json::as_u64)
    {
        APPLICATION_FLAGS.store(flags, Ordering::Relaxed);
        APPLICATION_FLAGS_KNOWN.store(true, Ordering::Relaxed);
    }
    let guild_count = array_field(data, "guilds").map_or(0, Vec::len);
    {
        let mut initial = INITIAL_GUILDS.lock().unwrap_or_else(|e| e.into_inner());
        if !initial.initialized {
            initial.pending += guild_count;
            if initial.pending == 0 {
                initial.initialized = true;
            }
        }
    }
    {
        let mut inner = lock(state);
        inner.ready = true;
        if let Some(user) = field(data, "user") {
            let bot = inner.cache.upsert_user(user);
            if bot != INVALID_USER_ID {
                inner.cache.bot_user = bot;
                if let Some(user) = inner.cache.user(bot) {
                    inner.bot_id = user.id.clone();
                }
            }
        }
        if !application_id.is_empty() {
            inner.application_id = application_id.clone();
            inner.cache.application_id = application_id.clone();
        }
        if let Some(private_channels) = array_field(data, "private_channels") {
            for channel in private_channels {
                inner.cache.upsert_channel(channel, INVALID_GUILD_ID);
            }
        }
    }
    // forward DCC_OnReady(const session_id[], const resume_gateway_url[],
    //     const application_id[]);
    fire(
        host,
        "DCC_OnReady",
        "sss",
        vec![
            text(session_id),
            text(resume_gateway_url),
            text(application_id),
        ],
    );
}

/// Seed voice_states[]/presences[]/threads[]/stage_instances[]
/// GUILD_CREATE ke cache (Guild ctor C++ + catatan presence).
fn seed_guild_extras(cache: &mut crate::cache::Cache, guild: i32, guild_id: &str, data: &Json) {
    if let Some(threads) = array_field(data, "threads") {
        for thread in threads {
            cache.upsert_channel(thread, guild);
        }
    }
    if let Some(stage_instances) = array_field(data, "stage_instances") {
        for instance in stage_instances {
            let Some(channel_id) = req_snowflake(instance, "channel_id") else {
                continue;
            };
            let mut channel = cache.channel_handle(&channel_id);
            if channel == INVALID_CHANNEL_ID {
                channel = cache.upsert_channel(
                    &json!({"id": channel_id, "type": 13, "guild_id": guild_id}),
                    guild,
                );
            }
            if let Some(channel) = cache.channel_mut(channel) {
                channel.stage_topic = str_field(instance, "topic");
                channel.stage_privacy_level = int_field(instance, "privacy_level", -1);
            }
        }
    }
    if let Some(voice_states) = array_field(data, "voice_states") {
        for voice in voice_states {
            let (Some(channel_id), Some(user_id)) = (
                req_snowflake(voice, "channel_id"),
                req_snowflake(voice, "user_id"),
            ) else {
                continue;
            };
            cache.note_voice_state(guild_id, &user_id, voice_state_from(voice, &channel_id));
            let user = cache.user_handle(&user_id);
            let channel = cache.channel_handle(&channel_id);
            if user != INVALID_USER_ID {
                cache.update_member_voice_channel(guild, user, channel);
            }
        }
    }
    if let Some(presences) = array_field(data, "presences") {
        for presence in presences {
            let Some(user_id) = field(presence, "user").and_then(|user| req_snowflake(user, "id"))
            else {
                continue;
            };
            let status = str_field(presence, "status");
            if !is_presence_status(&status) {
                continue;
            }
            let user = cache.user_handle(&user_id);
            if user != INVALID_USER_ID {
                cache.update_member_presence(guild, user, &status);
            }
            cache.note_member_presence(
                guild_id,
                &user_id,
                MemberPresence {
                    status,
                    activities_json: presence_part(presence, "activities", "[]", true),
                    client_status_json: presence_part(presence, "client_status", "{}", false),
                },
            );
        }
    }
}

fn voice_state_from(data: &Json, channel_id: &str) -> VoiceState {
    let mut flags = 0;
    for (key, flag) in [
        ("mute", voice_state_flag::MUTE),
        ("deaf", voice_state_flag::DEAF),
        ("self_mute", voice_state_flag::SELF_MUTE),
        ("self_deaf", voice_state_flag::SELF_DEAF),
        ("self_stream", voice_state_flag::SELF_STREAM),
        ("self_video", voice_state_flag::SELF_VIDEO),
        ("suppress", voice_state_flag::SUPPRESS),
    ] {
        if bool_field(data, key) {
            flags |= flag;
        }
    }
    let mut speak_ts = str_field(data, "request_to_speak_timestamp");
    if speak_ts.len() > 64 {
        speak_ts.clear();
    }
    VoiceState {
        channel_id: channel_id.to_string(),
        flags,
        request_to_speak_timestamp: speak_ts,
    }
}

fn on_guild_create(host: &Host, state: &Shared, data: &Json) {
    let Some(guild_id) = req_snowflake(data, "id") else {
        return;
    };
    // Emoji/sticker selalu di-refresh (handler EmojiManager), juga
    // untuk guild yang sudah ter-cache / guild awal.
    let (guild, existed, need_member_sync) = {
        let mut inner = lock(state);
        let existed = inner.cache.guild_handle(&guild_id) != INVALID_GUILD_ID;
        if existed {
            if let Some(emojis) = field(data, "emojis") {
                inner.cache.replace_guild_emojis(&guild_id, emojis);
            }
            if let Some(stickers) = field(data, "stickers") {
                inner.cache.replace_guild_stickers(&guild_id, stickers);
            }
            (inner.cache.guild_handle(&guild_id), true, false)
        } else {
            let guild = inner.cache.upsert_guild(data);
            if guild == INVALID_GUILD_ID {
                return;
            }
            seed_guild_extras(&mut inner.cache, guild, &guild_id, data);
            // Guild ctor C++: member_count absen/tidak sama dengan
            // member ter-cache -> RequestGuildMembers (op 8).
            let cached_members = inner
                .cache
                .guild(guild)
                .map_or(0, |guild| guild.members.len()) as u64;
            let need_member_sync = field(data, "member_count")
                .and_then(Json::as_u64)
                .is_none_or(|count| count != cached_members);
            (guild, false, need_member_sync)
        }
    };
    if need_member_sync {
        crate::transport::send_gateway_payload(
            state,
            json!({"op": 8, "d": {"guild_id": guild_id, "presences": false,
                                  "query": "", "limit": 0}}),
        );
    }
    let initial = {
        let mut initial = INITIAL_GUILDS.lock().unwrap_or_else(|e| e.into_inner());
        if initial.initialized {
            false
        } else {
            initial.pending = initial.pending.saturating_sub(1);
            if initial.pending == 0 {
                initial.initialized = true;
            }
            true
        }
    };
    if initial || existed {
        return;
    }
    fire(host, "DCC_OnGuildCreate", "i", vec![cell(guild)]);
}

fn on_guild_update(host: &Host, state: &Shared, data: &Json) {
    let Some(guild_id) = req_string(data, "id") else {
        return;
    };
    let guild = {
        let mut inner = lock(state);
        if inner.cache.guild_handle(&guild_id) == INVALID_GUILD_ID {
            return;
        }
        inner.cache.upsert_guild(data)
    };
    if guild != INVALID_GUILD_ID {
        fire(host, "DCC_OnGuildUpdate", "i", vec![cell(guild)]);
    }
}

fn on_guild_delete(host: &Host, state: &Shared, data: &Json) {
    let Some(guild_id) = req_string(data, "id") else {
        return;
    };
    let guild = lock(state).cache.guild_handle(&guild_id);
    if guild == INVALID_GUILD_ID {
        return;
    }
    fire(host, "DCC_OnGuildDelete", "i", vec![cell(guild)]);
    // Re-resolve: forward bisa saja sudah menghapusnya. Catatan:
    // cache.remove_guild ikut membuang emoji/sticker/sound juga
    // untuk guild unavailable (C++ mempertahankannya); API cache
    // belum menyediakan penghapusan parsial itu.
    let mut inner = lock(state);
    if inner.cache.guild_handle(&guild_id) == guild {
        inner.cache.remove_guild(guild);
    }
}

fn on_role_create(host: &Host, state: &Shared, data: &Json) {
    let (Some(guild_id), Some(role)) = (req_string(data, "guild_id"), field(data, "role")) else {
        return;
    };
    if !role.is_object() {
        return;
    }
    let (guild, role) = {
        let mut inner = lock(state);
        let guild = inner.cache.guild_handle(&guild_id);
        if guild == INVALID_GUILD_ID {
            return;
        }
        let role = inner.cache.upsert_role(role, guild);
        (guild, role)
    };
    if role != crate::cache::INVALID_ROLE_ID {
        fire(
            host,
            "DCC_OnGuildRoleCreate",
            "ii",
            vec![cell(guild), cell(role)],
        );
    }
}

fn on_role_update(host: &Host, state: &Shared, data: &Json) {
    let (Some(guild_id), Some(role)) = (req_string(data, "guild_id"), field(data, "role")) else {
        return;
    };
    let Some(role_id) = req_string(role, "id") else {
        return;
    };
    let (guild, role_handle) = {
        let mut inner = lock(state);
        let guild = inner.cache.guild_handle(&guild_id);
        if guild == INVALID_GUILD_ID
            || inner.cache.role_handle(&role_id) == crate::cache::INVALID_ROLE_ID
        {
            return;
        }
        let role_handle = inner.cache.upsert_role(role, guild);
        (guild, role_handle)
    };
    fire(
        host,
        "DCC_OnGuildRoleUpdate",
        "ii",
        vec![cell(guild), cell(role_handle)],
    );
}

fn on_role_delete(host: &Host, state: &Shared, data: &Json) {
    let (Some(guild_id), Some(role_id)) =
        (req_string(data, "guild_id"), req_string(data, "role_id"))
    else {
        return;
    };
    let (guild, role) = {
        let inner = lock(state);
        (
            inner.cache.guild_handle(&guild_id),
            inner.cache.role_handle(&role_id),
        )
    };
    if guild == INVALID_GUILD_ID || role == crate::cache::INVALID_ROLE_ID {
        return;
    }
    fire(
        host,
        "DCC_OnGuildRoleDelete",
        "ii",
        vec![cell(guild), cell(role)],
    );
    let mut inner = lock(state);
    if inner.cache.role_handle(&role_id) == role {
        inner.cache.remove_role(role);
    }
}

// ---------------------------------------------------------------------------
// Channel / thread / stage
// ---------------------------------------------------------------------------

fn on_channel_create(host: &Host, state: &Shared, data: &Json) {
    let Some(channel_id) = req_string(data, "id").filter(|id| !id.is_empty()) else {
        return;
    };
    let channel = {
        let mut inner = lock(state);
        let existing = inner.cache.channel_handle(&channel_id);
        if existing != INVALID_CHANNEL_ID {
            // AddChannel C++: yang sudah ter-cache dikembalikan apa
            // adanya (guild di-backfill bila belum punya).
            let guild_id = str_field(data, "guild_id");
            let guild = inner.cache.guild_handle(&guild_id);
            if guild != INVALID_GUILD_ID {
                if let Some(channel) = inner.cache.channel_mut(existing) {
                    if channel.guild == INVALID_GUILD_ID {
                        channel.guild = guild;
                        channel.guild_id = guild_id;
                    }
                }
            }
            existing
        } else {
            inner.cache.upsert_channel(data, INVALID_GUILD_ID)
        }
    };
    if channel != INVALID_CHANNEL_ID {
        fire(host, "DCC_OnChannelCreate", "i", vec![cell(channel)]);
    }
}

fn on_channel_delete(host: &Host, state: &Shared, data: &Json) {
    let Some(channel_id) = req_string(data, "id").filter(|id| !id.is_empty()) else {
        return;
    };
    let channel = {
        let mut inner = lock(state);
        let cached = inner.cache.channel_handle(&channel_id);
        if cached != INVALID_CHANNEL_ID {
            cached
        } else {
            // Payload CHANNEL_DELETE adalah objek channel penuh:
            // channel belum ter-cache tetap dilaporkan, lalu dibuang.
            inner.cache.upsert_channel(data, INVALID_GUILD_ID)
        }
    };
    if channel == INVALID_CHANNEL_ID {
        return;
    }
    fire(host, "DCC_OnChannelDelete", "i", vec![cell(channel)]);
    let mut inner = lock(state);
    if inner.cache.channel_handle(&channel_id) == channel {
        inner.cache.remove_channel(channel);
    }
}

fn on_thread_upsert(host: &Host, state: &Shared, data: &Json, forward_name: &str) {
    let channel = lock(state).cache.upsert_channel(data, INVALID_GUILD_ID);
    if channel != INVALID_CHANNEL_ID {
        fire(host, forward_name, "i", vec![cell(channel)]);
    }
}

fn on_thread_delete(host: &Host, state: &Shared, data: &Json) {
    let Some(thread_id) = req_string(data, "id").filter(|id| !id.is_empty()) else {
        return;
    };
    let channel = {
        let mut inner = lock(state);
        let cached = inner.cache.channel_handle(&thread_id);
        if cached != INVALID_CHANNEL_ID {
            cached
        } else {
            inner.cache.upsert_channel(data, INVALID_GUILD_ID)
        }
    };
    if channel == INVALID_CHANNEL_ID {
        return;
    }
    // DCC_OnChannelDelete tidak menyala untuk thread.
    fire(host, "DCC_OnThreadDelete", "i", vec![cell(channel)]);
    let mut inner = lock(state);
    if inner.cache.channel_handle(&thread_id) == channel {
        inner.cache.remove_channel(channel);
    }
}

fn on_thread_list_sync(host: &Host, state: &Shared, data: &Json) {
    let guild_id = str_field(data, "guild_id");
    let (guild, thread_count, member_count) = {
        let mut inner = lock(state);
        let guild = inner.cache.guild_handle(&guild_id);
        let channel_ids: Vec<String> = array_field(data, "channel_ids")
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| id.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let mut thread_ids = Vec::new();
        let mut thread_count = 0;
        if let Some(threads) = array_field(data, "threads") {
            for thread in threads {
                if !thread.is_object() {
                    continue;
                }
                if inner.cache.upsert_channel(thread, guild) != INVALID_CHANNEL_ID {
                    thread_count += 1;
                    if let Some(id) = req_string(thread, "id").filter(|id| !id.is_empty()) {
                        thread_ids.push(id);
                    }
                }
            }
        }
        let member_count = array_field(data, "members").map_or(0, Vec::len) as i32;
        if guild != INVALID_GUILD_ID {
            inner
                .cache
                .prune_synced_threads(guild, &channel_ids, &thread_ids);
        }
        (guild, thread_count, member_count)
    };
    fire(
        host,
        "DCC_OnThreadListSync",
        "iii",
        vec![cell(guild), cell(thread_count), cell(member_count)],
    );
}

fn on_thread_member_update(host: &Host, state: &Shared, data: &Json) {
    let (Some(thread_id), Some(user_id)) = (
        req_string(data, "id").filter(|id| !id.is_empty()),
        req_string(data, "user_id").filter(|id| !id.is_empty()),
    ) else {
        return;
    };
    let channel = lock(state).cache.channel_handle(&thread_id);
    fire(
        host,
        "DCC_OnThreadMemberUpdate",
        "isi",
        vec![
            cell(channel),
            text(user_id),
            cell(int_field_wide(data, "flags", 0)),
        ],
    );
}

fn on_thread_members_update(host: &Host, state: &Shared, data: &Json) {
    let Some(thread_id) = req_string(data, "id").filter(|id| !id.is_empty()) else {
        return;
    };
    let member_count = int_field_wide(data, "member_count", -1);
    let added_count = array_field(data, "added_members").map_or(0, Vec::len) as i32;
    let removed_count = array_field(data, "removed_member_ids").map_or(0, Vec::len) as i32;
    let channel = {
        let mut inner = lock(state);
        let channel = inner.cache.channel_handle(&thread_id);
        if channel != INVALID_CHANNEL_ID && member_count >= 0 {
            if let Some(channel) = inner.cache.channel_mut(channel) {
                channel.member_count = member_count;
            }
        }
        channel
    };
    fire(
        host,
        "DCC_OnThreadMembersUpdate",
        "iiii",
        vec![
            cell(channel),
            cell(member_count),
            cell(added_count),
            cell(removed_count),
        ],
    );
}

fn on_stage_instance(host: &Host, state: &Shared, data: &Json, forward_name: &str, deleted: bool) {
    let Some(channel_id) = req_string(data, "channel_id").filter(|id| !id.is_empty()) else {
        return;
    };
    let guild_id = str_field(data, "guild_id");
    let topic = str_field(data, "topic");
    let privacy_level = int_field_wide(data, "privacy_level", -1);
    let channel = {
        let mut inner = lock(state);
        let guild = inner.cache.guild_handle(&guild_id);
        let mut channel = inner.cache.channel_handle(&channel_id);
        if channel == INVALID_CHANNEL_ID {
            let mut synth = json!({"id": channel_id, "type": 13});
            if !guild_id.is_empty() {
                synth["guild_id"] = json!(guild_id);
            }
            channel = inner.cache.upsert_channel(&synth, guild);
        }
        if channel != INVALID_CHANNEL_ID {
            if let Some(entry) = inner.cache.channel_mut(channel) {
                if entry.kind != 13 {
                    entry.kind = 13;
                    if !guild_id.is_empty() {
                        entry.guild_id = guild_id.clone();
                        entry.guild = guild;
                    }
                }
                if !deleted {
                    entry.stage_topic = topic.clone();
                    entry.stage_privacy_level = privacy_level;
                }
            }
        }
        channel
    };
    if channel == INVALID_CHANNEL_ID {
        return;
    }
    fire(
        host,
        forward_name,
        "isi",
        vec![cell(channel), text(topic), cell(privacy_level)],
    );
    if deleted {
        let mut inner = lock(state);
        if inner.cache.channel_handle(&channel_id) == channel {
            if let Some(entry) = inner.cache.channel_mut(channel) {
                entry.stage_topic.clear();
                entry.stage_privacy_level = -1;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Member / voice / presence / chunk
// ---------------------------------------------------------------------------

fn on_member_add(host: &Host, state: &Shared, data: &Json) {
    let Some(guild_id) = req_string(data, "guild_id") else {
        return;
    };
    if !field(data, "user").is_some_and(Json::is_object)
        || !field(data, "roles").is_some_and(Json::is_array)
    {
        return;
    }
    let (guild, user) = {
        let mut inner = lock(state);
        let guild = inner.cache.guild_handle(&guild_id);
        if guild == INVALID_GUILD_ID {
            return;
        }
        let user = inner.cache.upsert_member(guild, data);
        (guild, user)
    };
    if user != INVALID_USER_ID {
        fire(
            host,
            "DCC_OnGuildMemberAdd",
            "ii",
            vec![cell(guild), cell(user)],
        );
    }
}

fn on_member_update(host: &Host, state: &Shared, data: &Json) {
    let (Some(guild_id), Some(user_id)) = (
        req_string(data, "guild_id"),
        field(data, "user").and_then(|user| req_string(user, "id")),
    ) else {
        return;
    };
    let (guild, user) = {
        let mut inner = lock(state);
        let guild = inner.cache.guild_handle(&guild_id);
        let user = inner.cache.user_handle(&user_id);
        if guild == INVALID_GUILD_ID || user == INVALID_USER_ID {
            return;
        }
        inner.cache.upsert_member(guild, data);
        if let Some(user_json) = field(data, "user") {
            inner.cache.upsert_user(user_json);
        }
        (guild, user)
    };
    fire(
        host,
        "DCC_OnGuildMemberUpdate",
        "ii",
        vec![cell(guild), cell(user)],
    );
}

fn on_member_remove(host: &Host, state: &Shared, data: &Json) {
    let (Some(guild_id), Some(user_id)) = (
        req_string(data, "guild_id"),
        field(data, "user").and_then(|user| req_string(user, "id")),
    ) else {
        return;
    };
    let (guild, user) = {
        let inner = lock(state);
        (
            inner.cache.guild_handle(&guild_id),
            inner.cache.user_handle(&user_id),
        )
    };
    if guild == INVALID_GUILD_ID || user == INVALID_USER_ID {
        return;
    }
    fire(
        host,
        "DCC_OnGuildMemberRemove",
        "ii",
        vec![cell(guild), cell(user)],
    );
    lock(state).cache.remove_member(guild, user);
}

fn on_voice_state(host: &Host, state: &Shared, data: &Json) {
    // Handler Guild: guild_id/user_id string + channel_id hadir
    // (null = keluar voice). Cache dulu, forward legacy hanya bila
    // guild/user/(channel) ter-cache.
    let guild_id = req_string(data, "guild_id");
    let user_id_raw = req_string(data, "user_id");
    let channel_json = field(data, "channel_id");
    if let (Some(guild_id), Some(user_id), Some(channel_json)) =
        (&guild_id, &user_id_raw, channel_json)
    {
        let channel_id = if channel_json.is_null() {
            Some(String::new())
        } else {
            channel_json.as_str().map(str::to_string)
        };
        if let Some(channel_id) = channel_id {
            let legacy = {
                let mut inner = lock(state);
                inner.cache.note_voice_state(
                    guild_id,
                    user_id,
                    voice_state_from(data, &channel_id),
                );
                let guild = inner.cache.guild_handle(guild_id);
                let user = inner.cache.user_handle(user_id);
                let channel = if channel_id.is_empty() {
                    INVALID_CHANNEL_ID
                } else {
                    inner.cache.channel_handle(&channel_id)
                };
                if guild != INVALID_GUILD_ID
                    && user != INVALID_USER_ID
                    && (channel_id.is_empty() || channel != INVALID_CHANNEL_ID)
                {
                    inner
                        .cache
                        .update_member_voice_channel(guild, user, channel);
                    Some((guild, user, channel))
                } else {
                    None
                }
            };
            if let Some((guild, user, channel)) = legacy {
                fire(
                    host,
                    "DCC_OnGuildMemberVoiceUpdate",
                    "iii",
                    vec![cell(guild), cell(user), cell(channel)],
                );
            }
        }
    }

    // Handler User: selalu menyala bila user_id snowflake valid.
    let Some(user_id) = req_snowflake(data, "user_id") else {
        return;
    };
    let guild_id = str_field(data, "guild_id");
    let channel_id = str_field(data, "channel_id");
    let (guild, user, channel) = {
        let inner = lock(state);
        (
            inner.cache.guild_handle(&guild_id),
            inner.cache.user_handle(&user_id),
            inner.cache.channel_handle(&channel_id),
        )
    };
    fire(
        host,
        "DCC_OnVoiceStateUpdate",
        "iiisssiiiiiiiss",
        vec![
            cell(guild),
            cell(user),
            cell(channel),
            text(guild_id),
            text(user_id),
            text(channel_id),
            boolean(bool_field(data, "mute")),
            boolean(bool_field(data, "deaf")),
            boolean(bool_field(data, "self_mute")),
            boolean(bool_field(data, "self_deaf")),
            boolean(bool_field(data, "self_stream")),
            boolean(bool_field(data, "self_video")),
            boolean(bool_field(data, "suppress")),
            text(str_field(data, "request_to_speak_timestamp")),
            text(str_field(data, "session_id")),
        ],
    );
}

fn on_presence(host: &Host, state: &Shared, data: &Json) {
    let user_id = field(data, "user").and_then(|user| req_string(user, "id"));
    let status = req_string(data, "status");

    // Handler Guild: tanpa guild_id = presence DM, dilewati.
    if field(data, "guild_id").is_some() {
        if let (Some(guild_id), Some(user_id), Some(status)) =
            (req_string(data, "guild_id"), &user_id, &status)
        {
            let legacy = {
                let mut inner = lock(state);
                let guild = inner.cache.guild_handle(&guild_id);
                let user = inner.cache.user_handle(user_id);
                if guild != INVALID_GUILD_ID && user != INVALID_USER_ID {
                    inner.cache.update_member_presence(guild, user, status);
                    Some((guild, user))
                } else {
                    None
                }
            };
            if let Some((guild, user)) = legacy {
                fire(
                    host,
                    "DCC_OnGuildMemberUpdate",
                    "ii",
                    vec![cell(guild), cell(user)],
                );
            }
        }
    }

    // Handler User: forward typed selalu bila user.id valid + status.
    let (Some(user_id), Some(status)) =
        (user_id.filter(|id| is_valid_snowflake(id)), status.clone())
    else {
        return;
    };
    let guild_id = str_field(data, "guild_id");
    let (guild, user) = {
        let inner = lock(state);
        (
            inner.cache.guild_handle(&guild_id),
            inner.cache.user_handle(&user_id),
        )
    };
    fire(
        host,
        "DCC_OnPresenceUpdate",
        "iisssss",
        vec![
            cell(guild),
            cell(user),
            text(guild_id.clone()),
            text(user_id.clone()),
            text(status.clone()),
            text(presence_part(data, "activities", "[]", true)),
            text(presence_part(data, "client_status", "{}", false)),
        ],
    );

    // Handler WebSocket (terdaftar terakhir): catatan cache saja.
    if is_valid_snowflake(&guild_id) && is_presence_status(&status) {
        lock(state).cache.note_member_presence(
            &guild_id,
            &user_id,
            MemberPresence {
                status,
                activities_json: presence_part(data, "activities", "[]", true),
                client_status_json: presence_part(data, "client_status", "{}", false),
            },
        );
    }
}

fn on_members_chunk(host: &Host, state: &Shared, data: &Json) {
    let Some(guild_id) = req_snowflake(data, "guild_id") else {
        return;
    };
    let chunk_index = int_field_wide(data, "chunk_index", 0);
    let chunk_count = int_field_wide(data, "chunk_count", 0);
    let nonce = str_field(data, "nonce");
    let member_count = array_field(data, "members").map_or(0, Vec::len) as i32;
    let presence_count = array_field(data, "presences").map_or(0, Vec::len) as i32;
    let not_found_count = array_field(data, "not_found").map_or(0, Vec::len) as i32;

    // Isi cache member (handler Guild; guild belum ter-cache =
    // member tidak di-cache, forward tetap menyala).
    if let Some(members) = array_field(data, "members") {
        let mut inner = lock(state);
        let guild = inner.cache.guild_handle(&guild_id);
        if guild != INVALID_GUILD_ID {
            for member in members {
                if field(member, "user").is_some_and(Json::is_object) {
                    inner.cache.upsert_member(guild, member);
                }
            }
        }
    }

    fire(
        host,
        "DCC_OnGuildMembersChunk",
        "siisi",
        vec![
            text(guild_id.clone()),
            cell(chunk_index),
            cell(chunk_count),
            text(nonce.clone()),
            cell(member_count),
        ],
    );

    // Presences disimpan sebelum forward Ex (handler WebSocket).
    if let Some(presences) = array_field(data, "presences") {
        let mut inner = lock(state);
        for presence in presences {
            let Some(user_id) = field(presence, "user").and_then(|user| req_snowflake(user, "id"))
            else {
                continue;
            };
            let status = str_field(presence, "status");
            if !is_presence_status(&status) {
                continue;
            }
            inner.cache.note_member_presence(
                &guild_id,
                &user_id,
                MemberPresence {
                    status,
                    activities_json: presence_part(presence, "activities", "[]", true),
                    client_status_json: presence_part(presence, "client_status", "{}", false),
                },
            );
        }
    }

    fire(
        host,
        "DCC_OnGuildMembersChunkEx",
        "siisiii",
        vec![
            text(guild_id),
            cell(chunk_index),
            cell(chunk_count),
            text(nonce),
            cell(member_count),
            cell(presence_count),
            cell(not_found_count),
        ],
    );
}

// ---------------------------------------------------------------------------
// Message
// ---------------------------------------------------------------------------

/// Lookup handle channel/guild/user dari snowflake (0 bila belum
/// ter-cache); guild jatuh ke guild channel ter-cache bila
/// `guild_id` kosong/tidak ter-cache (`LookupGuildPawn` C++).
fn lookup_channel_guild(
    cache: &crate::cache::Cache,
    channel_id: &str,
    guild_id: &str,
) -> (i32, i32) {
    let channel = cache.channel_handle(channel_id);
    let mut guild = cache.guild_handle(guild_id);
    if guild == INVALID_GUILD_ID && channel != INVALID_CHANNEL_ID {
        if let Some(entry) = cache.channel(channel) {
            guild = entry.guild;
        }
    }
    (channel, guild)
}

fn on_message_create(host: &Host, state: &Shared, data: &Json) {
    let message = lock(state).cache.add_message(data);
    if message == INVALID_MESSAGE_ID {
        return;
    }
    fire(host, "DCC_OnMessageCreate", "i", vec![cell(message)]);
    // Dihapus sesudah forward kecuali script membuatnya persistent
    // (atau sudah menghapusnya sendiri) di dalam forward.
    let mut inner = lock(state);
    if inner
        .cache
        .message(message)
        .is_some_and(|entry| !entry.persistent)
    {
        inner.cache.remove_message(message);
    }
}

fn on_message_update(host: &Host, state: &Shared, data: &Json) {
    let Some(message_id) = req_string(data, "id").filter(|id| !id.is_empty()) else {
        return;
    };
    let channel_id = str_field(data, "channel_id");
    let guild_id = str_field(data, "guild_id");
    let (message, created_new, channel, guild) = {
        let mut inner = lock(state);
        let (message, created_new) = inner.cache.upsert_message(data, true);
        let (channel, guild) = lookup_channel_guild(&inner.cache, &channel_id, &guild_id);
        (message, created_new, channel, guild)
    };
    fire(
        host,
        "DCC_OnMessageUpdate",
        "iiisss",
        vec![
            cell(message),
            cell(channel),
            cell(guild),
            text(message_id),
            text(channel_id),
            text(guild_id),
        ],
    );
    if created_new && message != INVALID_MESSAGE_ID {
        let mut inner = lock(state);
        if inner
            .cache
            .message(message)
            .is_some_and(|entry| !entry.persistent)
        {
            inner.cache.remove_message(message);
        }
    }
}

fn on_message_delete(host: &Host, state: &Shared, data: &Json) {
    let Some(message_id) = req_string(data, "id").filter(|id| !id.is_empty()) else {
        return;
    };
    let channel_id = str_field(data, "channel_id");
    let guild_id = str_field(data, "guild_id");
    let cached = lock(state).cache.message_handle(&message_id);
    if cached != INVALID_MESSAGE_ID {
        fire(host, "DCC_OnMessageDelete", "i", vec![cell(cached)]);
    }
    // Re-resolve: forward legacy bisa saja menghapus salinannya.
    let (message, channel, guild) = {
        let inner = lock(state);
        let (channel, guild) = lookup_channel_guild(&inner.cache, &channel_id, &guild_id);
        (inner.cache.message_handle(&message_id), channel, guild)
    };
    fire(
        host,
        "DCC_OnMessageDeleteEx",
        "iiisss",
        vec![
            cell(message),
            cell(channel),
            cell(guild),
            text(message_id.clone()),
            text(channel_id),
            text(guild_id),
        ],
    );
    lock(state).cache.remove_messages_by_snowflake(&message_id);
}

fn on_message_reaction(
    host: &Host,
    state: &Shared,
    data: &Json,
    reaction_type: i32,
    has_user: bool,
    has_emoji: bool,
) {
    let Some(message_id) = req_string(data, "message_id").filter(|id| !id.is_empty()) else {
        return;
    };
    let channel_id = str_field(data, "channel_id");
    let guild_id = str_field(data, "guild_id");
    let user_id = if has_user {
        str_field(data, "user_id")
    } else {
        String::new()
    };
    let (emoji_id, emoji_name) = if has_emoji {
        match field(data, "emoji") {
            Some(emoji) if emoji.is_object() => (str_field(emoji, "id"), str_field(emoji, "name")),
            _ => (String::new(), String::new()),
        }
    } else {
        (String::new(), String::new())
    };
    let burst = bool_field(data, "burst");
    let reaction_kind = int_field_wide(data, "type", 0);

    let (emoji, legacy) = {
        let mut inner = lock(state);
        // Handle emoji sementara hidup melintasi kedua forward.
        let emoji = if has_emoji {
            inner.cache.add_emoji(&emoji_id, &emoji_name)
        } else {
            INVALID_EMOJI_ID
        };
        let message = inner.cache.message_handle(&message_id);
        let user = inner.cache.user_handle(&user_id);
        let legacy = if message != INVALID_MESSAGE_ID && (!has_user || user != INVALID_USER_ID) {
            Some((message, user))
        } else {
            None
        };
        (emoji, legacy)
    };
    if let Some((message, user)) = legacy {
        fire(
            host,
            "DCC_OnMessageReaction",
            "iiii",
            vec![
                cell(message),
                cell(if has_user { user } else { INVALID_USER_ID }),
                cell(emoji),
                cell(reaction_type),
            ],
        );
    }
    let (message, channel, guild, user) = {
        let inner = lock(state);
        let (channel, guild) = lookup_channel_guild(&inner.cache, &channel_id, &guild_id);
        (
            inner.cache.message_handle(&message_id),
            channel,
            guild,
            inner.cache.user_handle(&user_id),
        )
    };
    fire(
        host,
        "DCC_OnMessageReactionEx",
        "iiiiiissssssii",
        vec![
            cell(message),
            cell(channel),
            cell(guild),
            cell(user),
            cell(emoji),
            cell(reaction_type),
            text(message_id),
            text(channel_id),
            text(guild_id),
            text(user_id),
            text(emoji_id),
            text(emoji_name),
            boolean(burst),
            cell(reaction_kind),
        ],
    );
    if emoji != INVALID_EMOJI_ID {
        lock(state).cache.remove_emoji(emoji);
    }
}

fn on_message_delete_bulk(host: &Host, state: &Shared, data: &Json) {
    let Some(channel_id) = req_string(data, "channel_id") else {
        return;
    };
    let guild_id = str_field(data, "guild_id");
    let Some(ids) = array_field(data, "ids") else {
        return;
    };
    let mut message_ids: Vec<String> = Vec::new();
    for entry in ids {
        if let Some(id) = entry.as_str() {
            if !id.is_empty() && id.len() <= 20 {
                message_ids.push(id.to_string());
            }
        }
        if message_ids.len() >= 100 {
            break;
        }
    }
    if message_ids.is_empty() {
        return;
    }
    let (channel, guild) = {
        let inner = lock(state);
        lookup_channel_guild(&inner.cache, &channel_id, &guild_id)
    };
    // Array cell datar stride DCC_ID_SIZE (21), persis
    // `const message_ids[][DCC_ID_SIZE]` Pawn.
    const ID_STRIDE: usize = 21;
    let mut flat = vec![0i32; message_ids.len() * ID_STRIDE];
    for (i, id) in message_ids.iter().enumerate() {
        for (j, byte) in id.bytes().take(ID_STRIDE - 1).enumerate() {
            flat[i * ID_STRIDE + j] = i32::from(byte);
        }
    }
    let count = message_ids.len() as i32;
    fire(
        host,
        "DCC_OnMessageDeleteBulk",
        "iissai",
        vec![
            cell(channel),
            cell(guild),
            text(channel_id),
            text(guild_id),
            Value::Array(flat),
            cell(count),
        ],
    );
    let mut inner = lock(state);
    for id in &message_ids {
        inner.cache.remove_messages_by_snowflake(id);
    }
}

fn on_channel_pins_update(host: &Host, state: &Shared, data: &Json) {
    let Some(channel_id) = req_string(data, "channel_id") else {
        return;
    };
    let guild_id = str_field(data, "guild_id");
    let last_pin_timestamp = str_field(data, "last_pin_timestamp");
    let (channel, guild) = {
        let inner = lock(state);
        lookup_channel_guild(&inner.cache, &channel_id, &guild_id)
    };
    fire(
        host,
        "DCC_OnChannelPinsUpdate",
        "iisss",
        vec![
            cell(channel),
            cell(guild),
            text(channel_id),
            text(guild_id),
            text(last_pin_timestamp),
        ],
    );
}

fn on_poll_vote(host: &Host, state: &Shared, data: &Json, forward_name: &str) {
    let (Some(message_id), Some(channel_id), Some(user_id)) = (
        req_string(data, "message_id"),
        req_string(data, "channel_id"),
        req_string(data, "user_id"),
    ) else {
        return;
    };
    let Some(answer_id) = field(data, "answer_id").and_then(Json::as_i64) else {
        return;
    };
    let guild_id = str_field(data, "guild_id");
    let (message, channel, guild, user) = {
        let inner = lock(state);
        let (channel, guild) = lookup_channel_guild(&inner.cache, &channel_id, &guild_id);
        (
            inner.cache.message_handle(&message_id),
            channel,
            guild,
            inner.cache.user_handle(&user_id),
        )
    };
    fire(
        host,
        forward_name,
        "iiiissssi",
        vec![
            cell(message),
            cell(channel),
            cell(guild),
            cell(user),
            text(message_id),
            text(channel_id),
            text(guild_id),
            text(user_id),
            cell(answer_id as i32),
        ],
    );
}

fn on_typing_start(host: &Host, state: &Shared, data: &Json) {
    let (Some(channel_id), Some(user_id)) =
        (req_string(data, "channel_id"), req_string(data, "user_id"))
    else {
        return;
    };
    let guild_id = str_field(data, "guild_id");
    let timestamp = int_field_wide(data, "timestamp", 0);
    let (channel, guild, user) = {
        let inner = lock(state);
        let (channel, guild) = lookup_channel_guild(&inner.cache, &channel_id, &guild_id);
        (channel, guild, inner.cache.user_handle(&user_id))
    };
    fire(
        host,
        "DCC_OnTypingStart",
        "iiisssi",
        vec![
            cell(channel),
            cell(guild),
            cell(user),
            text(channel_id),
            text(guild_id),
            text(user_id),
            cell(timestamp),
        ],
    );
}

fn on_user_update(host: &Host, state: &Shared, data: &Json) {
    if req_snowflake(data, "id").is_none() {
        return;
    }
    let user = lock(state).cache.upsert_user(data);
    if user != INVALID_USER_ID {
        fire(host, "DCC_OnUserUpdate", "i", vec![cell(user)]);
    }
}

// ---------------------------------------------------------------------------
// Ban / integration / invite / audit
// ---------------------------------------------------------------------------

fn on_ban(host: &Host, state: &Shared, data: &Json, added: bool) {
    let (Some(guild_id), Some(user_id)) = (
        req_snowflake(data, "guild_id"),
        field(data, "user").and_then(|user| req_snowflake(user, "id")),
    ) else {
        return;
    };
    let username = field(data, "user")
        .map(|user| str_field(user, "username"))
        .unwrap_or_default();
    {
        let mut inner = lock(state);
        if added {
            inner.cache.note_ban_added(&guild_id, &user_id, "");
        } else {
            inner.cache.note_ban_removed(&guild_id, &user_id);
        }
        if let Some(user) = field(data, "user") {
            inner.cache.upsert_user(user);
        }
    }
    fire(
        host,
        if added {
            "DCC_OnGuildBanAdd"
        } else {
            "DCC_OnGuildBanRemove"
        },
        "sss",
        vec![text(guild_id), text(user_id), text(username)],
    );
}

fn on_integration(host: &Host, data: &Json, forward_name: &str) {
    let (Some(guild_id), Some(integration_id)) =
        (req_snowflake(data, "guild_id"), req_snowflake(data, "id"))
    else {
        return;
    };
    fire(
        host,
        forward_name,
        "ssss",
        vec![
            text(guild_id),
            text(integration_id),
            text(capped_field(data, "name", 1024)),
            text(capped_field(data, "type", 1024)),
        ],
    );
}

fn on_integration_delete(host: &Host, data: &Json) {
    let (Some(guild_id), Some(integration_id), Ok(application_id)) = (
        req_snowflake(data, "guild_id"),
        req_snowflake(data, "id"),
        opt_snowflake(data, "application_id"),
    ) else {
        return;
    };
    fire(
        host,
        "DCC_OnIntegrationDelete",
        "sss",
        vec![text(guild_id), text(integration_id), text(application_id)],
    );
}

fn on_invite_create(host: &Host, state: &Shared, data: &Json) {
    let (Ok(guild_id), Some(channel_id), Some(code)) = (
        opt_snowflake(data, "guild_id"),
        req_snowflake(data, "channel_id"),
        req_string(data, "code").filter(|code| !code.is_empty() && code.len() <= 64),
    ) else {
        return;
    };
    let mut inviter_id = field(data, "inviter")
        .map(|inviter| str_field(inviter, "id"))
        .unwrap_or_default();
    if !inviter_id.is_empty() && !is_valid_snowflake(&inviter_id) {
        inviter_id.clear();
    }
    let max_age = int_field(data, "max_age", 0);
    let max_uses = int_field(data, "max_uses", 0);
    let uses = int_field(data, "uses", 0);
    let temporary = bool_field(data, "temporary");
    lock(state).cache.note_invite_created(Invite {
        code: code.clone(),
        guild_id: guild_id.clone(),
        channel_id: channel_id.clone(),
        inviter_id: inviter_id.clone(),
        uses,
        max_uses,
        max_age,
        temporary,
    });
    fire(
        host,
        "DCC_OnInviteCreate",
        "ssssiiii",
        vec![
            text(guild_id),
            text(channel_id),
            text(code),
            text(inviter_id),
            cell(max_age),
            cell(max_uses),
            boolean(temporary),
            cell(uses),
        ],
    );
}

fn on_invite_delete(host: &Host, state: &Shared, data: &Json) {
    let (Ok(guild_id), Some(channel_id), Some(code)) = (
        opt_snowflake(data, "guild_id"),
        req_snowflake(data, "channel_id"),
        req_string(data, "code").filter(|code| !code.is_empty() && code.len() <= 64),
    ) else {
        return;
    };
    lock(state).cache.note_invite_deleted(&code);
    fire(
        host,
        "DCC_OnInviteDelete",
        "sss",
        vec![text(guild_id), text(channel_id), text(code)],
    );
}

fn on_audit_log(host: &Host, data: &Json) {
    let (Some(guild_id), Some(entry_id), Ok(user_id), Ok(target_id)) = (
        req_snowflake(data, "guild_id"),
        req_snowflake(data, "id"),
        opt_snowflake(data, "user_id"),
        opt_snowflake(data, "target_id"),
    ) else {
        return;
    };
    fire(
        host,
        "DCC_OnGuildAuditLogEntryCreate",
        "sssiss",
        vec![
            text(guild_id),
            text(entry_id),
            text(user_id),
            cell(int_field(data, "action_type", -1)),
            text(target_id),
            text(capped_field(data, "reason", 1024)),
        ],
    );
}

// ---------------------------------------------------------------------------
// Emoji / sticker / soundboard / channel info
// ---------------------------------------------------------------------------

fn on_emojis_update(host: &Host, state: &Shared, data: &Json) {
    let (Some(guild_id), Some(emojis)) = (
        req_snowflake(data, "guild_id"),
        field(data, "emojis").filter(|value| value.is_array()),
    ) else {
        return;
    };
    let emoji_count = emojis.as_array().map_or(0, Vec::len) as i32;
    lock(state).cache.replace_guild_emojis(&guild_id, emojis);
    fire(
        host,
        "DCC_OnGuildEmojisUpdate",
        "si",
        vec![text(guild_id), cell(emoji_count)],
    );
}

fn on_stickers_update(host: &Host, state: &Shared, data: &Json) {
    let (Some(guild_id), Some(stickers)) = (
        req_snowflake(data, "guild_id"),
        field(data, "stickers").filter(|value| value.is_array()),
    ) else {
        return;
    };
    let sticker_count = stickers.as_array().map_or(0, Vec::len) as i32;
    lock(state)
        .cache
        .replace_guild_stickers(&guild_id, stickers);
    fire(
        host,
        "DCC_OnGuildStickersUpdate",
        "si",
        vec![text(guild_id), cell(sticker_count)],
    );
}

/// Normalisasi objek soundboard untuk cache: payload Discord memakai
/// `sound_id`, cache membaca `id`; `guild_id` di-stamp dari konteks.
fn normalize_sound(sound: &Json, guild_id: &str) -> Json {
    let mut sound = sound.clone();
    if let Some(obj) = sound.as_object_mut() {
        if !obj.contains_key("id") {
            if let Some(sound_id) = obj.get("sound_id").cloned() {
                obj.insert("id".to_string(), sound_id);
            }
        }
        obj.insert("guild_id".to_string(), json!(guild_id));
    }
    sound
}

fn on_sound(host: &Host, state: &Shared, data: &Json, forward_name: &str) {
    let Some(guild_id) = req_snowflake(data, "guild_id") else {
        return;
    };
    let Some(sound_id) = req_snowflake(data, "sound_id").or_else(|| req_snowflake(data, "id"))
    else {
        return;
    };
    let name = capped_field(data, "name", 128);
    lock(state)
        .cache
        .upsert_sound(&normalize_sound(data, &guild_id));
    fire(
        host,
        forward_name,
        "sss",
        vec![text(guild_id), text(sound_id), text(name)],
    );
}

fn on_sound_delete(host: &Host, state: &Shared, data: &Json) {
    let (Some(guild_id), Some(sound_id)) = (
        req_snowflake(data, "guild_id"),
        req_snowflake(data, "sound_id"),
    ) else {
        return;
    };
    lock(state).cache.remove_guild_sound(&guild_id, &sound_id);
    fire(
        host,
        "DCC_OnGuildSoundboardSoundDelete",
        "ss",
        vec![text(guild_id), text(sound_id)],
    );
}

fn on_sounds(host: &Host, state: &Shared, data: &Json, forward_name: &str) {
    let (Some(guild_id), Some(sounds)) = (
        req_snowflake(data, "guild_id"),
        array_field(data, "soundboard_sounds"),
    ) else {
        return;
    };
    let sound_count = sounds.len() as i32;
    let normalized = Json::Array(
        sounds
            .iter()
            .map(|sound| normalize_sound(sound, &guild_id))
            .collect(),
    );
    lock(state)
        .cache
        .replace_guild_sounds(&guild_id, &normalized);
    fire(
        host,
        forward_name,
        "si",
        vec![text(guild_id), cell(sound_count)],
    );
}

fn on_channel_info(host: &Host, data: &Json) {
    let Some(guild_id) = req_snowflake(data, "guild_id") else {
        return;
    };
    let channels_json = match field(data, "channels").filter(|value| value.is_array()) {
        Some(channels) => truncate_bytes(channels.to_string(), MAX_JSON_FORWARD_BYTES),
        None => "[]".to_string(),
    };
    fire(
        host,
        "DCC_OnChannelInfo",
        "ss",
        vec![text(guild_id), text(channels_json)],
    );
}

// ---------------------------------------------------------------------------
// Voice server / effect / status
// ---------------------------------------------------------------------------

fn clean_endpoint_token(value: String, cap: usize) -> String {
    if value.len() > cap || value.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        String::new()
    } else {
        value
    }
}

fn on_voice_server(host: &Host, state: &Shared, data: &Json, expose_voice_token: bool) {
    let Ok(guild_id) = opt_snowflake(data, "guild_id") else {
        return;
    };
    let endpoint = match field(data, "endpoint") {
        None | Some(Json::Null) => String::new(),
        Some(Json::String(endpoint)) if endpoint.len() <= 255 => {
            clean_endpoint_token(endpoint.clone(), 255)
        }
        Some(_) => return,
    };
    // Token voice adalah kredensial berumur pendek: hanya diteruskan
    // bila operator opt-in, tidak pernah di-cache/di-log.
    let token = if expose_voice_token {
        clean_endpoint_token(str_field(data, "token"), 512)
    } else {
        String::new()
    };
    if !guild_id.is_empty() {
        lock(state).cache.note_voice_server(&guild_id, &endpoint);
    }
    fire(
        host,
        "DCC_OnVoiceServerUpdate",
        "sss",
        vec![text(guild_id), text(endpoint), text(token)],
    );
}

fn on_voice_effect(host: &Host, data: &Json) {
    let (Ok(guild_id), Some(channel_id), Some(user_id)) = (
        opt_snowflake(data, "guild_id"),
        req_snowflake(data, "channel_id"),
        req_snowflake(data, "user_id"),
    ) else {
        return;
    };
    let (mut emoji_id, emoji_name, emoji_animated) = match field(data, "emoji") {
        Some(emoji) if emoji.is_object() => (
            str_field(emoji, "id"),
            capped_field(emoji, "name", 1024),
            bool_field(emoji, "animated"),
        ),
        _ => (String::new(), String::new(), false),
    };
    if !emoji_id.is_empty() && !is_valid_snowflake(&emoji_id) {
        emoji_id.clear();
    }
    let mut sound_id = str_field(data, "sound_id");
    if sound_id.is_empty() {
        if let Some(value) = field(data, "sound_id").and_then(Json::as_u64) {
            if value != 0 {
                sound_id = value.to_string();
            }
        }
    }
    if !sound_id.is_empty() && !is_valid_snowflake(&sound_id) {
        sound_id.clear();
    }
    let mut sound_volume = field(data, "sound_volume")
        .and_then(Json::as_f64)
        .unwrap_or(-1.0);
    if !(0.0..=1.0).contains(&sound_volume) {
        sound_volume = -1.0;
    }
    fire(
        host,
        "DCC_OnVoiceChannelEffectSend",
        "sssssiiisf",
        vec![
            text(guild_id),
            text(channel_id),
            text(user_id),
            text(emoji_id),
            text(emoji_name),
            boolean(emoji_animated),
            cell(int_field(data, "animation_type", -1)),
            cell(int_field(data, "animation_id", -1)),
            text(sound_id),
            Value::Float(sound_volume as f32),
        ],
    );
}

fn on_voice_channel_status(host: &Host, state: &Shared, data: &Json) {
    let (Ok(guild_id), Some(channel_id)) =
        (opt_snowflake(data, "guild_id"), req_snowflake(data, "id"))
    else {
        return;
    };
    let status = capped_field(data, "status", 1024);
    lock(state)
        .cache
        .note_voice_channel_status(&guild_id, &channel_id, &status);
    fire(
        host,
        "DCC_OnVoiceChannelStatusUpdate",
        "sss",
        vec![text(guild_id), text(channel_id), text(status)],
    );
}

fn on_voice_channel_start_time(host: &Host, state: &Shared, data: &Json) {
    let (Ok(guild_id), Some(channel_id)) =
        (opt_snowflake(data, "guild_id"), req_snowflake(data, "id"))
    else {
        return;
    };
    let start_time = match field(data, "voice_start_time") {
        Some(Json::String(value)) if value.len() <= 64 => value.clone(),
        Some(Json::String(_)) => String::new(),
        Some(value) => match value.as_i64() {
            Some(seconds) if seconds > 0 => seconds.to_string(),
            _ => String::new(),
        },
        None => String::new(),
    };
    lock(state)
        .cache
        .note_voice_channel_start_time(&guild_id, &channel_id, &start_time);
    fire(
        host,
        "DCC_OnVoiceChannelStartTimeUpdate",
        "sss",
        vec![text(guild_id), text(channel_id), text(start_time)],
    );
}

// ---------------------------------------------------------------------------
// Scheduled event / automod / entitlement / subscription
// (tanpa cache domain, persis natives_automod.cpp C++)
// ---------------------------------------------------------------------------

fn on_scheduled_event(host: &Host, data: &Json, forward_name: &str) {
    let (Some(guild_id), Some(event_id), Ok(channel_id), Ok(creator_id)) = (
        req_snowflake(data, "guild_id"),
        req_snowflake(data, "id"),
        opt_snowflake(data, "channel_id"),
        opt_snowflake(data, "creator_id"),
    ) else {
        return;
    };
    fire(
        host,
        forward_name,
        "sssssiissi",
        vec![
            text(guild_id),
            text(event_id),
            text(channel_id),
            text(creator_id),
            text(capped_field(data, "name", 256)),
            cell(int_field(data, "entity_type", -1)),
            cell(int_field(data, "status", -1)),
            text(capped_field(data, "scheduled_start_time", 64)),
            text(capped_field(data, "scheduled_end_time", 64)),
            cell(int_field(data, "user_count", -1)),
        ],
    );
}

fn on_scheduled_event_user(host: &Host, data: &Json, forward_name: &str) {
    let (Some(guild_id), Some(event_id), Some(user_id)) = (
        req_snowflake(data, "guild_id"),
        req_snowflake(data, "guild_scheduled_event_id"),
        req_snowflake(data, "user_id"),
    ) else {
        return;
    };
    fire(
        host,
        forward_name,
        "sss",
        vec![text(guild_id), text(event_id), text(user_id)],
    );
}

fn on_automod_rule(host: &Host, data: &Json, forward_name: &str) {
    let (Some(guild_id), Some(rule_id), Ok(creator_id)) = (
        req_snowflake(data, "guild_id"),
        req_snowflake(data, "id"),
        opt_snowflake(data, "creator_id"),
    ) else {
        return;
    };
    fire(
        host,
        forward_name,
        "sssiiis",
        vec![
            text(guild_id),
            text(rule_id),
            text(capped_field(data, "name", 256)),
            cell(int_field(data, "event_type", -1)),
            cell(int_field(data, "trigger_type", -1)),
            boolean(bool_field(data, "enabled")),
            text(creator_id),
        ],
    );
}

fn on_automod_action(host: &Host, data: &Json) {
    let (
        Some(guild_id),
        Some(rule_id),
        Some(user_id),
        Ok(channel_id),
        Ok(message_id),
        Ok(alert_message_id),
    ) = (
        req_snowflake(data, "guild_id"),
        req_snowflake(data, "rule_id"),
        req_snowflake(data, "user_id"),
        opt_snowflake(data, "channel_id"),
        opt_snowflake(data, "message_id"),
        opt_snowflake(data, "alert_system_message_id"),
    )
    else {
        return;
    };
    let action_type = field(data, "action")
        .filter(|action| action.is_object())
        .map_or(-1, |action| int_field(action, "type", -1));
    fire(
        host,
        "DCC_OnAutoModerationActionExecution",
        "ssisssssssi",
        vec![
            text(guild_id),
            text(rule_id),
            cell(int_field(data, "rule_trigger_type", -1)),
            text(user_id),
            text(channel_id),
            text(message_id),
            text(alert_message_id),
            text(capped_field(data, "content", 4096)),
            text(capped_field(data, "matched_keyword", 1024)),
            text(capped_field(data, "matched_content", 1024)),
            cell(action_type),
        ],
    );
}

fn on_entitlement(host: &Host, data: &Json, forward_name: &str) {
    let (Some(entitlement_id), Some(sku_id), Ok(application_id), Ok(user_id), Ok(guild_id)) = (
        req_snowflake(data, "id"),
        req_snowflake(data, "sku_id"),
        opt_snowflake(data, "application_id"),
        opt_snowflake(data, "user_id"),
        opt_snowflake(data, "guild_id"),
    ) else {
        return;
    };
    fire(
        host,
        forward_name,
        "sssssiiiss",
        vec![
            text(entitlement_id),
            text(sku_id),
            text(application_id),
            text(user_id),
            text(guild_id),
            cell(int_field(data, "type", -1)),
            boolean(bool_field(data, "deleted")),
            boolean(bool_field(data, "consumed")),
            text(capped_field(data, "starts_at", 64)),
            text(capped_field(data, "ends_at", 64)),
        ],
    );
}

fn join_snowflake_array(data: &Json, key: &str) -> String {
    let mut out = String::new();
    if let Some(items) = array_field(data, key) {
        for item in items {
            let Some(id) = item.as_str().filter(|id| is_valid_snowflake(id)) else {
                continue;
            };
            if !out.is_empty() {
                out.push(',');
            }
            out.push_str(id);
            if out.len() > 4096 {
                break;
            }
        }
    }
    out
}

fn on_subscription(host: &Host, data: &Json, forward_name: &str) {
    let (Some(subscription_id), Ok(user_id)) =
        (req_snowflake(data, "id"), opt_snowflake(data, "user_id"))
    else {
        return;
    };
    fire(
        host,
        forward_name,
        "ssssisss",
        vec![
            text(subscription_id),
            text(user_id),
            text(join_snowflake_array(data, "sku_ids")),
            text(join_snowflake_array(data, "entitlement_ids")),
            cell(int_field(data, "status", -1)),
            text(capped_field(data, "current_period_start", 64)),
            text(capped_field(data, "current_period_end", 64)),
            text(capped_field(data, "canceled_at", 64)),
        ],
    );
}

// ---------------------------------------------------------------------------
// Interaction / permissions / rate limited
// ---------------------------------------------------------------------------

/// Callback command ter-cache untuk (nama, guild interaction):
/// builder `commands` menyimpan `_callback`/`_guild_handle`/
/// `_guild_id` (konvensi natives_interaction). Command global hanya
/// cocok untuk interaction DM, command guild hanya guild itu
/// (`FindCommandIdByName` C++ membandingkan handle guild persis).
fn command_callback(inner: &crate::ctx::Inner, name: &str, guild: i32, guild_id: &str) -> String {
    for command in &inner.commands {
        if command.is_null() || str_field(command, "name") != name {
            continue;
        }
        let callback = str_field(command, "_callback");
        if callback.is_empty() {
            continue;
        }
        let entry_guild_id = str_field(command, "_guild_id");
        let entry_guild_handle = field(command, "_guild_handle")
            .and_then(Json::as_i64)
            .unwrap_or(0) as i32;
        let matches = if !entry_guild_id.is_empty() {
            entry_guild_id == guild_id
        } else if entry_guild_handle != INVALID_GUILD_ID {
            entry_guild_handle == guild
        } else {
            guild == INVALID_GUILD_ID && guild_id.is_empty()
        };
        if matches {
            return callback;
        }
    }
    String::new()
}

fn on_interaction_create(host: &Host, state: &Shared, data: &Json) {
    let (Some(kind), Some(interaction_id), Some(token)) = (
        field(data, "type").and_then(Json::as_i64),
        req_string(data, "id"),
        req_string(data, "token"),
    ) else {
        return;
    };
    let kind = kind as i32;
    let Some(data_obj) = field(data, "data").filter(|value| value.is_object()) else {
        return;
    };
    // Nama generik: command_name (type 2/4) atau custom_id (3/5).
    let generic_name = match kind {
        2 | 4 => req_string(data_obj, "name"),
        3 | 5 => req_string(data_obj, "custom_id"),
        _ => return, // ping dll tidak disurface ke Pawn
    };
    let Some(generic_name) = generic_name else {
        return;
    };
    let user_json = field(data, "member")
        .and_then(|member| field(member, "user"))
        .filter(|user| user.is_object())
        .or_else(|| field(data, "user").filter(|user| user.is_object()));
    if user_json.is_none() {
        return;
    }

    // Auto-defer type 2 harus keluar sebelum forward (batas 3 dtk
    // Discord); C++ mempostingnya dari thread WebSocket sebelum
    // dispatch main thread.
    let auto_deferred = kind == 2
        && crate::natives_interaction::auto_defer_commands()
        && crate::ctx::rest_async(
            host,
            state,
            Method::Post,
            format!("/interactions/{interaction_id}/{token}/callback"),
            Some(json!({"type": 5})),
            String::new(),
            String::new(),
            Vec::new(),
            |_, _| {},
        ) != 0;

    let (interaction, user, guild, guild_id) = {
        let mut inner = lock(state);
        let interaction = inner.cache.add_interaction(data);
        if interaction == crate::cache::INVALID_INTERACTION_ID {
            return;
        }
        if auto_deferred {
            if let Some(entry) = inner.cache.interaction_mut(interaction) {
                entry.responded = true;
            }
        }
        let (user, guild, guild_id) = inner
            .cache
            .interaction(interaction)
            .map(|entry| (entry.user, entry.guild, entry.guild_id.clone()))
            .unwrap_or((INVALID_USER_ID, INVALID_GUILD_ID, String::new()));
        (interaction, user, guild, guild_id)
    };
    if user == INVALID_USER_ID {
        lock(state).cache.remove_interaction(interaction);
        return;
    }

    let previous = CURRENT_INTERACTION.swap(interaction, Ordering::Relaxed);
    // Generik dulu untuk setiap interaction yang disurface.
    fire(
        host,
        "DCC_OnInteractionCreate",
        "iiis",
        vec![
            cell(interaction),
            cell(user),
            cell(kind),
            text(generic_name.clone()),
        ],
    );
    match kind {
        2 => {
            let callback = {
                let inner = lock(state);
                command_callback(&inner, &generic_name, guild, &guild_id)
            };
            if !callback.is_empty() {
                fire(host, &callback, "ii", vec![cell(interaction), cell(user)]);
            }
        }
        4 => fire(
            host,
            "DCC_OnAutocomplete",
            "iis",
            vec![cell(interaction), cell(user), text(generic_name)],
        ),
        _ => fire(
            host,
            "DCC_OnInteraction",
            "iiis",
            vec![
                cell(interaction),
                cell(user),
                cell(kind),
                text(generic_name),
            ],
        ),
    }
    CURRENT_INTERACTION.store(previous, Ordering::Relaxed);
    // Interaction tetap ter-cache 15 menit (umur token) untuk
    // followup/original natives; prune di cache.add_interaction.
}

fn on_app_command_permissions(host: &Host, data: &Json) {
    let (Some(command_id), Some(guild_id), Some(permissions)) = (
        req_snowflake(data, "id"),
        req_snowflake(data, "guild_id"),
        field(data, "permissions").filter(|value| value.is_array()),
    ) else {
        return;
    };
    let permissions_json = permissions.to_string();
    if permissions_json.len() > MAX_JSON_FORWARD_BYTES {
        return;
    }
    fire(
        host,
        "DCC_OnApplicationCommandPermissionsUpdate",
        "sss",
        vec![text(command_id), text(guild_id), text(permissions_json)],
    );
}

fn on_rate_limited(host: &Host, data: &Json) {
    let Some(opcode) = field(data, "opcode").and_then(Json::as_i64) else {
        return;
    };
    let retry_after = field(data, "retry_after")
        .and_then(Json::as_f64)
        .unwrap_or(0.0)
        .max(0.0);
    let guild_id = field(data, "meta")
        .and_then(|meta| req_snowflake(meta, "guild_id"))
        .unwrap_or_default();
    fire(
        host,
        "DCC_OnRateLimited",
        "ifs",
        vec![
            cell(opcode as i32),
            Value::Float(retry_after as f32),
            text(guild_id),
        ],
    );
}

// ---------------------------------------------------------------------------
// Test
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) mod test_support {
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex, MutexGuard};

    use samp_plugin_sdk::abi::{
        SampArg, SampCallbackFn, SampHostApi, ARG_ARRAY, ARG_CELL, ARG_FLOAT, ARG_STR, SAMP_OK,
    };
    use samp_plugin_sdk::Host;

    /// Serialisasi test yang menyentuh state global dispatch
    /// (initial-guild latch, auto-defer, sender transport).
    static SERIAL: Mutex<()> = Mutex::new(());

    pub(crate) fn serial() -> MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[derive(Debug, Clone, PartialEq)]
    pub(crate) enum RecordArg {
        Cell(i32),
        Float(f32),
        Str(String),
        Array(Vec<i32>),
    }

    #[derive(Debug, Clone, PartialEq)]
    pub(crate) struct RecordedForward {
        pub name: String,
        pub sig: String,
        pub args: Vec<RecordArg>,
    }

    pub(crate) struct Record {
        pub forwards: Vec<RecordedForward>,
        pub logs: Vec<String>,
        /// spawn_async yang disimpan (tidak dijalankan): REST
        /// auto-defer tidak boleh benar-benar ke jaringan di test.
        pub spawned_stored: usize,
        /// spawn_async dijalankan di thread (transport loop).
        pub spawn_in_thread: bool,
        /// Hook yang jalan di dalam call_forward (meniru script
        /// Pawn memanggil native dari forward).
        pub hook: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    }

    impl Record {
        pub fn names(&self) -> Vec<&str> {
            self.forwards.iter().map(|f| f.name.as_str()).collect()
        }
        pub fn find(&self, name: &str) -> Option<&RecordedForward> {
            self.forwards.iter().find(|f| f.name == name)
        }
    }

    pub(crate) struct FakeHost {
        api: Box<SampHostApi>,
        pub record: Arc<Mutex<Record>>,
    }

    fn record_of(ctx: *mut c_void) -> Arc<Mutex<Record>> {
        // SAFETY: ctx adalah Arc<Mutex<Record>> yang di-leak
        // FakeHost::new dan hidup selama proses test.
        unsafe { Arc::from_raw(ctx as *const Mutex<Record>) }
    }

    unsafe extern "C" fn fake_log(ctx: *mut c_void, _level: u32, msg: *const u8, len: u32) {
        let record = record_of(ctx);
        let text =
            String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(msg, len as usize) })
                .into_owned();
        record.lock().unwrap().logs.push(text);
        std::mem::forget(record);
    }

    unsafe extern "C" fn fake_call_forward(
        ctx: *mut c_void,
        _target: u32,
        name: *const u8,
        name_len: u32,
        sig: *const u8,
        sig_len: u32,
        args: *const SampArg,
        arg_count: u32,
        out_retval: *mut i32,
    ) -> i32 {
        let record = record_of(ctx);
        let name =
            String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(name, name_len as usize) })
                .into_owned();
        let sig =
            String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(sig, sig_len as usize) })
                .into_owned();
        let raw_args = if arg_count == 0 {
            &[][..]
        } else {
            unsafe { std::slice::from_raw_parts(args, arg_count as usize) }
        };
        let decoded = raw_args
            .iter()
            .map(|arg| match arg.kind {
                ARG_CELL => RecordArg::Cell(arg.cell),
                ARG_FLOAT => RecordArg::Float(f32::from_bits(arg.cell as u32)),
                ARG_STR => RecordArg::Str(
                    String::from_utf8_lossy(unsafe {
                        std::slice::from_raw_parts(arg.ptr, arg.len as usize)
                    })
                    .into_owned(),
                ),
                ARG_ARRAY => RecordArg::Array(
                    unsafe { std::slice::from_raw_parts(arg.ptr as *const i32, arg.len as usize) }
                        .to_vec(),
                ),
                other => panic!("kind argumen tidak dikenal {other}"),
            })
            .collect();
        let hook = {
            let mut record = record.lock().unwrap();
            record.forwards.push(RecordedForward {
                name: name.clone(),
                sig,
                args: decoded,
            });
            record.hook.clone()
        };
        std::mem::forget(record);
        if !out_retval.is_null() {
            unsafe { *out_retval = 1 };
        }
        if let Some(hook) = hook {
            hook(&name);
        }
        SAMP_OK
    }

    unsafe extern "C" fn fake_post_main(
        _ctx: *mut c_void,
        cb: SampCallbackFn,
        user_data: *mut c_void,
    ) -> i32 {
        // Main thread test = thread pemanggil.
        unsafe { cb(user_data) };
        SAMP_OK
    }

    unsafe extern "C" fn fake_spawn(
        ctx: *mut c_void,
        cb: SampCallbackFn,
        user_data: *mut c_void,
    ) -> i32 {
        let record = record_of(ctx);
        let in_thread = {
            let mut record = record.lock().unwrap();
            if record.spawn_in_thread {
                true
            } else {
                record.spawned_stored += 1;
                false
            }
        };
        std::mem::forget(record);
        if in_thread {
            let cb_addr = cb as usize;
            let data_addr = user_data as usize;
            std::thread::spawn(move || {
                let cb: SampCallbackFn = unsafe { std::mem::transmute(cb_addr) };
                unsafe { cb(data_addr as *mut c_void) };
            });
        }
        // Mode simpan: closure sengaja di-leak (tidak dijalankan),
        // sama seperti host yang menolak tanpa membebaskan.
        SAMP_OK
    }

    unsafe extern "C" fn fake_tick(_ctx: *mut c_void) -> u32 {
        0
    }

    impl FakeHost {
        pub fn new(spawn_in_thread: bool) -> Self {
            let record = Arc::new(Mutex::new(Record {
                forwards: Vec::new(),
                logs: Vec::new(),
                spawned_stored: 0,
                spawn_in_thread,
                hook: None,
            }));
            let ctx = Arc::into_raw(Arc::clone(&record)) as *mut c_void;
            let api = Box::new(SampHostApi {
                struct_size: std::mem::size_of::<SampHostApi>() as u32,
                abi_major: 1,
                abi_minor: 0,
                ctx,
                log: Some(fake_log),
                register_native: None,
                call_forward: Some(fake_call_forward),
                write_string_out: None,
                write_array_out: None,
                write_ref: None,
                post_main_thread: Some(fake_post_main),
                spawn_async: Some(fake_spawn),
                set_timer: None,
                cancel_timer: None,
                config_get: None,
                tick_count: Some(fake_tick),
                max_players: None,
                call_core_native: None,
                get_player_state: None,
            });
            Self { api, record }
        }

        pub fn host(&self) -> Host {
            // SAFETY: api hidup selama FakeHost; ctx di-leak.
            unsafe { Host::from_raw(&*self.api) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{serial, FakeHost, RecordArg};
    use super::*;
    use crate::ctx::Inner;
    use std::collections::HashSet;
    use std::sync::Arc;

    const G: &str = "100000000000000001";
    const G2: &str = "100000000000000002";
    const U: &str = "200000000000000001";
    const U2: &str = "200000000000000002";
    const BOT: &str = "900000000000000001";
    const C: &str = "300000000000000001";
    const CV: &str = "300000000000000002";
    const R: &str = "400000000000000001";
    const M: &str = "500000000000000001";

    fn state() -> Shared {
        Arc::new(Mutex::new(Inner::default()))
    }

    fn dispatch(
        fake: &FakeHost,
        state: &Shared,
        name: &str,
        data: Json,
        raw: bool,
        expose_voice: bool,
    ) {
        dispatch_event(
            &fake.host(),
            state,
            GatewayEvent::from_dispatch(name, data),
            raw,
            expose_voice,
        );
    }

    fn user_json(id: &str, username: &str) -> Json {
        json!({"id": id, "username": username, "discriminator": "0"})
    }

    fn ready_payload() -> Json {
        json!({
            "session_id": "sess-1",
            "resume_gateway_url": "wss://gateway-us-east1-d.discord.gg",
            "application": {"id": BOT, "flags": 12345},
            "user": {"id": BOT, "username": "botku", "discriminator": "0", "bot": true},
            "guilds": [{"id": G, "unavailable": true}],
            "private_channels": [{"id": "300000000000000009", "type": 1,
                                  "recipients": [user_json(U, "farhan")]}]
        })
    }

    fn guild_create_payload() -> Json {
        json!({
            "id": G, "name": "Guild Satu", "owner_id": U, "member_count": 1,
            "roles": [{"id": R, "name": "@everyone", "permissions": "0"}],
            "channels": [
                {"id": C, "type": 0, "name": "umum", "guild_id": G},
                {"id": CV, "type": 2, "name": "voice", "guild_id": G}
            ],
            "members": [{"user": user_json(U, "farhan"), "roles": [R]}],
            "emojis": [{"id": "600000000000000001", "name": "api"}],
            "stickers": [],
            "presences": [{"user": {"id": U}, "status": "online",
                           "activities": [], "client_status": {}}],
            "voice_states": []
        })
    }

    /// READY + GUILD_CREATE awal: cache terisi, forward guild awal
    /// ditekan, OnReady menyala dengan argumen persis.
    fn boot(fake: &FakeHost, state: &Shared) {
        reset_dispatch_state();
        dispatch(fake, state, "READY", ready_payload(), false, false);
        dispatch(
            fake,
            state,
            "GUILD_CREATE",
            guild_create_payload(),
            false,
            false,
        );
    }

    #[test]
    fn ready_dan_guild_create_awal() {
        let _serial = serial();
        let fake = FakeHost::new(false);
        let state = state();
        boot(&fake, &state);

        let record = fake.record.lock().unwrap();
        assert_eq!(record.names(), vec!["DCC_OnReady"]);
        let ready = record.find("DCC_OnReady").unwrap();
        assert_eq!(ready.sig, "sss");
        assert_eq!(
            ready.args,
            vec![
                RecordArg::Str("sess-1".into()),
                RecordArg::Str("wss://gateway-us-east1-d.discord.gg".into()),
                RecordArg::Str(BOT.into()),
            ]
        );
        drop(record);

        let inner = lock(&state);
        assert!(inner.ready);
        assert_eq!(inner.bot_id, BOT);
        assert_eq!(inner.application_id, BOT);
        assert_eq!(inner.cache.application_id, BOT);
        assert_ne!(inner.cache.bot_user, INVALID_USER_ID);
        let guild = inner.cache.guild_handle(G);
        assert_ne!(guild, INVALID_GUILD_ID);
        assert_eq!(inner.cache.guild(guild).unwrap().name, "Guild Satu");
        assert_ne!(inner.cache.channel_handle(C), INVALID_CHANNEL_ID);
        assert_ne!(inner.cache.user_handle(U), INVALID_USER_ID);
        assert_eq!(inner.cache.guild_emoji_count(G), 1);
        assert_eq!(
            inner.cache.member_presence(G, U).map(|p| p.status.as_str()),
            Some("online")
        );
        drop(inner);
        assert_eq!(application_flags(), Some(12345));

        // Guild baru sesudah inisialisasi: forward menyala.
        dispatch(
            &fake,
            &state,
            "GUILD_CREATE",
            json!({"id": G2, "name": "Guild Dua", "member_count": 0,
                   "roles": [], "channels": [], "members": []}),
            false,
            false,
        );
        // Guild yang sudah ter-cache: tidak menyala lagi.
        dispatch(
            &fake,
            &state,
            "GUILD_CREATE",
            guild_create_payload(),
            false,
            false,
        );
        let record = fake.record.lock().unwrap();
        assert_eq!(record.names(), vec!["DCC_OnReady", "DCC_OnGuildCreate"]);
    }

    #[test]
    fn message_create_dihapus_sesudah_forward_kecuali_persistent() {
        let _serial = serial();
        let fake = FakeHost::new(false);
        let state = state();
        boot(&fake, &state);
        let payload = json!({
            "id": M, "channel_id": C, "guild_id": G,
            "author": user_json(U, "farhan"), "content": "halo",
            "tts": false, "mention_everyone": false, "type": 0
        });
        dispatch(
            &fake,
            &state,
            "MESSAGE_CREATE",
            payload.clone(),
            false,
            false,
        );
        {
            let inner = lock(&state);
            assert_eq!(inner.cache.message_handle(M), INVALID_MESSAGE_ID);
        }
        // Script membuat persistent di dalam forward: message bertahan.
        let hook_state = Arc::clone(&state);
        fake.record.lock().unwrap().hook = Some(Arc::new(move |name: &str| {
            if name == "DCC_OnMessageCreate" {
                let mut inner = lock(&hook_state);
                let handle = inner.cache.message_handle(M);
                assert_ne!(handle, INVALID_MESSAGE_ID);
                inner.cache.set_message_persistent(handle, true);
            }
        }));
        dispatch(&fake, &state, "MESSAGE_CREATE", payload, false, false);
        fake.record.lock().unwrap().hook = None;
        let inner = lock(&state);
        assert_ne!(inner.cache.message_handle(M), INVALID_MESSAGE_ID);
        let record = fake.record.lock().unwrap();
        assert_eq!(
            record
                .names()
                .iter()
                .filter(|name| **name == "DCC_OnMessageCreate")
                .count(),
            2
        );
    }

    #[test]
    fn interaction_auto_defer_dan_urutan_generik_spesifik() {
        let _serial = serial();
        crate::natives_interaction::set_auto_defer_commands(true);
        let fake = FakeHost::new(false);
        let state = state();
        boot(&fake, &state);
        {
            let mut inner = lock(&state);
            inner.token = "token-test".into();
            inner.rest = Some(crate::rest::RestClient::new("token-test"));
            inner.commands.push(json!({
                "name": "ping", "_callback": "OnPingCommand",
                "_guild_handle": 0, "_guild_id": ""
            }));
        }
        // Type 2 di DM (command global): defer + generik + callback.
        dispatch(
            &fake,
            &state,
            "INTERACTION_CREATE",
            json!({
                "id": "700000000000000001", "application_id": BOT, "type": 2,
                "token": "interaction-token", "channel_id": "300000000000000009",
                "user": user_json(U, "farhan"),
                "data": {"name": "ping", "options": []}
            }),
            false,
            false,
        );
        {
            let record = fake.record.lock().unwrap();
            assert_eq!(record.spawned_stored, 1, "defer REST harus diantrekan");
            let names: Vec<&str> = record
                .names()
                .into_iter()
                .filter(|name| *name != "DCC_OnReady")
                .collect();
            assert_eq!(names, vec!["DCC_OnInteractionCreate", "OnPingCommand"]);
            let generic = record.find("DCC_OnInteractionCreate").unwrap();
            assert_eq!(generic.sig, "iiis");
            assert_eq!(generic.args[2], RecordArg::Cell(2));
            assert_eq!(generic.args[3], RecordArg::Str("ping".into()));
        }
        {
            let inner = lock(&state);
            let interaction = inner
                .cache
                .find_interaction_by_snowflake("700000000000000001")
                .expect("interaction ter-cache");
            assert!(interaction.responded, "auto-defer menandai responded");
        }
        // Type 3: generik (custom_id) lalu DCC_OnInteraction, tanpa defer.
        dispatch(
            &fake,
            &state,
            "INTERACTION_CREATE",
            json!({
                "id": "700000000000000002", "application_id": BOT, "type": 3,
                "token": "interaction-token", "guild_id": G, "channel_id": C,
                "member": {"user": user_json(U, "farhan"), "roles": []},
                "data": {"custom_id": "tombol-1", "component_type": 2}
            }),
            false,
            false,
        );
        let record = fake.record.lock().unwrap();
        assert_eq!(record.spawned_stored, 1);
        let names = record.names();
        assert_eq!(
            &names[names.len() - 2..],
            ["DCC_OnInteractionCreate", "DCC_OnInteraction"]
        );
        let generic = record.forwards.iter().rev().nth(1).unwrap();
        assert_eq!(generic.args[3], RecordArg::Str("tombol-1".into()));
    }

    #[test]
    fn member_add_remove_voice_dan_raw_on_off() {
        let _serial = serial();
        let fake = FakeHost::new(false);
        let state = state();
        boot(&fake, &state);
        fake.record.lock().unwrap().forwards.clear();

        let member = json!({
            "guild_id": G, "user": user_json(U2, "baru"), "roles": [],
            "joined_at": "2026-12-28T00:00:00.000000+00:00"
        });
        dispatch(&fake, &state, "GUILD_MEMBER_ADD", member, true, false);
        dispatch(
            &fake,
            &state,
            "VOICE_STATE_UPDATE",
            json!({
                "guild_id": G, "user_id": U2, "channel_id": CV,
                "session_id": "voice-sess", "mute": false, "deaf": false,
                "self_mute": true, "self_deaf": false, "self_stream": false,
                "self_video": false, "suppress": false,
                "request_to_speak_timestamp": null
            }),
            false,
            false,
        );
        dispatch(
            &fake,
            &state,
            "GUILD_MEMBER_REMOVE",
            json!({"guild_id": G, "user": user_json(U2, "baru")}),
            false,
            false,
        );
        // Event tak dikenal: hanya raw.
        dispatch(
            &fake,
            &state,
            "EVENT_MASA_DEPAN",
            json!({"x": 1}),
            true,
            false,
        );
        dispatch(
            &fake,
            &state,
            "EVENT_MASA_DEPAN",
            json!({"x": 1}),
            false,
            false,
        );

        let record = fake.record.lock().unwrap();
        assert_eq!(
            record.names(),
            vec![
                "DCC_OnGuildMemberAdd",
                "DCC_OnRawGatewayEvent",
                "DCC_OnGuildMemberVoiceUpdate",
                "DCC_OnVoiceStateUpdate",
                "DCC_OnGuildMemberRemove",
                "DCC_OnRawGatewayEvent",
            ]
        );
        let voice = record.find("DCC_OnVoiceStateUpdate").unwrap();
        assert_eq!(voice.sig, "iiisssiiiiiiiss");
        assert_eq!(voice.args[3], RecordArg::Str(G.into()));
        assert_eq!(voice.args[8], RecordArg::Cell(1), "self_mute");
        let raw = record.find("DCC_OnRawGatewayEvent").unwrap();
        assert_eq!(raw.args[0], RecordArg::Str("GUILD_MEMBER_ADD".into()));
        drop(record);
        let inner = lock(&state);
        let guild = inner.cache.guild_handle(G);
        let user = inner.cache.user_handle(U2);
        assert!(inner.cache.member(guild, user).is_none(), "member terhapus");
        assert_eq!(
            inner
                .cache
                .voice_state(G, U2)
                .map(|v| v.channel_id.as_str()),
            Some(CV)
        );
    }

    /// Fixture menyeluruh: semua 83 forward ledger menyala dari
    /// dispatch gateway (tanpa jaringan; auto-defer dimatikan di
    /// sini karena sudah dibuktikan test interaction).
    #[test]
    fn coverage_83_forward() {
        let _serial = serial();
        crate::natives_interaction::set_auto_defer_commands(false);
        let fake = FakeHost::new(false);
        let state = state();
        boot(&fake, &state);
        let d = |name: &str, data: Json| dispatch(&fake, &state, name, data, true, false);

        d(
            "GUILD_CREATE",
            json!({"id": G2, "name": "Dua", "member_count": 0,
                                 "roles": [], "channels": [], "members": []}),
        );
        d("GUILD_UPDATE", json!({"id": G, "name": "Guild Satu Baru"}));
        d(
            "GUILD_ROLE_CREATE",
            json!({"guild_id": G, "role": {"id": "400000000000000002", "name": "mod"}}),
        );
        d(
            "GUILD_ROLE_UPDATE",
            json!({"guild_id": G, "role": {"id": "400000000000000002", "name": "mod2"}}),
        );
        d(
            "GUILD_ROLE_DELETE",
            json!({"guild_id": G, "role_id": "400000000000000002"}),
        );
        d(
            "CHANNEL_CREATE",
            json!({"id": "300000000000000010", "type": 0, "name": "baru", "guild_id": G}),
        );
        d(
            "CHANNEL_UPDATE",
            json!({"id": "300000000000000010", "type": 0, "name": "baru2", "guild_id": G}),
        );
        d(
            "CHANNEL_DELETE",
            json!({"id": "300000000000000010", "type": 0, "name": "baru2", "guild_id": G}),
        );
        d(
            "THREAD_CREATE",
            json!({"id": "300000000000000003", "type": 11, "name": "thread", "guild_id": G, "parent_id": C}),
        );
        d(
            "THREAD_UPDATE",
            json!({"id": "300000000000000003", "type": 11, "name": "thread2", "guild_id": G, "parent_id": C}),
        );
        d(
            "THREAD_MEMBER_UPDATE",
            json!({"id": "300000000000000003", "user_id": U, "flags": 0, "guild_id": G}),
        );
        d(
            "THREAD_MEMBERS_UPDATE",
            json!({"id": "300000000000000003", "guild_id": G, "member_count": 2,
                                          "added_members": [{"id": "300000000000000003", "user_id": U2}],
                                          "removed_member_ids": []}),
        );
        d(
            "THREAD_LIST_SYNC",
            json!({"guild_id": G, "channel_ids": [C],
                                     "threads": [{"id": "300000000000000003", "type": 11, "name": "thread2", "guild_id": G, "parent_id": C}],
                                     "members": []}),
        );
        d(
            "THREAD_DELETE",
            json!({"id": "300000000000000003", "guild_id": G, "parent_id": C, "type": 11}),
        );
        d(
            "STAGE_INSTANCE_CREATE",
            json!({"id": "800000000000000001", "guild_id": G, "channel_id": CV, "topic": "ngobrol", "privacy_level": 2}),
        );
        d(
            "STAGE_INSTANCE_UPDATE",
            json!({"id": "800000000000000001", "guild_id": G, "channel_id": CV, "topic": "ngobrol2", "privacy_level": 2}),
        );
        d(
            "STAGE_INSTANCE_DELETE",
            json!({"id": "800000000000000001", "guild_id": G, "channel_id": CV, "topic": "ngobrol2", "privacy_level": 2}),
        );

        d(
            "GUILD_MEMBER_ADD",
            json!({"guild_id": G, "user": user_json(U2, "baru"), "roles": []}),
        );
        d(
            "GUILD_MEMBER_UPDATE",
            json!({"guild_id": G, "user": user_json(U2, "baru"), "roles": [], "nick": "Baru"}),
        );
        d(
            "PRESENCE_UPDATE",
            json!({"guild_id": G, "user": {"id": U2}, "status": "idle",
                                    "activities": [], "client_status": {"desktop": "idle"}}),
        );
        d(
            "VOICE_STATE_UPDATE",
            json!({"guild_id": G, "user_id": U2, "channel_id": CV,
                                       "session_id": "s", "self_mute": false}),
        );
        d(
            "GUILD_MEMBER_REMOVE",
            json!({"guild_id": G, "user": user_json(U2, "baru")}),
        );
        d(
            "USER_UPDATE",
            json!({"id": BOT, "username": "botku2", "discriminator": "0", "bot": true}),
        );

        // Message persistent untuk legacy delete/reaction.
        {
            let mut inner = lock(&state);
            let handle = inner.cache.add_message(&json!({
                "id": M, "channel_id": C, "guild_id": G,
                "author": user_json(U, "farhan"), "content": "halo",
                "tts": false, "mention_everyone": false, "type": 0
            }));
            assert_ne!(handle, INVALID_MESSAGE_ID);
            inner.cache.set_message_persistent(handle, true);
        }
        d(
            "MESSAGE_CREATE",
            json!({"id": "500000000000000002", "channel_id": C, "guild_id": G,
                                   "author": user_json(U, "farhan"), "content": "hai",
                                   "tts": false, "mention_everyone": false, "type": 0}),
        );
        d(
            "MESSAGE_UPDATE",
            json!({"id": M, "channel_id": C, "guild_id": G, "content": "halo2"}),
        );
        d(
            "MESSAGE_REACTION_ADD",
            json!({"message_id": M, "channel_id": C, "guild_id": G,
                                         "user_id": U, "emoji": {"id": null, "name": "🔥"},
                                         "burst": false, "type": 0}),
        );
        d(
            "CHANNEL_PINS_UPDATE",
            json!({"channel_id": C, "guild_id": G,
                                        "last_pin_timestamp": "2026-12-28T00:00:00+00:00"}),
        );
        d(
            "MESSAGE_POLL_VOTE_ADD",
            json!({"message_id": M, "channel_id": C, "guild_id": G, "user_id": U, "answer_id": 1}),
        );
        d(
            "MESSAGE_POLL_VOTE_REMOVE",
            json!({"message_id": M, "channel_id": C, "guild_id": G, "user_id": U, "answer_id": 1}),
        );
        d(
            "TYPING_START",
            json!({"channel_id": C, "guild_id": G, "user_id": U, "timestamp": 1798765432}),
        );
        d(
            "MESSAGE_DELETE_BULK",
            json!({"channel_id": C, "guild_id": G,
                                        "ids": ["500000000000000010", "500000000000000011"]}),
        );
        d(
            "MESSAGE_DELETE",
            json!({"id": M, "channel_id": C, "guild_id": G}),
        );

        d(
            "GUILD_BAN_ADD",
            json!({"guild_id": G, "user": user_json(U2, "baru")}),
        );
        d(
            "GUILD_BAN_REMOVE",
            json!({"guild_id": G, "user": user_json(U2, "baru")}),
        );
        d("GUILD_INTEGRATIONS_UPDATE", json!({"guild_id": G}));
        d(
            "INTEGRATION_CREATE",
            json!({"guild_id": G, "id": "810000000000000001", "name": "twitch", "type": "twitch"}),
        );
        d(
            "INTEGRATION_UPDATE",
            json!({"guild_id": G, "id": "810000000000000001", "name": "twitch", "type": "twitch"}),
        );
        d(
            "INTEGRATION_DELETE",
            json!({"guild_id": G, "id": "810000000000000001", "application_id": BOT}),
        );
        d("WEBHOOKS_UPDATE", json!({"guild_id": G, "channel_id": C}));
        d(
            "INVITE_CREATE",
            json!({"guild_id": G, "channel_id": C, "code": "abc123",
                                  "inviter": user_json(U, "farhan"), "max_age": 3600,
                                  "max_uses": 10, "temporary": false, "uses": 0}),
        );
        d(
            "INVITE_DELETE",
            json!({"guild_id": G, "channel_id": C, "code": "abc123"}),
        );
        d(
            "GUILD_AUDIT_LOG_ENTRY_CREATE",
            json!({"guild_id": G, "id": "820000000000000001",
                                                 "user_id": U, "action_type": 20,
                                                 "target_id": U2, "reason": "spam"}),
        );
        d(
            "GUILD_EMOJIS_UPDATE",
            json!({"guild_id": G, "emojis": [{"id": "600000000000000001", "name": "api"}]}),
        );
        d(
            "GUILD_STICKERS_UPDATE",
            json!({"guild_id": G, "stickers": []}),
        );
        d(
            "GUILD_SOUNDBOARD_SOUND_CREATE",
            json!({"guild_id": G, "sound_id": "610000000000000001",
                                                  "name": "airhorn", "volume": 0.5, "available": true}),
        );
        d(
            "GUILD_SOUNDBOARD_SOUND_UPDATE",
            json!({"guild_id": G, "sound_id": "610000000000000001",
                                                  "name": "airhorn2", "volume": 0.5, "available": true}),
        );
        d(
            "GUILD_SOUNDBOARD_SOUNDS_UPDATE",
            json!({"guild_id": G, "soundboard_sounds": [
            {"sound_id": "610000000000000001", "name": "airhorn2", "volume": 0.5, "available": true}]}),
        );
        d(
            "SOUNDBOARD_SOUNDS",
            json!({"guild_id": G, "soundboard_sounds": [
            {"sound_id": "610000000000000001", "name": "airhorn2", "volume": 0.5, "available": true}]}),
        );
        d(
            "GUILD_SOUNDBOARD_SOUND_DELETE",
            json!({"guild_id": G, "sound_id": "610000000000000001"}),
        );
        d(
            "CHANNEL_INFO",
            json!({"guild_id": G, "channels": [{"id": CV, "status": "santai",
                                                              "voice_start_time": 1798765432}]}),
        );
        d(
            "VOICE_SERVER_UPDATE",
            json!({"guild_id": G, "endpoint": "voice.discord.gg:443",
                                        "token": "voice-token-rahasia"}),
        );
        d(
            "VOICE_CHANNEL_EFFECT_SEND",
            json!({"guild_id": G, "channel_id": CV, "user_id": U,
                                              "emoji": {"id": null, "name": "🎉", "animated": false},
                                              "animation_type": 1, "animation_id": 2,
                                              "sound_id": "610000000000000001", "sound_volume": 0.5}),
        );
        d(
            "VOICE_CHANNEL_STATUS_UPDATE",
            json!({"id": CV, "guild_id": G, "status": "santai"}),
        );
        d(
            "VOICE_CHANNEL_START_TIME_UPDATE",
            json!({"id": CV, "guild_id": G,
                                                    "voice_start_time": 1798765432}),
        );

        for (event, _) in [
            ("GUILD_SCHEDULED_EVENT_CREATE", ()),
            ("GUILD_SCHEDULED_EVENT_UPDATE", ()),
            ("GUILD_SCHEDULED_EVENT_DELETE", ()),
        ] {
            d(
                event,
                json!({"guild_id": G, "id": "830000000000000001", "channel_id": CV,
                            "creator_id": U, "name": "event", "entity_type": 2, "status": 1,
                            "scheduled_start_time": "2026-12-29T00:00:00+00:00",
                            "scheduled_end_time": null, "user_count": 3}),
            );
        }
        d(
            "GUILD_SCHEDULED_EVENT_USER_ADD",
            json!({"guild_id": G,
                                                   "guild_scheduled_event_id": "830000000000000001",
                                                   "user_id": U}),
        );
        d(
            "GUILD_SCHEDULED_EVENT_USER_REMOVE",
            json!({"guild_id": G,
                                                      "guild_scheduled_event_id": "830000000000000001",
                                                      "user_id": U}),
        );
        for event in [
            "AUTO_MODERATION_RULE_CREATE",
            "AUTO_MODERATION_RULE_UPDATE",
            "AUTO_MODERATION_RULE_DELETE",
        ] {
            d(
                event,
                json!({"guild_id": G, "id": "840000000000000001", "name": "rule",
                            "event_type": 1, "trigger_type": 1, "enabled": true,
                            "creator_id": U}),
            );
        }
        d(
            "AUTO_MODERATION_ACTION_EXECUTION",
            json!({
            "guild_id": G, "rule_id": "840000000000000001", "rule_trigger_type": 1,
            "user_id": U, "channel_id": C, "message_id": M,
            "alert_system_message_id": null, "content": "isi",
            "matched_keyword": "kata", "matched_content": "kata",
            "action": {"type": 1}}),
        );
        for event in [
            "ENTITLEMENT_CREATE",
            "ENTITLEMENT_UPDATE",
            "ENTITLEMENT_DELETE",
        ] {
            d(
                event,
                json!({"id": "850000000000000001", "sku_id": "850000000000000002",
                            "application_id": BOT, "user_id": U, "guild_id": G,
                            "type": 8, "deleted": false, "consumed": false,
                            "starts_at": null, "ends_at": null}),
            );
        }
        for event in [
            "SUBSCRIPTION_CREATE",
            "SUBSCRIPTION_UPDATE",
            "SUBSCRIPTION_DELETE",
        ] {
            d(
                event,
                json!({"id": "860000000000000001", "user_id": U,
                            "sku_ids": ["850000000000000002"],
                            "entitlement_ids": ["850000000000000001"],
                            "status": 0, "current_period_start": "2026-12-01T00:00:00+00:00",
                            "current_period_end": "2027-01-01T00:00:00+00:00",
                            "canceled_at": null}),
            );
        }

        d(
            "INTERACTION_CREATE",
            json!({"id": "700000000000000010", "application_id": BOT,
                                       "type": 2, "token": "tok", "guild_id": G, "channel_id": C,
                                       "member": {"user": user_json(U, "farhan"), "roles": []},
                                       "data": {"name": "ping", "options": []}}),
        );
        d(
            "INTERACTION_CREATE",
            json!({"id": "700000000000000011", "application_id": BOT,
                                       "type": 4, "token": "tok", "guild_id": G, "channel_id": C,
                                       "member": {"user": user_json(U, "farhan"), "roles": []},
                                       "data": {"name": "ping", "options": []}}),
        );
        d(
            "INTERACTION_CREATE",
            json!({"id": "700000000000000012", "application_id": BOT,
                                       "type": 3, "token": "tok", "guild_id": G, "channel_id": C,
                                       "member": {"user": user_json(U, "farhan"), "roles": []},
                                       "data": {"custom_id": "btn", "component_type": 2}}),
        );
        d(
            "APPLICATION_COMMAND_PERMISSIONS_UPDATE",
            json!({
            "id": "870000000000000001", "application_id": BOT, "guild_id": G,
            "permissions": [{"id": R, "type": 1, "permission": true}]}),
        );
        d(
            "GUILD_MEMBERS_CHUNK",
            json!({"guild_id": G, "chunk_index": 0, "chunk_count": 1,
                                        "nonce": "n1",
                                        "members": [{"user": user_json(U, "farhan"), "roles": [R]}],
                                        "presences": [{"user": {"id": U}, "status": "online",
                                                       "activities": [], "client_status": {}}],
                                        "not_found": []}),
        );
        d(
            "RATE_LIMITED",
            json!({"opcode": 8, "retry_after": 1.5, "meta": {"guild_id": G}}),
        );
        d("RESUMED", json!({}));
        d("GUILD_DELETE", json!({"id": G2}));

        let record = fake.record.lock().unwrap();
        let fired: HashSet<&str> = record.names().into_iter().collect();
        let expected: HashSet<&str> = FORWARD_NAMES.iter().copied().collect();
        assert_eq!(FORWARD_NAMES.len(), 83);
        let missing: Vec<&&str> = expected.difference(&fired).collect();
        assert!(missing.is_empty(), "forward belum menyala: {missing:?}");
        // Token voice tidak bocor tanpa opt-in.
        let voice_server = record.find("DCC_OnVoiceServerUpdate").unwrap();
        assert_eq!(voice_server.args[2], RecordArg::Str(String::new()));
        // Bulk delete: array stride 21.
        let bulk = record.find("DCC_OnMessageDeleteBulk").unwrap();
        assert_eq!(bulk.sig, "iissai");
        match &bulk.args[4] {
            RecordArg::Array(cells) => {
                assert_eq!(cells.len(), 42);
                assert_eq!(cells[0], i32::from(b'5'));
                assert_eq!(cells[21], i32::from(b'5'));
            }
            other => panic!("argumen bulk bukan array: {other:?}"),
        }
    }
}
