//! Entity cache Discord (slice P2 cache/types).
//!
//! Meniru perilaku cache C++ samp-discord-api (Guild/Channel/User/Role/
//! Message/Emoji/Bot.hpp+.cpp):
//!
//! * Handle Pawn adalah `i32` per jenis entity, `0` = invalid
//!   (`INVALID_*_ID` di types.hpp). Alokasi MONOTONIK mulai 1: handle yang
//!   sudah bebas TIDAK dipakai ulang sampai counter wrap melewati
//!   `i32::MAX`, dan sesudah wrap hanya handle yang sedang bebas yang
//!   dipakai lagi. Bukti C++: komentar "Monotonic PAWN id source
//!   (audit-threading #12)" + `m_Next*Id = 1` di semua manager, dan
//!   `Allocate*Id()` yang menaikkan counter lalu melewati id yang masih
//!   terpakai. Alasannya: handle basi yang dipegang gamemode tidak boleh
//!   diam-diam menunjuk entity lain.
//! * Snowflake disimpan sebagai `String` apa adanya (wire format JSON v10),
//!   dengan index snowflake -> handle untuk lookup O(1).
//! * Upsert = merge parsial: field yang absen / salah tipe mempertahankan
//!   nilai lama, `null` eksplisit mengosongkan field nullable. Payload
//!   parsial tidak pernah menghapus data yang sudah diketahui.
//! * Entity baru hanya masuk cache bila payload-nya valid (snowflake id
//!   valid; user juga butuh `username`, channel butuh `type`, message
//!   butuh author/channel/content/tts/mention_everyone — sama seperti
//!   konstruktor C++). Payload invalid mengembalikan handle invalid dan
//!   tidak meninggalkan entri setengah jadi.
//! * Batas cache seperti C++: user maks 50.000 (evict non-bot paling lama
//!   tidak disentuh upsert), message maks 10.000 non-persistent + 10.000
//!   persistent (FIFO). Handle yang ter-evict berperilaku seperti invalid.
//!
//! Satu penyimpangan yang disengaja dari C++: `GuildManager::AddGuild`
//! mengembalikan `INVALID_GUILD_ID` bila guild sudah ada (semantik
//! reconnect gateway), sedangkan [`Cache::upsert_guild`] mengembalikan
//! handle yang sudah ada sesudah merge. Slice gateway yang butuh semantik
//! lama cukup cek [`Cache::find_guild_by_snowflake`] sebelum upsert.
//!
//! Cache ini TIDAK thread-safe, sama seperti C++ (main thread only):
//! slice gateway/REST wajib dispatch mutasi ke thread utama. Bungkus
//! dengan `Mutex` di integrator bila memang perlu dibagi.

use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

/// Snowflake Discord apa adanya dari wire (string desimal).
pub type Snowflake = String;

pub type GuildId = i32;
pub type ChannelId = i32;
pub type UserId = i32;
pub type RoleId = i32;
pub type MessageId = i32;
pub type EmojiId = i32;
pub type WebhookId = i32;
pub type InteractionId = i32;

pub const INVALID_GUILD_ID: GuildId = 0;
pub const INVALID_CHANNEL_ID: ChannelId = 0;
pub const INVALID_USER_ID: UserId = 0;
pub const INVALID_ROLE_ID: RoleId = 0;
pub const INVALID_MESSAGE_ID: MessageId = 0;
pub const INVALID_EMOJI_ID: EmojiId = 0;
pub const INVALID_WEBHOOK_ID: WebhookId = 0;
pub const INVALID_INTERACTION_ID: InteractionId = 0;

/// Batas cache user (C++ `UserManager::kMaxCachedUsers`).
pub const MAX_CACHED_USERS: usize = 50_000;
/// Batas cache message per bucket (C++ `MessageManager::kMax*Messages`).
pub const MAX_NON_PERSISTENT_MESSAGES: usize = 10_000;
pub const MAX_PERSISTENT_MESSAGES: usize = 10_000;
/// Umur token interaction Discord: 15 menit (C++ CommandInteraction).
pub const INTERACTION_RETENTION: Duration = Duration::from_secs(15 * 60);

/// Parse snowflake desimal; `None` bila bukan angka desimal u64 atau 0.
/// Sama seperti `utils::ParseSnowflake` + `IsValidSnowflake` di C++.
pub fn parse_snowflake(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match text.parse::<u64>() {
        Ok(0) | Err(_) => None,
        Ok(value) => Some(value),
    }
}

pub fn is_valid_snowflake(text: &str) -> bool {
    parse_snowflake(text).is_some()
}

/// Nilai `type` channel Discord v10 (types.hpp `DiscordChannelType`).
/// Nilai tak dikenal tetap disimpan mentah di [`Channel::kind`].
pub mod channel_type {
    pub const GUILD_TEXT: i32 = 0;
    pub const DM: i32 = 1;
    pub const GUILD_VOICE: i32 = 2;
    pub const GROUP_DM: i32 = 3;
    pub const GUILD_CATEGORY: i32 = 4;
    pub const GUILD_ANNOUNCEMENT: i32 = 5;
    pub const GUILD_STORE: i32 = 6;
    pub const ANNOUNCEMENT_THREAD: i32 = 10;
    pub const PUBLIC_THREAD: i32 = 11;
    pub const PRIVATE_THREAD: i32 = 12;
    pub const GUILD_STAGE_VOICE: i32 = 13;
    pub const GUILD_DIRECTORY: i32 = 14;
    pub const GUILD_FORUM: i32 = 15;
    pub const GUILD_MEDIA: i32 = 16;
}

pub fn is_thread_channel_type(kind: i32) -> bool {
    matches!(
        kind,
        channel_type::ANNOUNCEMENT_THREAD
            | channel_type::PUBLIC_THREAD
            | channel_type::PRIVATE_THREAD
    )
}

/// Status presence member guild (Guild::Member::PresenceStatus di C++).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum PresenceStatus {
    #[default]
    Invalid = 0,
    Online = 1,
    Idle = 2,
    DoNotDisturb = 3,
    Offline = 4,
}

impl PresenceStatus {
    pub fn from_wire(status: &str) -> Self {
        match status {
            "online" => Self::Online,
            "idle" => Self::Idle,
            "dnd" => Self::DoNotDisturb,
            "offline" => Self::Offline,
            _ => Self::Invalid,
        }
    }
    pub fn as_i32(self) -> i32 {
        self as i32
    }
}

/// Satu member guild. `roles` hanya berisi role yang sudah ter-cache saat
/// member di-update (perilaku C++: role tak ter-cache diabaikan);
/// `role_snowflakes` menyimpan daftar mentah dari payload terakhir.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Member {
    pub user: UserId,
    pub nick: String,
    pub roles: Vec<RoleId>,
    pub role_snowflakes: Vec<Snowflake>,
    pub status: PresenceStatus,
    pub voice_channel: ChannelId,
    /// Hash avatar per-guild ("" = tidak ada).
    pub avatar: String,
    pub banner: String,
    /// ISO8601.
    pub joined_at: String,
    pub premium_since: String,
    pub communication_disabled_until: String,
    pub flags: u64,
    pub deaf: bool,
    pub mute: bool,
    pub pending: bool,
}

/// Guild. Field numerik `-1` / string kosong = belum diketahui dari
/// payload mana pun (konvensi C++), bukan default Discord.
#[derive(Debug, Clone, PartialEq)]
pub struct Guild {
    pub handle: GuildId,
    pub id: Snowflake,
    pub name: String,
    pub owner_id: Snowflake,
    pub description: String,
    pub icon: String,
    pub banner: String,
    pub splash: String,
    pub discovery_splash: String,
    pub vanity_url_code: String,
    pub preferred_locale: String,
    pub system_channel_id: Snowflake,
    pub rules_channel_id: Snowflake,
    pub public_updates_channel_id: Snowflake,
    pub afk_channel_id: Snowflake,
    pub widget_channel_id: Snowflake,
    pub verification_level: i32,
    pub mfa_level: i32,
    pub premium_tier: i32,
    pub nsfw_level: i32,
    pub explicit_content_filter: i32,
    pub default_message_notifications: i32,
    pub afk_timeout: i32,
    pub system_channel_flags: i32,
    pub member_count: i64,
    pub approximate_member_count: i64,
    pub approximate_presence_count: i64,
    pub widget_enabled: bool,
    pub premium_progress_bar_enabled: bool,
    pub features: Vec<String>,
    pub emoji_count: usize,
    pub sticker_count: usize,
    /// Relasi: handle role/channel/member milik guild ini, tanpa duplikat.
    pub roles: Vec<RoleId>,
    pub channels: Vec<ChannelId>,
    pub members: Vec<Member>,
}

impl Guild {
    fn new(handle: GuildId, id: Snowflake) -> Self {
        Self {
            handle,
            id,
            name: String::new(),
            owner_id: String::new(),
            description: String::new(),
            icon: String::new(),
            banner: String::new(),
            splash: String::new(),
            discovery_splash: String::new(),
            vanity_url_code: String::new(),
            preferred_locale: String::new(),
            system_channel_id: String::new(),
            rules_channel_id: String::new(),
            public_updates_channel_id: String::new(),
            afk_channel_id: String::new(),
            widget_channel_id: String::new(),
            verification_level: -1,
            mfa_level: -1,
            premium_tier: -1,
            nsfw_level: -1,
            explicit_content_filter: -1,
            default_message_notifications: -1,
            afk_timeout: -1,
            system_channel_flags: -1,
            member_count: -1,
            approximate_member_count: -1,
            approximate_presence_count: -1,
            widget_enabled: false,
            premium_progress_bar_enabled: false,
            features: Vec::new(),
            emoji_count: 0,
            sticker_count: 0,
            roles: Vec::new(),
            channels: Vec::new(),
            members: Vec::new(),
        }
    }
    pub fn has_feature(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }
    pub fn member(&self, user: UserId) -> Option<&Member> {
        self.members.iter().find(|m| m.user == user)
    }
}

/// Channel (termasuk thread/forum/stage). `guild` adalah handle guild
/// pemilik bila guild-nya ter-cache; `guild_id` snowflake mentah dari
/// payload ("" untuk DM). Parent disimpan sebagai snowflake dan
/// di-resolve malas lewat [`Cache::channel_parent`] karena thread bisa
/// ter-cache sebelum parent-nya (sama seperti C++).
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub handle: ChannelId,
    pub id: Snowflake,
    pub guild: GuildId,
    pub guild_id: Snowflake,
    /// Nilai `type` mentah dari wire (lihat [`channel_type`]).
    pub kind: i32,
    pub name: String,
    pub topic: String,
    pub position: i32,
    pub nsfw: bool,
    pub parent_id: Snowflake,
    pub bitrate: i32,
    pub user_limit: i32,
    pub rate_limit_per_user: i32,
    pub flags: i32,
    pub default_auto_archive_duration: i32,
    pub default_thread_rate_limit_per_user: i32,
    pub default_sort_order: i32,
    pub default_forum_layout: i32,
    pub archived: bool,
    pub locked: bool,
    pub invitable: bool,
    pub auto_archive_duration: i32,
    pub owner_id: Snowflake,
    pub last_message_id: Snowflake,
    pub member_count: i32,
    pub message_count: i32,
    pub applied_tags: Vec<Snowflake>,
    pub stage_topic: String,
    pub stage_privacy_level: i32,
    /// User penerima DM (dari `recipients`), handle yang ter-cache saja.
    pub recipients: Vec<UserId>,
}

impl Channel {
    fn new(handle: ChannelId, id: Snowflake, kind: i32) -> Self {
        Self {
            handle,
            id,
            guild: INVALID_GUILD_ID,
            guild_id: String::new(),
            kind,
            name: String::new(),
            topic: String::new(),
            position: -1,
            nsfw: false,
            parent_id: String::new(),
            bitrate: -1,
            user_limit: -1,
            rate_limit_per_user: -1,
            flags: -1,
            default_auto_archive_duration: -1,
            default_thread_rate_limit_per_user: -1,
            default_sort_order: -1,
            default_forum_layout: -1,
            archived: false,
            locked: false,
            invitable: false,
            auto_archive_duration: -1,
            owner_id: String::new(),
            last_message_id: String::new(),
            member_count: -1,
            message_count: -1,
            applied_tags: Vec::new(),
            stage_topic: String::new(),
            stage_privacy_level: -1,
            recipients: Vec::new(),
        }
    }
    pub fn is_thread(&self) -> bool {
        is_thread_channel_type(self.kind)
    }
    pub fn is_dm(&self) -> bool {
        self.kind == channel_type::DM || self.kind == channel_type::GROUP_DM
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct User {
    pub handle: UserId,
    pub id: Snowflake,
    pub username: String,
    /// "0" untuk akun termigrasi (API v10).
    pub discriminator: String,
    pub bot: bool,
    pub verified: bool,
    pub global_name: String,
    pub avatar: String,
    pub banner: String,
    pub banner_color: String,
    pub locale: String,
    /// -1 = null/absen.
    pub accent_color: i32,
    pub flags: u64,
    pub public_flags: u64,
    pub premium_type: i32,
}

impl User {
    fn new(handle: UserId, id: Snowflake) -> Self {
        Self {
            handle,
            id,
            username: String::new(),
            discriminator: String::new(),
            bot: false,
            verified: false,
            global_name: String::new(),
            avatar: String::new(),
            banner: String::new(),
            banner_color: String::new(),
            locale: String::new(),
            accent_color: -1,
            flags: 0,
            public_flags: 0,
            premium_type: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Role {
    pub handle: RoleId,
    pub id: Snowflake,
    /// Guild pemilik bila diketahui saat upsert (C++ tidak menyimpan ini;
    /// ditambah untuk slice natives, `INVALID_GUILD_ID` bila tak tahu).
    pub guild: GuildId,
    pub guild_id: Snowflake,
    pub name: String,
    pub color: u32,
    pub hoist: bool,
    pub position: u32,
    /// Bitfield permission (wire: string desimal).
    pub permissions: u64,
    pub mentionable: bool,
    pub icon: String,
    pub unicode_emoji: String,
    pub managed: bool,
    pub flags: u64,
    /// JSON ringkas objek `tags` ("" = absen), sama seperti C++.
    pub tags_json: String,
}

impl Role {
    fn new(handle: RoleId, id: Snowflake) -> Self {
        Self {
            handle,
            id,
            guild: INVALID_GUILD_ID,
            guild_id: String::new(),
            name: String::new(),
            color: 0,
            hoist: false,
            position: 0,
            permissions: 0,
            mentionable: false,
            icon: String::new(),
            unicode_emoji: String::new(),
            managed: false,
            flags: 0,
            tags_json: String::new(),
        }
    }
}

/// Message. `kind` -1 = payload pembuat tak membawa `type`.
/// `user_mentions`/`role_mentions` hanya handle yang ter-cache (C++);
/// snowflake mentahnya di `mention_snowflakes`/`mention_role_snowflakes`.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub handle: MessageId,
    pub id: Snowflake,
    pub channel: ChannelId,
    pub channel_id: Snowflake,
    pub guild_id: Snowflake,
    pub author: UserId,
    pub author_id: Snowflake,
    pub content: String,
    pub tts: bool,
    pub mention_everyone: bool,
    pub user_mentions: Vec<UserId>,
    pub role_mentions: Vec<RoleId>,
    pub mention_snowflakes: Vec<Snowflake>,
    pub mention_role_snowflakes: Vec<Snowflake>,
    pub kind: i32,
    pub pinned: bool,
    pub flags: i64,
    pub timestamp: String,
    pub edited_timestamp: String,
    pub webhook_id: Snowflake,
    pub referenced_message_id: Snowflake,
    pub attachment_count: usize,
    pub embed_count: usize,
    pub sticker_count: usize,
    pub has_poll: bool,
    /// Bucket cache persistent (tidak ter-evict FIFO non-persistent).
    pub persistent: bool,
}

impl Message {
    fn new(handle: MessageId, id: Snowflake) -> Self {
        Self {
            handle,
            id,
            channel: INVALID_CHANNEL_ID,
            channel_id: String::new(),
            guild_id: String::new(),
            author: INVALID_USER_ID,
            author_id: String::new(),
            content: String::new(),
            tts: false,
            mention_everyone: false,
            user_mentions: Vec::new(),
            role_mentions: Vec::new(),
            mention_snowflakes: Vec::new(),
            mention_role_snowflakes: Vec::new(),
            kind: -1,
            pinned: false,
            flags: 0,
            timestamp: String::new(),
            edited_timestamp: String::new(),
            webhook_id: String::new(),
            referenced_message_id: String::new(),
            attachment_count: 0,
            embed_count: 0,
            sticker_count: 0,
            has_poll: false,
            persistent: false,
        }
    }
}

/// Emoji. Emoji lokal (unicode/ad-hoc) punya `id` kosong atau tak
/// ter-index; emoji guild/application ter-index per pemiliknya.
#[derive(Debug, Clone, PartialEq)]
pub struct Emoji {
    pub handle: EmojiId,
    pub id: Snowflake,
    pub name: String,
    pub guild_id: Snowflake,
    pub application_id: Snowflake,
    pub animated: bool,
    pub available: bool,
    pub managed: bool,
    pub require_colons: bool,
    /// Role snowflake pembatas (kosong = semua boleh pakai).
    pub roles: Vec<Snowflake>,
}

impl Emoji {
    fn new(handle: EmojiId, id: Snowflake, name: String) -> Self {
        Self {
            handle,
            id,
            name,
            guild_id: String::new(),
            application_id: String::new(),
            animated: false,
            available: true,
            managed: false,
            require_colons: true,
            roles: Vec::new(),
        }
    }
}

/// Sticker ter-cache; tanpa handle Pawn (dibaca per guild+offset /
/// snowflake), sama seperti `CachedSticker` C++.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sticker {
    pub id: Snowflake,
    pub guild_id: Snowflake,
    pub pack_id: Snowflake,
    pub name: String,
    pub description: String,
    pub tags: String,
    pub format_type: i32,
    pub kind: i32,
    pub available: bool,
}

/// Soundboard sound ter-cache; `guild_id` kosong = sound default.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundboardSound {
    pub id: Snowflake,
    pub guild_id: Snowflake,
    pub name: String,
    pub volume: f64,
    pub emoji_id: Snowflake,
    pub emoji_name: String,
    pub available: bool,
}

impl Default for SoundboardSound {
    fn default() -> Self {
        Self {
            id: String::new(),
            guild_id: String::new(),
            name: String::new(),
            volume: 1.0,
            emoji_id: String::new(),
            emoji_name: String::new(),
            available: true,
        }
    }
}

/// Webhook. `token` adalah kredensial: jangan pernah diteruskan ke Pawn
/// atau log (aturan C++ natives_webhook).
#[derive(Debug, Clone, PartialEq)]
pub struct Webhook {
    pub handle: WebhookId,
    pub id: Snowflake,
    /// 1 incoming, 2 channel follower, 3 application.
    pub kind: i32,
    pub guild: GuildId,
    pub guild_id: Snowflake,
    pub channel: ChannelId,
    pub channel_id: Snowflake,
    pub name: String,
    pub avatar: String,
    pub token: String,
    pub application_id: Snowflake,
    pub source_guild_id: Snowflake,
    pub source_channel_id: Snowflake,
    pub url: String,
}

impl Webhook {
    fn new(handle: WebhookId, id: Snowflake) -> Self {
        Self {
            handle,
            id,
            kind: 0,
            guild: INVALID_GUILD_ID,
            guild_id: String::new(),
            channel: INVALID_CHANNEL_ID,
            channel_id: String::new(),
            name: String::new(),
            avatar: String::new(),
            token: String::new(),
            application_id: String::new(),
            source_guild_id: String::new(),
            source_channel_id: String::new(),
            url: String::new(),
        }
    }
}

/// Satu opsi command interaction yang sudah diratakan (sub-command jadi
/// `full_name` berpath "grup/sub/opsi"), meniru CommandInteractionOption.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InteractionOption {
    pub kind: i32,
    pub name: String,
    pub full_name: String,
    /// Nilai sebagai string (angka/bool/snowflake apa adanya).
    pub value: String,
    pub focused: bool,
}

/// Interaction gateway. `token` kredensial internal; `raw` payload penuh
/// (termasuk token) hanya untuk internal, jangan serialisasi ke Pawn/log.
#[derive(Debug, Clone)]
pub struct Interaction {
    pub handle: InteractionId,
    pub id: Snowflake,
    pub application_id: Snowflake,
    /// 1 ping, 2 application command, 3 message component,
    /// 4 autocomplete, 5 modal submit.
    pub kind: i32,
    pub guild: GuildId,
    pub guild_id: Snowflake,
    pub channel: ChannelId,
    pub channel_id: Snowflake,
    pub user: UserId,
    pub user_id: Snowflake,
    pub token: String,
    pub options: Vec<InteractionOption>,
    /// User dari `data.resolved.users` yang ter-cache.
    pub mentions: Vec<UserId>,
    pub responded: bool,
    pub created_at: Instant,
    pub raw: Value,
}

impl Interaction {
    /// Nama command (`data.name`) untuk type 2/4.
    pub fn command_name(&self) -> Option<&str> {
        self.raw.get("data")?.get("name")?.as_str()
    }
    /// `data.custom_id` untuk component/modal (type 3/5).
    pub fn custom_id(&self) -> Option<&str> {
        self.raw.get("data")?.get("custom_id")?.as_str()
    }
    pub fn is_expired(&self, now: Instant) -> bool {
        now.duration_since(self.created_at) > INTERACTION_RETENTION
    }
}

/// Invite ter-cache per code (GuildManager::CachedInvite).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Invite {
    pub code: String,
    pub guild_id: Snowflake,
    pub channel_id: Snowflake,
    pub inviter_id: Snowflake,
    pub uses: i32,
    pub max_uses: i32,
    pub max_age: i32,
    pub temporary: bool,
}

/// Presence terakhir satu member (Bot::MemberPresence); JSON ringkas.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberPresence {
    pub status: String,
    pub activities_json: String,
    pub client_status_json: String,
}

impl Default for MemberPresence {
    fn default() -> Self {
        Self {
            status: String::new(),
            activities_json: "[]".to_string(),
            client_status_json: "{}".to_string(),
        }
    }
}

/// Voice state ter-cache. Bit `flags` = DCC_VOICE_STATE_*.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VoiceState {
    pub channel_id: Snowflake,
    pub flags: i32,
    pub request_to_speak_timestamp: String,
}

pub mod voice_state_flag {
    pub const MUTE: i32 = 1 << 0;
    pub const DEAF: i32 = 1 << 1;
    pub const SELF_MUTE: i32 = 1 << 2;
    pub const SELF_DEAF: i32 = 1 << 3;
    pub const SELF_STREAM: i32 = 1 << 4;
    pub const SELF_VIDEO: i32 = 1 << 5;
    pub const SUPPRESS: i32 = 1 << 6;
}

// ---------------------------------------------------------------------------
// Helper merge JSON: tipe ketat seperti utils.hpp C++ (angka bukan string,
// 1 bukan bool). Absen/salah tipe = nilai lama dipertahankan.
// ---------------------------------------------------------------------------

fn field<'a>(data: &'a Value, key: &str) -> Option<&'a Value> {
    data.as_object()?.get(key)
}

fn json_id(data: &Value) -> Option<Snowflake> {
    let id = field(data, "id")?.as_str()?;
    is_valid_snowflake(id).then(|| id.to_string())
}

fn merge_str(data: &Value, key: &str, dest: &mut String) {
    if let Some(value) = field(data, key).and_then(Value::as_str) {
        *dest = value.to_string();
    }
}

/// String nullable: string mengisi, `null` eksplisit mengosongkan.
fn merge_nullable_str(data: &Value, key: &str, dest: &mut String) {
    match field(data, key) {
        Some(Value::String(value)) => *dest = value.clone(),
        Some(Value::Null) => dest.clear(),
        _ => {}
    }
}

/// Snowflake nullable: hanya snowflake valid yang mengisi, null mengosongkan.
fn merge_snowflake(data: &Value, key: &str, dest: &mut Snowflake) {
    match field(data, key) {
        Some(Value::String(value)) if is_valid_snowflake(value) => *dest = value.clone(),
        Some(Value::Null) => dest.clear(),
        _ => {}
    }
}

fn merge_bool(data: &Value, key: &str, dest: &mut bool) {
    if let Some(value) = field(data, key).and_then(Value::as_bool) {
        *dest = value;
    }
}

fn merge_i32(data: &Value, key: &str, dest: &mut i32) {
    if let Some(value) = field(data, key).and_then(Value::as_i64) {
        if let Ok(value) = i32::try_from(value) {
            *dest = value;
        }
    }
}

fn merge_i64_non_negative(data: &Value, key: &str, dest: &mut i64) {
    if let Some(value) = field(data, key).and_then(Value::as_i64) {
        if value >= 0 {
            *dest = value;
        }
    }
}

fn merge_u32(data: &Value, key: &str, dest: &mut u32) {
    if let Some(value) = field(data, key).and_then(Value::as_u64) {
        if let Ok(value) = u32::try_from(value) {
            *dest = value;
        }
    }
}

fn merge_u64(data: &Value, key: &str, dest: &mut u64) {
    if let Some(value) = field(data, key).and_then(Value::as_u64) {
        *dest = value;
    }
}

/// Bitfield yang di wire berupa string desimal (permissions).
fn merge_u64_string(data: &Value, key: &str, dest: &mut u64) {
    if let Some(value) = field(data, key).and_then(Value::as_str) {
        if let Ok(value) = value.parse::<u64>() {
            *dest = value;
        }
    }
}

fn merge_string_array(data: &Value, key: &str, dest: &mut Vec<String>) {
    if let Some(items) = field(data, key).and_then(Value::as_array) {
        *dest = items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect();
    }
}

fn merge_snowflake_array(data: &Value, key: &str, dest: &mut Vec<Snowflake>) {
    if let Some(items) = field(data, key).and_then(Value::as_array) {
        *dest = items
            .iter()
            .filter_map(|item| item.as_str())
            .filter(|item| is_valid_snowflake(item))
            .map(str::to_string)
            .collect();
    }
}

fn array_len(data: &Value, key: &str) -> Option<usize> {
    field(data, key).and_then(Value::as_array).map(Vec::len)
}

fn push_unique<T: PartialEq>(list: &mut Vec<T>, value: T) {
    if !list.contains(&value) {
        list.push(value);
    }
}

// ---------------------------------------------------------------------------
// Store generik: map handle -> entity + index snowflake -> handle,
// alokasi handle monotonik (lihat doc modul).
// ---------------------------------------------------------------------------

struct Store<T> {
    map: BTreeMap<i32, T>,
    index: HashMap<Snowflake, i32>,
    next: i32,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Self {
            map: BTreeMap::new(),
            index: HashMap::new(),
            next: 1,
        }
    }
}

impl<T> Store<T> {
    fn allocate(&mut self) -> i32 {
        loop {
            let id = self.next;
            self.next = if id == i32::MAX { 1 } else { id + 1 };
            if id != 0 && !self.map.contains_key(&id) {
                return id;
            }
        }
    }
    fn get(&self, handle: i32) -> Option<&T> {
        self.map.get(&handle)
    }
    fn get_mut(&mut self, handle: i32) -> Option<&mut T> {
        self.map.get_mut(&handle)
    }
    fn by_snowflake(&self, snowflake: &str) -> Option<&T> {
        self.map.get(self.index.get(snowflake)?)
    }
    fn handle_of(&self, snowflake: &str) -> Option<i32> {
        self.index.get(snowflake).copied()
    }
    fn insert(&mut self, handle: i32, snowflake: Option<&str>, entity: T) {
        if let Some(snowflake) = snowflake {
            self.index.insert(snowflake.to_string(), handle);
        }
        self.map.insert(handle, entity);
    }
    /// Hapus entity; index dibersihkan hanya bila menunjuk handle ini.
    fn remove(&mut self, handle: i32, snowflake: &str) -> Option<T> {
        if self.index.get(snowflake) == Some(&handle) {
            self.index.remove(snowflake);
        }
        self.map.remove(&handle)
    }
    fn handles(&self) -> Vec<i32> {
        self.map.keys().copied().collect()
    }
    fn len(&self) -> usize {
        self.map.len()
    }
}

/// Seluruh entity cache plugin. Lihat doc modul untuk aturan mainnya.
#[derive(Default)]
pub struct Cache {
    guilds: Store<Guild>,
    channels: Store<Channel>,
    users: Store<User>,
    roles: Store<Role>,
    messages: Store<Message>,
    emojis: Store<Emoji>,
    webhooks: Store<Webhook>,
    interactions: Store<Interaction>,
    /// guild snowflake -> emoji snowflake -> handle (urut snowflake).
    guild_emojis: HashMap<Snowflake, BTreeMap<Snowflake, EmojiId>>,
    /// application snowflake -> emoji snowflake -> handle.
    application_emojis: HashMap<Snowflake, BTreeMap<Snowflake, EmojiId>>,
    guild_stickers: HashMap<Snowflake, BTreeMap<Snowflake, Sticker>>,
    stickers_by_id: HashMap<Snowflake, Sticker>,
    /// guild snowflake ("" = default) -> sound snowflake -> sound.
    guild_sounds: HashMap<Snowflake, BTreeMap<Snowflake, SoundboardSound>>,
    /// guild snowflake -> user snowflake -> alasan ban.
    bans: HashMap<Snowflake, HashMap<Snowflake, String>>,
    invites: HashMap<String, Invite>,
    /// guild snowflake -> endpoint voice server ("" = null dari Discord).
    voice_servers: HashMap<Snowflake, String>,
    /// channel snowflake -> (guild snowflake, status, start time).
    voice_channels: HashMap<Snowflake, (Snowflake, Option<String>, Option<String>)>,
    /// (guild snowflake, user snowflake) -> voice state.
    voice_states: HashMap<(Snowflake, Snowflake), VoiceState>,
    /// (guild snowflake, user snowflake) -> presence terakhir.
    member_presences: HashMap<(Snowflake, Snowflake), MemberPresence>,
    /// Urutan sentuh user untuk eviction (depan = paling lama).
    user_lru: VecDeque<UserId>,
    user_lru_set: HashSet<UserId>,
    non_persistent_order: VecDeque<MessageId>,
    persistent_order: VecDeque<MessageId>,
    /// Handle user bot sendiri (READY `user`), invalid bila belum tahu.
    pub bot_user: UserId,
    /// Application id bot (READY `application.id`).
    pub application_id: Snowflake,
    /// Batas yang bisa diturunkan untuk test; default konstanta C++.
    pub max_cached_users: usize,
    pub max_non_persistent_messages: usize,
    pub max_persistent_messages: usize,
}

impl Cache {
    pub fn new() -> Self {
        Self {
            max_cached_users: MAX_CACHED_USERS,
            max_non_persistent_messages: MAX_NON_PERSISTENT_MESSAGES,
            max_persistent_messages: MAX_PERSISTENT_MESSAGES,
            ..Self::default()
        }
    }

    // -- Guild -----------------------------------------------------------

    /// Upsert guild dari objek guild v10. Array `roles`, `channels`,
    /// `members`, `emojis`, `stickers` (GUILD_CREATE) ikut di-cache dan
    /// dihubungkan; urutan roles -> channels -> members supaya relasi
    /// member-role ter-resolve. Mengembalikan handle (lama bila sudah
    /// ada), atau [`INVALID_GUILD_ID`] bila `id` bukan snowflake valid.
    pub fn upsert_guild(&mut self, data: &Value) -> GuildId {
        let Some(snowflake) = json_id(data) else {
            return INVALID_GUILD_ID;
        };
        let handle = match self.guilds.handle_of(&snowflake) {
            Some(handle) => handle,
            None => {
                let handle = self.guilds.allocate();
                self.guilds.insert(
                    handle,
                    Some(&snowflake),
                    Guild::new(handle, snowflake.clone()),
                );
                handle
            }
        };
        if let Some(guild) = self.guilds.get_mut(handle) {
            merge_guild_fields(guild, data);
        }
        if let Some(roles) = field(data, "roles").and_then(Value::as_array) {
            for role in roles {
                self.upsert_role(role, handle);
            }
        }
        if let Some(channels) = field(data, "channels").and_then(Value::as_array) {
            for channel in channels {
                self.upsert_channel(channel, handle);
            }
        }
        if let Some(members) = field(data, "members").and_then(Value::as_array) {
            for member in members {
                self.upsert_member(handle, member);
            }
        }
        if let Some(emojis) = field(data, "emojis") {
            self.replace_guild_emojis(&snowflake, emojis);
        }
        if let Some(stickers) = field(data, "stickers") {
            self.replace_guild_stickers(&snowflake, stickers);
        }
        handle
    }

    pub fn guild(&self, handle: GuildId) -> Option<&Guild> {
        self.guilds.get(handle)
    }
    pub fn guild_mut(&mut self, handle: GuildId) -> Option<&mut Guild> {
        self.guilds.get_mut(handle)
    }
    pub fn find_guild_by_snowflake(&self, snowflake: &str) -> Option<&Guild> {
        self.guilds.by_snowflake(snowflake)
    }
    /// Handle guild dari snowflake, invalid bila tak ter-cache.
    pub fn guild_handle(&self, snowflake: &str) -> GuildId {
        self.guilds.handle_of(snowflake).unwrap_or(INVALID_GUILD_ID)
    }
    /// Cari persis nama (case-sensitive, handle terkecil menang — urutan
    /// map C++), sama seperti `FindGuildByName`.
    pub fn find_guild_by_name(&self, name: &str) -> Option<&Guild> {
        self.guilds.map.values().find(|guild| guild.name == name)
    }
    pub fn guild_handles(&self) -> Vec<GuildId> {
        self.guilds.handles()
    }
    pub fn guild_count(&self) -> usize {
        self.guilds.len()
    }

    /// Hapus guild beserta relasinya: channel/role miliknya ikut
    /// terhapus dari cache, emoji/sticker/sound/ban/voice/presence
    /// guild dibuang. User dan message tidak ikut (C++ juga tidak).
    pub fn remove_guild(&mut self, handle: GuildId) -> bool {
        let Some(guild) = self.guilds.get(handle) else {
            return false;
        };
        let snowflake = guild.id.clone();
        let channels = guild.channels.clone();
        let roles = guild.roles.clone();
        self.guilds.remove(handle, &snowflake);
        for channel in channels {
            self.remove_channel(channel);
        }
        for role in roles {
            self.remove_role(role);
        }
        if let Some(emojis) = self.guild_emojis.remove(&snowflake) {
            for (_, emoji) in emojis {
                if let Some(entity) = self.emojis.get(emoji) {
                    let id = entity.id.clone();
                    self.emojis.remove(emoji, &id);
                }
            }
        }
        if let Some(stickers) = self.guild_stickers.remove(&snowflake) {
            for (id, _) in stickers {
                self.stickers_by_id.remove(&id);
            }
        }
        self.guild_sounds.remove(&snowflake);
        self.bans.remove(&snowflake);
        self.voice_servers.remove(&snowflake);
        self.voice_states
            .retain(|(guild, _), _| guild != &snowflake);
        self.member_presences
            .retain(|(guild, _), _| guild != &snowflake);
        true
    }

    // -- Member ----------------------------------------------------------

    /// Upsert satu member guild dari objek member v10 (`user` wajib ada
    /// dan valid, seperti C++). Mengembalikan handle user member, atau
    /// [`INVALID_USER_ID`]. Member yang sudah ada di-merge, tidak dobel.
    pub fn upsert_member(&mut self, guild: GuildId, data: &Value) -> UserId {
        let Some(user_data) = field(data, "user") else {
            return INVALID_USER_ID;
        };
        let user = self.upsert_user(user_data);
        if user == INVALID_USER_ID || self.guilds.get(guild).is_none() {
            return INVALID_USER_ID;
        }
        // Resolve role snowflake -> handle yang ter-cache saja (C++).
        let mut role_snowflakes = Vec::new();
        merge_snowflake_array(data, "roles", &mut role_snowflakes);
        let has_roles = field(data, "roles").and_then(Value::as_array).is_some();
        let resolved: Vec<RoleId> = role_snowflakes
            .iter()
            .filter_map(|sf| self.roles.handle_of(sf))
            .collect();
        let Some(guild) = self.guilds.get_mut(guild) else {
            return INVALID_USER_ID;
        };
        let member = match guild.members.iter_mut().find(|m| m.user == user) {
            Some(member) => member,
            None => {
                guild.members.push(Member {
                    user,
                    ..Member::default()
                });
                guild.members.last_mut().expect("baru di-push")
            }
        };
        if has_roles {
            member.roles = resolved;
            member.role_snowflakes = role_snowflakes;
        }
        merge_nullable_str(data, "nick", &mut member.nick);
        merge_nullable_str(data, "avatar", &mut member.avatar);
        merge_nullable_str(data, "banner", &mut member.banner);
        merge_str(data, "joined_at", &mut member.joined_at);
        merge_nullable_str(data, "premium_since", &mut member.premium_since);
        merge_nullable_str(
            data,
            "communication_disabled_until",
            &mut member.communication_disabled_until,
        );
        merge_u64(data, "flags", &mut member.flags);
        merge_bool(data, "deaf", &mut member.deaf);
        merge_bool(data, "mute", &mut member.mute);
        merge_bool(data, "pending", &mut member.pending);
        user
    }

    pub fn member(&self, guild: GuildId, user: UserId) -> Option<&Member> {
        self.guilds.get(guild)?.member(user)
    }
    pub fn remove_member(&mut self, guild: GuildId, user: UserId) -> bool {
        let Some(guild) = self.guilds.get_mut(guild) else {
            return false;
        };
        let before = guild.members.len();
        guild.members.retain(|member| member.user != user);
        guild.members.len() != before
    }
    /// Update presence member; false bila guild/member tak ter-cache.
    pub fn update_member_presence(&mut self, guild: GuildId, user: UserId, status: &str) -> bool {
        let Some(member) = self
            .guilds
            .get_mut(guild)
            .and_then(|g| g.members.iter_mut().find(|m| m.user == user))
        else {
            return false;
        };
        member.status = PresenceStatus::from_wire(status);
        true
    }
    pub fn update_member_voice_channel(
        &mut self,
        guild: GuildId,
        user: UserId,
        channel: ChannelId,
    ) -> bool {
        let Some(member) = self
            .guilds
            .get_mut(guild)
            .and_then(|g| g.members.iter_mut().find(|m| m.user == user))
        else {
            return false;
        };
        member.voice_channel = channel;
        true
    }
    /// Tambah role ke member (relasi member-role), tanpa duplikat.
    pub fn add_member_role(&mut self, guild: GuildId, user: UserId, role: RoleId) -> bool {
        if role == INVALID_ROLE_ID {
            return false;
        }
        let Some(member) = self
            .guilds
            .get_mut(guild)
            .and_then(|g| g.members.iter_mut().find(|m| m.user == user))
        else {
            return false;
        };
        push_unique(&mut member.roles, role);
        true
    }
    pub fn remove_member_role(&mut self, guild: GuildId, user: UserId, role: RoleId) -> bool {
        let Some(member) = self
            .guilds
            .get_mut(guild)
            .and_then(|g| g.members.iter_mut().find(|m| m.user == user))
        else {
            return false;
        };
        let before = member.roles.len();
        member.roles.retain(|existing| *existing != role);
        member.roles.len() != before
    }

    // -- Channel ---------------------------------------------------------

    /// Upsert channel. `guild` adalah handle guild pemilik bila pemanggil
    /// tahu (GUILD_CREATE); `INVALID_GUILD_ID` berarti ambil dari
    /// `guild_id` payload. Channel baru wajib punya `type` (C++);
    /// channel lama boleh di-merge parsial tanpa `type`.
    pub fn upsert_channel(&mut self, data: &Value, guild: GuildId) -> ChannelId {
        let Some(snowflake) = json_id(data) else {
            return INVALID_CHANNEL_ID;
        };
        let existing = self.channels.handle_of(&snowflake);
        let handle = match existing {
            Some(handle) => handle,
            None => {
                let Some(kind) = field(data, "type").and_then(Value::as_i64) else {
                    return INVALID_CHANNEL_ID;
                };
                let Ok(kind) = i32::try_from(kind) else {
                    return INVALID_CHANNEL_ID;
                };
                let handle = self.channels.allocate();
                self.channels.insert(
                    handle,
                    Some(&snowflake),
                    Channel::new(handle, snowflake.clone(), kind),
                );
                handle
            }
        };
        // Tentukan guild pemilik: argumen eksplisit menang, lalu payload.
        let mut owner = guild;
        if owner == INVALID_GUILD_ID {
            if let Some(guild_sf) = field(data, "guild_id").and_then(Value::as_str) {
                owner = self.guild_handle(guild_sf);
            }
        }
        // Recipients DM: upsert user-nya sekalian.
        let mut recipients = Vec::new();
        if let Some(items) = field(data, "recipients").and_then(Value::as_array) {
            for item in items {
                let user = self.upsert_user(item);
                if user != INVALID_USER_ID {
                    recipients.push(user);
                }
            }
        }
        if let Some(channel) = self.channels.get_mut(handle) {
            merge_channel_fields(channel, data);
            if !channel.is_dm() && owner != INVALID_GUILD_ID {
                channel.guild = owner;
                if let Some(guild) = self.guilds.get(owner) {
                    channel.guild_id = guild.id.clone();
                }
            }
            if !recipients.is_empty() {
                channel.recipients = recipients;
            }
        }
        if owner != INVALID_GUILD_ID {
            if let Some(guild) = self.guilds.get_mut(owner) {
                push_unique(&mut guild.channels, handle);
            }
        }
        handle
    }

    /// Channel DM dari payload message/interaction yang channel-nya belum
    /// ter-cache (C++ `AddDMChannel`): buat entri type DM bila belum ada.
    pub fn ensure_dm_channel(&mut self, snowflake: &str) -> ChannelId {
        if !is_valid_snowflake(snowflake) {
            return INVALID_CHANNEL_ID;
        }
        if let Some(handle) = self.channels.handle_of(snowflake) {
            return handle;
        }
        let handle = self.channels.allocate();
        self.channels.insert(
            handle,
            Some(snowflake),
            Channel::new(handle, snowflake.to_string(), channel_type::DM),
        );
        handle
    }

    pub fn channel(&self, handle: ChannelId) -> Option<&Channel> {
        self.channels.get(handle)
    }
    pub fn channel_mut(&mut self, handle: ChannelId) -> Option<&mut Channel> {
        self.channels.get_mut(handle)
    }
    pub fn find_channel_by_snowflake(&self, snowflake: &str) -> Option<&Channel> {
        self.channels.by_snowflake(snowflake)
    }
    pub fn channel_handle(&self, snowflake: &str) -> ChannelId {
        self.channels
            .handle_of(snowflake)
            .unwrap_or(INVALID_CHANNEL_ID)
    }
    pub fn find_channel_by_name(&self, name: &str) -> Option<&Channel> {
        self.channels.map.values().find(|c| c.name == name)
    }
    pub fn channel_handles(&self) -> Vec<ChannelId> {
        self.channels.handles()
    }
    pub fn channel_count(&self) -> usize {
        self.channels.len()
    }
    /// Handle parent channel (kategori/thread parent), di-resolve dari
    /// snowflake saat dipanggil; invalid bila tak ada / belum ter-cache.
    pub fn channel_parent(&self, handle: ChannelId) -> ChannelId {
        let Some(channel) = self.channels.get(handle) else {
            return INVALID_CHANNEL_ID;
        };
        if channel.parent_id.is_empty() {
            return INVALID_CHANNEL_ID;
        }
        self.channel_handle(&channel.parent_id)
    }

    /// Hapus channel dan lepas dari daftar channel guild pemiliknya.
    pub fn remove_channel(&mut self, handle: ChannelId) -> bool {
        let Some(channel) = self.channels.get(handle) else {
            return false;
        };
        let snowflake = channel.id.clone();
        let owner = channel.guild;
        self.channels.remove(handle, &snowflake);
        if let Some(guild) = self.guilds.get_mut(owner) {
            guild.channels.retain(|existing| *existing != handle);
        }
        true
    }

    /// Pruning THREAD_LIST_SYNC: buang thread guild yang tidak ada di
    /// `keep_thread_ids`; bila `parent_ids` tak kosong hanya thread
    /// dengan parent di daftar itu yang jadi kandidat.
    pub fn prune_synced_threads(
        &mut self,
        guild: GuildId,
        parent_ids: &[Snowflake],
        keep_thread_ids: &[Snowflake],
    ) {
        let keep: HashSet<&str> = keep_thread_ids.iter().map(String::as_str).collect();
        let parents: HashSet<&str> = parent_ids.iter().map(String::as_str).collect();
        let doomed: Vec<ChannelId> = self
            .channels
            .map
            .values()
            .filter(|channel| {
                channel.guild == guild
                    && channel.is_thread()
                    && !keep.contains(channel.id.as_str())
                    && (parents.is_empty() || parents.contains(channel.parent_id.as_str()))
            })
            .map(|channel| channel.handle)
            .collect();
        for handle in doomed {
            self.remove_channel(handle);
        }
    }

    // -- User ------------------------------------------------------------

    /// Upsert user. User baru wajib punya `username` (C++: objek parsial
    /// id-saja tidak masuk cache dan tidak menimpa user lama).
    pub fn upsert_user(&mut self, data: &Value) -> UserId {
        let Some(snowflake) = json_id(data) else {
            return INVALID_USER_ID;
        };
        if let Some(handle) = self.users.handle_of(&snowflake) {
            if field(data, "username").and_then(Value::as_str).is_some() {
                if let Some(user) = self.users.get_mut(handle) {
                    merge_user_fields(user, data);
                }
            }
            self.touch_user(handle);
            return handle;
        }
        if field(data, "username").and_then(Value::as_str).is_none() {
            return INVALID_USER_ID;
        }
        let handle = self.users.allocate();
        let mut user = User::new(handle, snowflake.clone());
        merge_user_fields(&mut user, data);
        self.users.insert(handle, Some(&snowflake), user);
        self.touch_user(handle);
        self.evict_user_overflow(handle);
        handle
    }

    pub fn user(&self, handle: UserId) -> Option<&User> {
        self.users.get(handle)
    }
    pub fn user_mut(&mut self, handle: UserId) -> Option<&mut User> {
        self.users.get_mut(handle)
    }
    pub fn find_user_by_snowflake(&self, snowflake: &str) -> Option<&User> {
        self.users.by_snowflake(snowflake)
    }
    pub fn user_handle(&self, snowflake: &str) -> UserId {
        self.users.handle_of(snowflake).unwrap_or(INVALID_USER_ID)
    }
    /// Cari persis username + discriminator (`FindUserByName` C++).
    pub fn find_user_by_name(&self, username: &str, discriminator: &str) -> Option<&User> {
        self.users
            .map
            .values()
            .find(|user| user.username == username && user.discriminator == discriminator)
    }
    pub fn user_handles(&self) -> Vec<UserId> {
        self.users.handles()
    }
    pub fn user_count(&self) -> usize {
        self.users.len()
    }
    pub fn remove_user(&mut self, handle: UserId) -> bool {
        let Some(user) = self.users.get(handle) else {
            return false;
        };
        let snowflake = user.id.clone();
        self.users.remove(handle, &snowflake);
        self.user_lru_set.remove(&handle);
        true
    }

    fn touch_user(&mut self, handle: UserId) {
        if self.user_lru_set.insert(handle) {
            self.user_lru.push_back(handle);
        } else {
            // Pindah ke belakang (paling baru disentuh).
            self.user_lru.retain(|existing| *existing != handle);
            self.user_lru.push_back(handle);
        }
    }

    /// Evict user non-bot paling lama tak disentuh sampai di bawah cap;
    /// `protected` (baru ditambah) dan bot tidak pernah di-evict (C++).
    fn evict_user_overflow(&mut self, protected: UserId) {
        while self.users.len() > self.max_cached_users {
            let mut evicted = false;
            let candidates: Vec<UserId> = self.user_lru.iter().copied().collect();
            for candidate in candidates {
                if candidate == protected {
                    continue;
                }
                match self.users.get(candidate) {
                    Some(user) if !user.bot => {
                        self.remove_user(candidate);
                        evicted = true;
                        break;
                    }
                    Some(_) => continue,
                    None => {
                        self.user_lru_set.remove(&candidate);
                    }
                }
            }
            self.user_lru
                .retain(|handle| self.user_lru_set.contains(handle));
            if !evicted {
                break;
            }
        }
    }

    // -- Role ------------------------------------------------------------

    /// Upsert role; `guild` handle pemilik bila tahu (untuk relasi
    /// guild-role), `INVALID_GUILD_ID` bila tidak.
    pub fn upsert_role(&mut self, data: &Value, guild: GuildId) -> RoleId {
        let Some(snowflake) = json_id(data) else {
            return INVALID_ROLE_ID;
        };
        let handle = match self.roles.handle_of(&snowflake) {
            Some(handle) => handle,
            None => {
                let handle = self.roles.allocate();
                self.roles.insert(
                    handle,
                    Some(&snowflake),
                    Role::new(handle, snowflake.clone()),
                );
                handle
            }
        };
        if let Some(role) = self.roles.get_mut(handle) {
            merge_role_fields(role, data);
            if guild != INVALID_GUILD_ID {
                role.guild = guild;
                if let Some(owner) = self.guilds.get(guild) {
                    role.guild_id = owner.id.clone();
                }
            }
        }
        if guild != INVALID_GUILD_ID {
            if let Some(owner) = self.guilds.get_mut(guild) {
                push_unique(&mut owner.roles, handle);
            }
        }
        handle
    }

    pub fn role(&self, handle: RoleId) -> Option<&Role> {
        self.roles.get(handle)
    }
    pub fn role_mut(&mut self, handle: RoleId) -> Option<&mut Role> {
        self.roles.get_mut(handle)
    }
    pub fn find_role_by_snowflake(&self, snowflake: &str) -> Option<&Role> {
        self.roles.by_snowflake(snowflake)
    }
    pub fn role_handle(&self, snowflake: &str) -> RoleId {
        self.roles.handle_of(snowflake).unwrap_or(INVALID_ROLE_ID)
    }
    pub fn find_role_by_name(&self, name: &str) -> Option<&Role> {
        self.roles.map.values().find(|role| role.name == name)
    }
    pub fn role_handles(&self) -> Vec<RoleId> {
        self.roles.handles()
    }
    pub fn role_count(&self) -> usize {
        self.roles.len()
    }

    /// Hapus role: lepas dari guild pemilik dan dari semua member guild
    /// itu (relasi member-role tidak boleh menunjuk handle mati).
    pub fn remove_role(&mut self, handle: RoleId) -> bool {
        let Some(role) = self.roles.get(handle) else {
            return false;
        };
        let snowflake = role.id.clone();
        let owner = role.guild;
        self.roles.remove(handle, &snowflake);
        for guild in self.guilds.map.values_mut() {
            if owner != INVALID_GUILD_ID && guild.handle != owner {
                continue;
            }
            guild.roles.retain(|existing| *existing != handle);
            for member in &mut guild.members {
                member.roles.retain(|existing| *existing != handle);
            }
        }
        true
    }
}

impl Cache {
    // -- Message ---------------------------------------------------------

    /// Buat entri message baru dari objek message penuh, SELALU handle
    /// baru walau snowflake sama sudah ter-cache (C++ `MessageManager::
    /// Create`: salinan gateway + REST bisa hidup berdampingan; index
    /// snowflake menunjuk salinan terakhir). Author/channel di-resolve
    /// ke handle ter-cache; channel DM yang belum ter-cache dibuatkan
    /// entri DM. Payload tak lengkap -> [`INVALID_MESSAGE_ID`].
    pub fn add_message(&mut self, data: &Value) -> MessageId {
        let Some(snowflake) = json_id(data) else {
            return INVALID_MESSAGE_ID;
        };
        let author_id = field(data, "author")
            .and_then(|author| field(author, "id"))
            .and_then(Value::as_str)
            .filter(|id| is_valid_snowflake(id))
            .map(str::to_string);
        let channel_id = field(data, "channel_id")
            .and_then(Value::as_str)
            .filter(|id| is_valid_snowflake(id))
            .map(str::to_string);
        let complete = author_id.is_some()
            && channel_id.is_some()
            && field(data, "content").and_then(Value::as_str).is_some()
            && field(data, "tts").and_then(Value::as_bool).is_some()
            && field(data, "mention_everyone")
                .and_then(Value::as_bool)
                .is_some();
        if !complete {
            return INVALID_MESSAGE_ID;
        }
        let author_id = author_id.expect("dicek complete");
        let channel_id = channel_id.expect("dicek complete");
        // Author object ikut di-upsert supaya handle author ter-resolve.
        if let Some(author) = field(data, "author") {
            self.upsert_user(author);
        }
        let mut channel = self.channel_handle(&channel_id);
        if channel == INVALID_CHANNEL_ID
            && field(data, "guild_id").and_then(Value::as_str).is_none()
        {
            channel = self.ensure_dm_channel(&channel_id);
        }
        let handle = self.messages.allocate();
        let mut message = Message::new(handle, snowflake.clone());
        message.channel = channel;
        message.channel_id = channel_id;
        message.author_id = author_id;
        self.merge_message(&mut message, data);
        self.messages.insert(handle, Some(&snowflake), message);
        self.non_persistent_order.push_back(handle);
        self.enforce_message_caps(handle);
        handle
    }

    /// Merge payload (boleh parsial, mis. MESSAGE_UPDATE) ke entri
    /// ter-index snowflake-nya; bila belum ada dan `create_if_missing`,
    /// coba [`Cache::add_message`]. Mengembalikan (handle, baru_dibuat).
    pub fn upsert_message(&mut self, data: &Value, create_if_missing: bool) -> (MessageId, bool) {
        let Some(snowflake) = json_id(data) else {
            return (INVALID_MESSAGE_ID, false);
        };
        if let Some(handle) = self.messages.handle_of(&snowflake) {
            let mut message = self
                .messages
                .map
                .remove(&handle)
                .expect("handle dari index");
            self.merge_message(&mut message, data);
            self.messages.map.insert(handle, message);
            return (handle, false);
        }
        if create_if_missing {
            let handle = self.add_message(data);
            return (handle, handle != INVALID_MESSAGE_ID);
        }
        (INVALID_MESSAGE_ID, false)
    }

    fn merge_message(&mut self, message: &mut Message, data: &Value) {
        merge_str(data, "content", &mut message.content);
        merge_bool(data, "tts", &mut message.tts);
        merge_bool(data, "mention_everyone", &mut message.mention_everyone);
        merge_snowflake(data, "channel_id", &mut message.channel_id);
        merge_snowflake(data, "guild_id", &mut message.guild_id);
        if let Some(author) = field(data, "author") {
            if let Some(id) = field(author, "id").and_then(Value::as_str) {
                if is_valid_snowflake(id) {
                    message.author_id = id.to_string();
                }
            }
        }
        if message.channel == INVALID_CHANNEL_ID && !message.channel_id.is_empty() {
            message.channel = self.channel_handle(&message.channel_id);
        }
        if !message.author_id.is_empty() {
            let author = self.user_handle(&message.author_id);
            if author != INVALID_USER_ID {
                message.author = author;
            }
        }
        if let Some(mentions) = field(data, "mentions").and_then(Value::as_array) {
            message.mention_snowflakes = mentions
                .iter()
                .filter_map(|user| field(user, "id").and_then(Value::as_str))
                .filter(|id| is_valid_snowflake(id))
                .map(str::to_string)
                .collect();
            for user in mentions {
                self.upsert_user(user);
            }
            message.user_mentions = message
                .mention_snowflakes
                .iter()
                .filter_map(|sf| self.users.handle_of(sf))
                .collect();
        }
        if field(data, "mention_roles")
            .and_then(Value::as_array)
            .is_some()
        {
            merge_snowflake_array(data, "mention_roles", &mut message.mention_role_snowflakes);
            message.role_mentions = message
                .mention_role_snowflakes
                .iter()
                .filter_map(|sf| self.roles.handle_of(sf))
                .collect();
        }
        merge_i32(data, "type", &mut message.kind);
        merge_bool(data, "pinned", &mut message.pinned);
        if let Some(flags) = field(data, "flags").and_then(Value::as_i64) {
            message.flags = flags;
        }
        merge_str(data, "timestamp", &mut message.timestamp);
        merge_nullable_str(data, "edited_timestamp", &mut message.edited_timestamp);
        merge_snowflake(data, "webhook_id", &mut message.webhook_id);
        if let Some(reference) = field(data, "message_reference") {
            merge_snowflake(reference, "message_id", &mut message.referenced_message_id);
        }
        if let Some(count) = array_len(data, "attachments") {
            message.attachment_count = count;
        }
        if let Some(count) = array_len(data, "embeds") {
            message.embed_count = count;
        }
        if let Some(count) = array_len(data, "sticker_items") {
            message.sticker_count = count;
        }
        if field(data, "poll").is_some() {
            message.has_poll = !matches!(field(data, "poll"), Some(Value::Null));
        }
    }

    pub fn message(&self, handle: MessageId) -> Option<&Message> {
        self.messages.get(handle)
    }
    pub fn message_mut(&mut self, handle: MessageId) -> Option<&mut Message> {
        self.messages.get_mut(handle)
    }
    pub fn find_message_by_snowflake(&self, snowflake: &str) -> Option<&Message> {
        self.messages.by_snowflake(snowflake)
    }
    pub fn message_handle(&self, snowflake: &str) -> MessageId {
        self.messages
            .handle_of(snowflake)
            .unwrap_or(INVALID_MESSAGE_ID)
    }
    pub fn message_count(&self) -> usize {
        self.messages.len()
    }

    /// Hapus satu salinan message. Bila salinan lain dengan snowflake
    /// sama masih ada, index diarahkannya (C++ EraseMessage).
    pub fn remove_message(&mut self, handle: MessageId) -> bool {
        let Some(message) = self.messages.get(handle) else {
            return false;
        };
        let snowflake = message.id.clone();
        self.messages.remove(handle, &snowflake);
        if !self.messages.index.contains_key(&snowflake) {
            if let Some(survivor) = self
                .messages
                .map
                .values()
                .find(|m| m.id == snowflake)
                .map(|m| m.handle)
            {
                self.messages.index.insert(snowflake, survivor);
            }
        }
        true
    }

    /// Hapus semua salinan snowflake (MESSAGE_DELETE_BULK).
    pub fn remove_messages_by_snowflake(&mut self, snowflake: &str) -> usize {
        let handles: Vec<MessageId> = self
            .messages
            .map
            .values()
            .filter(|m| m.id == snowflake)
            .map(|m| m.handle)
            .collect();
        let count = handles.len();
        for handle in handles {
            self.remove_message(handle);
        }
        count
    }

    /// Pindah bucket persistent/non-persistent (C++ SetPresistent).
    pub fn set_message_persistent(&mut self, handle: MessageId, persistent: bool) -> bool {
        let Some(message) = self.messages.get_mut(handle) else {
            return false;
        };
        if message.persistent == persistent {
            return true;
        }
        message.persistent = persistent;
        if persistent {
            self.persistent_order.push_back(handle);
        } else {
            self.non_persistent_order.push_back(handle);
        }
        self.enforce_message_caps(handle);
        true
    }

    fn enforce_message_caps(&mut self, exempt: MessageId) {
        for persistent in [false, true] {
            let cap = if persistent {
                self.max_persistent_messages
            } else {
                self.max_non_persistent_messages
            };
            loop {
                let count = self
                    .messages
                    .map
                    .values()
                    .filter(|m| m.persistent == persistent)
                    .count();
                if count <= cap {
                    break;
                }
                let order = if persistent {
                    &mut self.persistent_order
                } else {
                    &mut self.non_persistent_order
                };
                let mut evicted = false;
                while let Some(candidate) = order.pop_front() {
                    if candidate == exempt {
                        continue;
                    }
                    match self.messages.get(candidate) {
                        Some(message) if message.persistent == persistent => {
                            self.remove_message(candidate);
                            evicted = true;
                            break;
                        }
                        _ => continue, // basi: sudah dihapus / pindah bucket
                    }
                }
                if !evicted {
                    break;
                }
            }
        }
        // Jaga antrean tetap terbatas (entri basi dibuang berkala).
        for order in [&mut self.non_persistent_order, &mut self.persistent_order] {
            if order.len() > self.messages.len() * 2 + 64 {
                let live: HashSet<MessageId> = self.messages.map.keys().copied().collect();
                order.retain(|handle| live.contains(handle));
            }
        }
    }

    // -- Emoji -----------------------------------------------------------

    /// Emoji lokal (unicode `snowflake` kosong / custom ad-hoc): selalu
    /// handle baru, tidak ter-index (C++ AddEmoji).
    pub fn add_emoji(&mut self, snowflake: &str, name: &str) -> EmojiId {
        let handle = self.emojis.allocate();
        self.emojis.insert(
            handle,
            None,
            Emoji::new(handle, snowflake.to_string(), name.to_string()),
        );
        handle
    }

    /// Upsert emoji guild; handle stabil selama guild mempertahankan
    /// emoji itu. Invalid bila objek tak punya snowflake id valid.
    pub fn upsert_guild_emoji(&mut self, guild_id: &str, data: &Value) -> EmojiId {
        self.upsert_owned_emoji(Some(guild_id), None, data)
    }
    pub fn upsert_application_emoji(&mut self, application_id: &str, data: &Value) -> EmojiId {
        self.upsert_owned_emoji(None, Some(application_id), data)
    }

    fn upsert_owned_emoji(
        &mut self,
        guild_id: Option<&str>,
        application_id: Option<&str>,
        data: &Value,
    ) -> EmojiId {
        let Some(snowflake) = json_id(data) else {
            return INVALID_EMOJI_ID;
        };
        // guild_id di payload menang atas argumen (C++ Emoji::Update).
        let guild_owned = match field(data, "guild_id").and_then(Value::as_str) {
            Some(sf) if is_valid_snowflake(sf) => Some(sf.to_string()),
            _ => guild_id.map(str::to_string),
        };
        let index = if let Some(owner) = &guild_owned {
            self.guild_emojis.entry(owner.clone()).or_default()
        } else if let Some(owner) = application_id {
            self.application_emojis
                .entry(owner.to_string())
                .or_default()
        } else {
            return INVALID_EMOJI_ID;
        };
        let existing = index.get(&snowflake).copied();
        let handle = match existing {
            Some(handle) => handle,
            None => {
                let handle = self.emojis.allocate();
                self.emojis.insert(
                    handle,
                    None,
                    Emoji::new(handle, snowflake.clone(), String::new()),
                );
                let index = if let Some(owner) = &guild_owned {
                    self.guild_emojis.entry(owner.clone()).or_default()
                } else {
                    self.application_emojis
                        .entry(application_id.expect("salah satu pemilik").to_string())
                        .or_default()
                };
                index.insert(snowflake.clone(), handle);
                handle
            }
        };
        if let Some(emoji) = self.emojis.get_mut(handle) {
            merge_emoji_fields(emoji, data);
            if let Some(owner) = &guild_owned {
                emoji.guild_id = owner.clone();
                emoji.application_id.clear();
            } else if let Some(owner) = application_id {
                emoji.application_id = owner.to_string();
                emoji.guild_id.clear();
            }
        }
        handle
    }

    /// Ganti seluruh set emoji guild (GUILD_CREATE / GUILD_EMOJIS_UPDATE
    /// / list REST): yang bertahan mempertahankan handle, yang hilang
    /// dihapus. `emojis` harus array JSON.
    pub fn replace_guild_emojis(&mut self, guild_id: &str, emojis: &Value) {
        self.replace_owned_emojis(Some(guild_id), None, emojis);
    }
    pub fn replace_application_emojis(&mut self, application_id: &str, emojis: &Value) {
        self.replace_owned_emojis(None, Some(application_id), emojis);
    }

    fn replace_owned_emojis(
        &mut self,
        guild_id: Option<&str>,
        application_id: Option<&str>,
        emojis: &Value,
    ) {
        let Some(items) = emojis.as_array() else {
            return;
        };
        let owner = guild_id.or(application_id).expect("pemilik wajib");
        if !is_valid_snowflake(owner) {
            return;
        }
        let mut seen: HashSet<Snowflake> = HashSet::new();
        for item in items {
            if let Some(id) = json_id(item) {
                seen.insert(id);
            }
            self.upsert_owned_emoji(guild_id, application_id, item);
        }
        let index = if guild_id.is_some() {
            self.guild_emojis.get_mut(owner)
        } else {
            self.application_emojis.get_mut(owner)
        };
        let mut doomed = Vec::new();
        if let Some(index) = index {
            index.retain(|snowflake, handle| {
                if seen.contains(snowflake) {
                    true
                } else {
                    doomed.push(*handle);
                    false
                }
            });
        }
        for handle in doomed {
            if let Some(emoji) = self.emojis.get(handle) {
                let id = emoji.id.clone();
                self.emojis.remove(handle, &id);
            }
        }
        if let Some(guild) = self.guilds.by_snowflake(owner).map(|g| g.handle) {
            if guild_id.is_some() {
                let count = self.guild_emoji_count(owner);
                if let Some(guild) = self.guilds.get_mut(guild) {
                    guild.emoji_count = count;
                }
            }
        }
    }

    pub fn emoji(&self, handle: EmojiId) -> Option<&Emoji> {
        self.emojis.get(handle)
    }
    pub fn find_emoji_by_name(&self, name: &str) -> Option<&Emoji> {
        self.emojis.map.values().find(|emoji| emoji.name == name)
    }
    pub fn emoji_count(&self) -> usize {
        self.emojis.len()
    }
    /// Hapus emoji lokal. Emoji guild/application ter-cache ditolak
    /// (pemiliknya gateway/REST, C++ DCC_DeleteEmoji) -> false.
    pub fn remove_emoji(&mut self, handle: EmojiId) -> bool {
        let Some(emoji) = self.emojis.get(handle) else {
            return false;
        };
        if !emoji.guild_id.is_empty() || !emoji.application_id.is_empty() {
            return false;
        }
        let id = emoji.id.clone();
        self.emojis.remove(handle, &id);
        true
    }
    pub fn remove_guild_emoji(&mut self, guild_id: &str, emoji_id: &str) -> bool {
        self.remove_owned_emoji(Some(guild_id), None, emoji_id)
    }
    pub fn remove_application_emoji(&mut self, application_id: &str, emoji_id: &str) -> bool {
        self.remove_owned_emoji(None, Some(application_id), emoji_id)
    }
    fn remove_owned_emoji(
        &mut self,
        guild_id: Option<&str>,
        application_id: Option<&str>,
        emoji_id: &str,
    ) -> bool {
        let owner = guild_id.or(application_id).expect("pemilik wajib");
        let index = if guild_id.is_some() {
            self.guild_emojis.get_mut(owner)
        } else {
            self.application_emojis.get_mut(owner)
        };
        let Some(handle) = index.and_then(|index| index.remove(emoji_id)) else {
            return false;
        };
        self.emojis.remove(handle, emoji_id);
        true
    }
    pub fn guild_emoji_count(&self, guild_id: &str) -> usize {
        self.guild_emojis.get(guild_id).map_or(0, BTreeMap::len)
    }
    pub fn application_emoji_count(&self, application_id: &str) -> usize {
        self.application_emojis
            .get(application_id)
            .map_or(0, BTreeMap::len)
    }
    /// Handle emoji guild ke-`offset` urut snowflake (C++ CachedGuildEmojiAt).
    pub fn guild_emoji_at(&self, guild_id: &str, offset: usize) -> EmojiId {
        self.guild_emojis
            .get(guild_id)
            .and_then(|index| index.values().nth(offset).copied())
            .unwrap_or(INVALID_EMOJI_ID)
    }
    pub fn application_emoji_at(&self, application_id: &str, offset: usize) -> EmojiId {
        self.application_emojis
            .get(application_id)
            .and_then(|index| index.values().nth(offset).copied())
            .unwrap_or(INVALID_EMOJI_ID)
    }
    pub fn find_guild_emoji(&self, guild_id: &str, emoji_id: &str) -> EmojiId {
        self.guild_emojis
            .get(guild_id)
            .and_then(|index| index.get(emoji_id).copied())
            .unwrap_or(INVALID_EMOJI_ID)
    }
    pub fn find_application_emoji(&self, application_id: &str, emoji_id: &str) -> EmojiId {
        self.application_emojis
            .get(application_id)
            .and_then(|index| index.get(emoji_id).copied())
            .unwrap_or(INVALID_EMOJI_ID)
    }

    // -- Sticker & soundboard ---------------------------------------------

    pub fn replace_guild_stickers(&mut self, guild_id: &str, stickers: &Value) {
        let Some(items) = stickers.as_array() else {
            return;
        };
        if !is_valid_snowflake(guild_id) {
            return;
        }
        let mut seen = HashSet::new();
        for item in items {
            if let Some(id) = json_id(item) {
                seen.insert(id);
            }
            self.upsert_sticker(item, guild_id);
        }
        let mut doomed = Vec::new();
        if let Some(index) = self.guild_stickers.get_mut(guild_id) {
            index.retain(|id, _| {
                if seen.contains(id) {
                    true
                } else {
                    doomed.push(id.clone());
                    false
                }
            });
        }
        for id in doomed {
            self.stickers_by_id.remove(&id);
        }
        if let Some(handle) = self.guilds.handle_of(guild_id) {
            let count = self.guild_sticker_count(guild_id);
            if let Some(guild) = self.guilds.get_mut(handle) {
                guild.sticker_count = count;
            }
        }
    }

    /// Upsert satu sticker; `guild_id_hint` untuk payload tanpa guild_id.
    pub fn upsert_sticker(&mut self, data: &Value, guild_id_hint: &str) -> bool {
        let Some(snowflake) = json_id(data) else {
            return false;
        };
        let mut sticker = self
            .stickers_by_id
            .get(&snowflake)
            .cloned()
            .unwrap_or_default();
        sticker.id = snowflake.clone();
        merge_snowflake(data, "guild_id", &mut sticker.guild_id);
        if sticker.guild_id.is_empty() && is_valid_snowflake(guild_id_hint) {
            sticker.guild_id = guild_id_hint.to_string();
        }
        merge_snowflake(data, "pack_id", &mut sticker.pack_id);
        merge_str(data, "name", &mut sticker.name);
        merge_nullable_str(data, "description", &mut sticker.description);
        merge_str(data, "tags", &mut sticker.tags);
        merge_i32(data, "format_type", &mut sticker.format_type);
        merge_i32(data, "type", &mut sticker.kind);
        merge_bool(data, "available", &mut sticker.available);
        if !sticker.guild_id.is_empty() {
            self.guild_stickers
                .entry(sticker.guild_id.clone())
                .or_default()
                .insert(snowflake.clone(), sticker.clone());
        }
        self.stickers_by_id.insert(snowflake, sticker);
        true
    }

    pub fn remove_guild_sticker(&mut self, guild_id: &str, sticker_id: &str) -> bool {
        let removed = self
            .guild_stickers
            .get_mut(guild_id)
            .and_then(|index| index.remove(sticker_id))
            .is_some();
        if removed {
            self.stickers_by_id.remove(sticker_id);
        }
        removed
    }
    pub fn guild_sticker_count(&self, guild_id: &str) -> usize {
        self.guild_stickers.get(guild_id).map_or(0, BTreeMap::len)
    }
    pub fn guild_sticker_at(&self, guild_id: &str, offset: usize) -> Option<&Sticker> {
        self.guild_stickers
            .get(guild_id)
            .and_then(|index| index.values().nth(offset))
    }
    pub fn find_sticker(&self, sticker_id: &str) -> Option<&Sticker> {
        self.stickers_by_id.get(sticker_id)
    }

    /// Ganti set sound satu guild; `guild_id` kosong = sound default.
    pub fn replace_guild_sounds(&mut self, guild_id: &str, sounds: &Value) {
        let Some(items) = sounds.as_array() else {
            return;
        };
        let mut seen = HashSet::new();
        for item in items {
            if let Some(id) = json_id(item) {
                seen.insert(id);
            }
            self.upsert_sound(item);
        }
        if let Some(index) = self.guild_sounds.get_mut(guild_id) {
            index.retain(|id, _| seen.contains(id));
        }
    }

    pub fn upsert_sound(&mut self, data: &Value) -> bool {
        let Some(snowflake) = json_id(data) else {
            return false;
        };
        let guild_id = field(data, "guild_id")
            .and_then(Value::as_str)
            .filter(|id| is_valid_snowflake(id))
            .unwrap_or("")
            .to_string();
        let mut sound = self
            .guild_sounds
            .get(&guild_id)
            .and_then(|index| index.get(&snowflake))
            .cloned()
            .unwrap_or_default();
        sound.id = snowflake.clone();
        sound.guild_id = guild_id.clone();
        merge_str(data, "name", &mut sound.name);
        if let Some(volume) = field(data, "volume").and_then(Value::as_f64) {
            sound.volume = volume;
        }
        merge_snowflake(data, "emoji_id", &mut sound.emoji_id);
        merge_nullable_str(data, "emoji_name", &mut sound.emoji_name);
        merge_bool(data, "available", &mut sound.available);
        self.guild_sounds
            .entry(guild_id)
            .or_default()
            .insert(snowflake, sound);
        true
    }

    pub fn remove_guild_sound(&mut self, guild_id: &str, sound_id: &str) -> bool {
        self.guild_sounds
            .get_mut(guild_id)
            .and_then(|index| index.remove(sound_id))
            .is_some()
    }
    pub fn guild_sound_count(&self, guild_id: &str) -> usize {
        self.guild_sounds.get(guild_id).map_or(0, BTreeMap::len)
    }
    pub fn guild_sound_at(&self, guild_id: &str, offset: usize) -> Option<&SoundboardSound> {
        self.guild_sounds
            .get(guild_id)
            .and_then(|index| index.values().nth(offset))
    }

    // -- Webhook -----------------------------------------------------------

    pub fn upsert_webhook(&mut self, data: &Value) -> WebhookId {
        let Some(snowflake) = json_id(data) else {
            return INVALID_WEBHOOK_ID;
        };
        let handle = match self.webhooks.handle_of(&snowflake) {
            Some(handle) => handle,
            None => {
                let handle = self.webhooks.allocate();
                self.webhooks.insert(
                    handle,
                    Some(&snowflake),
                    Webhook::new(handle, snowflake.clone()),
                );
                handle
            }
        };
        if let Some(user) = field(data, "user") {
            self.upsert_user(user);
        }
        let guild_sf = field(data, "guild_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let channel_sf = field(data, "channel_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let guild = self.guild_handle(&guild_sf);
        let channel = self.channel_handle(&channel_sf);
        if let Some(webhook) = self.webhooks.get_mut(handle) {
            merge_i32(data, "type", &mut webhook.kind);
            merge_snowflake(data, "guild_id", &mut webhook.guild_id);
            merge_snowflake(data, "channel_id", &mut webhook.channel_id);
            merge_nullable_str(data, "name", &mut webhook.name);
            merge_nullable_str(data, "avatar", &mut webhook.avatar);
            merge_str(data, "token", &mut webhook.token);
            merge_snowflake(data, "application_id", &mut webhook.application_id);
            if let Some(source) = field(data, "source_guild") {
                merge_snowflake(source, "id", &mut webhook.source_guild_id);
            }
            if let Some(source) = field(data, "source_channel") {
                merge_snowflake(source, "id", &mut webhook.source_channel_id);
            }
            merge_str(data, "url", &mut webhook.url);
            if guild != INVALID_GUILD_ID {
                webhook.guild = guild;
            }
            if channel != INVALID_CHANNEL_ID {
                webhook.channel = channel;
            }
        }
        handle
    }

    pub fn webhook(&self, handle: WebhookId) -> Option<&Webhook> {
        self.webhooks.get(handle)
    }
    pub fn find_webhook_by_snowflake(&self, snowflake: &str) -> Option<&Webhook> {
        self.webhooks.by_snowflake(snowflake)
    }
    pub fn webhook_handle(&self, snowflake: &str) -> WebhookId {
        self.webhooks
            .handle_of(snowflake)
            .unwrap_or(INVALID_WEBHOOK_ID)
    }
    pub fn webhook_handles(&self) -> Vec<WebhookId> {
        self.webhooks.handles()
    }
    pub fn remove_webhook(&mut self, handle: WebhookId) -> bool {
        let Some(webhook) = self.webhooks.get(handle) else {
            return false;
        };
        let snowflake = webhook.id.clone();
        self.webhooks.remove(handle, &snowflake);
        true
    }

    // -- Interaction -------------------------------------------------------

    /// Cache interaction gateway. Wajib `id` snowflake valid + `token`
    /// (C++: tanpa itu interaction tak boleh sampai ke Pawn). User dari
    /// `member.user`/`user` dan `data.resolved.users` ikut di-upsert;
    /// opsi command diratakan ke [`Interaction::options`].
    pub fn add_interaction(&mut self, data: &Value) -> InteractionId {
        let Some(snowflake) = json_id(data) else {
            return INVALID_INTERACTION_ID;
        };
        let token = field(data, "token").and_then(Value::as_str).unwrap_or("");
        if token.is_empty() {
            return INVALID_INTERACTION_ID;
        }
        let user_data = field(data, "member")
            .and_then(|member| field(member, "user"))
            .or_else(|| field(data, "user"));
        let user = user_data.map_or(INVALID_USER_ID, |user| self.upsert_user(user));
        let mut mentions = Vec::new();
        if let Some(users) = field(data, "data")
            .and_then(|data| field(data, "resolved"))
            .and_then(|resolved| field(resolved, "users"))
            .and_then(Value::as_object)
        {
            for user in users.values() {
                let handle = self.upsert_user(user);
                if handle != INVALID_USER_ID {
                    mentions.push(handle);
                }
            }
        }
        let guild_sf = field(data, "guild_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let channel_sf = field(data, "channel_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut options = Vec::new();
        if let Some(items) = field(data, "data")
            .and_then(|data| field(data, "options"))
            .and_then(Value::as_array)
        {
            for item in items {
                flatten_option(item, "", &mut options, 0);
            }
        }
        let handle = self.interactions.allocate();
        let interaction = Interaction {
            handle,
            id: snowflake.clone(),
            application_id: field(data, "application_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            kind: field(data, "type")
                .and_then(Value::as_i64)
                .and_then(|kind| i32::try_from(kind).ok())
                .unwrap_or(0),
            guild: self.guild_handle(&guild_sf),
            guild_id: guild_sf,
            channel: self.channel_handle(&channel_sf),
            channel_id: channel_sf,
            user,
            user_id: if user != INVALID_USER_ID {
                self.user(user).map(|u| u.id.clone()).unwrap_or_default()
            } else {
                String::new()
            },
            token: token.to_string(),
            options,
            mentions,
            responded: false,
            created_at: Instant::now(),
            raw: data.clone(),
        };
        self.interactions
            .insert(handle, Some(&snowflake), interaction);
        self.prune_expired_interactions();
        handle
    }

    pub fn interaction(&self, handle: InteractionId) -> Option<&Interaction> {
        self.interactions.get(handle)
    }
    pub fn interaction_mut(&mut self, handle: InteractionId) -> Option<&mut Interaction> {
        self.interactions.get_mut(handle)
    }
    pub fn find_interaction_by_snowflake(&self, snowflake: &str) -> Option<&Interaction> {
        self.interactions.by_snowflake(snowflake)
    }
    pub fn interaction_count(&self) -> usize {
        self.interactions.len()
    }
    pub fn remove_interaction(&mut self, handle: InteractionId) -> bool {
        let Some(interaction) = self.interactions.get(handle) else {
            return false;
        };
        let snowflake = interaction.id.clone();
        self.interactions.remove(handle, &snowflake);
        true
    }
    /// Buang interaction lewat 15 menit; mengembalikan jumlah terbuang.
    pub fn prune_expired_interactions(&mut self) -> usize {
        let now = Instant::now();
        let doomed: Vec<InteractionId> = self
            .interactions
            .map
            .values()
            .filter(|interaction| interaction.is_expired(now))
            .map(|interaction| interaction.handle)
            .collect();
        let count = doomed.len();
        for handle in doomed {
            self.remove_interaction(handle);
        }
        count
    }

    // -- Ban / invite / voice / presence -----------------------------------

    pub fn note_ban_added(&mut self, guild_id: &str, user_id: &str, reason: &str) {
        self.bans
            .entry(guild_id.to_string())
            .or_default()
            .insert(user_id.to_string(), reason.to_string());
    }
    pub fn note_ban_removed(&mut self, guild_id: &str, user_id: &str) {
        if let Some(bans) = self.bans.get_mut(guild_id) {
            bans.remove(user_id);
        }
    }
    /// Ganti set ban satu guild dari daftar lengkap (halaman GET bans).
    pub fn replace_guild_bans(&mut self, guild_id: &str, bans: HashMap<Snowflake, String>) {
        self.bans.insert(guild_id.to_string(), bans);
    }
    pub fn is_user_banned(&self, guild_id: &str, user_id: &str) -> bool {
        self.bans
            .get(guild_id)
            .is_some_and(|bans| bans.contains_key(user_id))
    }
    pub fn ban_reason(&self, guild_id: &str, user_id: &str) -> Option<&str> {
        self.bans.get(guild_id)?.get(user_id).map(String::as_str)
    }
    pub fn cached_ban_count(&self, guild_id: &str) -> usize {
        self.bans.get(guild_id).map_or(0, HashMap::len)
    }

    pub fn note_invite_created(&mut self, invite: Invite) {
        self.invites.insert(invite.code.clone(), invite);
    }
    pub fn note_invite_deleted(&mut self, code: &str) {
        self.invites.remove(code);
    }
    pub fn find_invite(&self, code: &str) -> Option<&Invite> {
        self.invites.get(code)
    }
    pub fn cached_invite_count(&self) -> usize {
        self.invites.len()
    }

    /// Endpoint voice server guild; token voice sengaja TIDAK di-cache
    /// (kredensial berumur pendek, aturan C++).
    pub fn note_voice_server(&mut self, guild_id: &str, endpoint: &str) {
        self.voice_servers
            .insert(guild_id.to_string(), endpoint.to_string());
    }
    pub fn voice_server_endpoint(&self, guild_id: &str) -> Option<&str> {
        self.voice_servers.get(guild_id).map(String::as_str)
    }
    pub fn note_voice_channel_status(&mut self, guild_id: &str, channel_id: &str, status: &str) {
        let entry = self
            .voice_channels
            .entry(channel_id.to_string())
            .or_insert_with(|| (guild_id.to_string(), None, None));
        entry.0 = guild_id.to_string();
        entry.1 = Some(status.to_string());
    }
    pub fn note_voice_channel_start_time(
        &mut self,
        guild_id: &str,
        channel_id: &str,
        start_time: &str,
    ) {
        let entry = self
            .voice_channels
            .entry(channel_id.to_string())
            .or_insert_with(|| (guild_id.to_string(), None, None));
        entry.0 = guild_id.to_string();
        entry.2 = Some(start_time.to_string());
    }
    /// (guild_id, status, start_time) voice channel bila pernah dicatat.
    pub fn voice_channel_info(
        &self,
        channel_id: &str,
    ) -> Option<(&str, Option<&str>, Option<&str>)> {
        self.voice_channels
            .get(channel_id)
            .map(|(guild, status, start)| (guild.as_str(), status.as_deref(), start.as_deref()))
    }
    pub fn note_voice_state(&mut self, guild_id: &str, user_id: &str, state: VoiceState) {
        self.voice_states
            .insert((guild_id.to_string(), user_id.to_string()), state);
    }
    pub fn voice_state(&self, guild_id: &str, user_id: &str) -> Option<&VoiceState> {
        self.voice_states
            .get(&(guild_id.to_string(), user_id.to_string()))
    }

    pub fn note_member_presence(
        &mut self,
        guild_id: &str,
        user_id: &str,
        presence: MemberPresence,
    ) {
        self.member_presences
            .insert((guild_id.to_string(), user_id.to_string()), presence);
    }
    pub fn member_presence(&self, guild_id: &str, user_id: &str) -> Option<&MemberPresence> {
        self.member_presences
            .get(&(guild_id.to_string(), user_id.to_string()))
    }
}

/// Ratakan opsi command bersarang; kedalaman dibatasi (payload jaringan).
fn flatten_option(data: &Value, parent_path: &str, out: &mut Vec<InteractionOption>, depth: usize) {
    if depth > 8 {
        return;
    }
    let name = field(data, "name").and_then(Value::as_str).unwrap_or("");
    let full_name = if parent_path.is_empty() {
        name.to_string()
    } else {
        format!("{parent_path}/{name}")
    };
    let value = match field(data, "value") {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Bool(value)) => value.to_string(),
        Some(Value::Number(value)) => value.to_string(),
        _ => String::new(),
    };
    out.push(InteractionOption {
        kind: field(data, "type")
            .and_then(Value::as_i64)
            .and_then(|kind| i32::try_from(kind).ok())
            .unwrap_or(0),
        name: name.to_string(),
        full_name: full_name.clone(),
        value,
        focused: field(data, "focused")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    });
    if let Some(children) = field(data, "options").and_then(Value::as_array) {
        for child in children {
            flatten_option(child, &full_name, out, depth + 1);
        }
    }
}

// ---------------------------------------------------------------------------
// Merge field per entity (dipakai upsert; field absen = nilai lama).
// ---------------------------------------------------------------------------

fn merge_guild_fields(guild: &mut Guild, data: &Value) {
    merge_str(data, "name", &mut guild.name);
    merge_snowflake(data, "owner_id", &mut guild.owner_id);
    merge_nullable_str(data, "description", &mut guild.description);
    merge_nullable_str(data, "icon", &mut guild.icon);
    merge_nullable_str(data, "banner", &mut guild.banner);
    merge_nullable_str(data, "splash", &mut guild.splash);
    merge_nullable_str(data, "discovery_splash", &mut guild.discovery_splash);
    merge_nullable_str(data, "vanity_url_code", &mut guild.vanity_url_code);
    merge_str(data, "preferred_locale", &mut guild.preferred_locale);
    merge_snowflake(data, "system_channel_id", &mut guild.system_channel_id);
    merge_snowflake(data, "rules_channel_id", &mut guild.rules_channel_id);
    merge_snowflake(
        data,
        "public_updates_channel_id",
        &mut guild.public_updates_channel_id,
    );
    merge_snowflake(data, "afk_channel_id", &mut guild.afk_channel_id);
    merge_snowflake(data, "widget_channel_id", &mut guild.widget_channel_id);
    merge_i32(data, "verification_level", &mut guild.verification_level);
    merge_i32(data, "mfa_level", &mut guild.mfa_level);
    merge_i32(data, "premium_tier", &mut guild.premium_tier);
    merge_i32(data, "nsfw_level", &mut guild.nsfw_level);
    merge_i32(
        data,
        "explicit_content_filter",
        &mut guild.explicit_content_filter,
    );
    merge_i32(
        data,
        "default_message_notifications",
        &mut guild.default_message_notifications,
    );
    merge_i32(data, "afk_timeout", &mut guild.afk_timeout);
    merge_i32(
        data,
        "system_channel_flags",
        &mut guild.system_channel_flags,
    );
    merge_i64_non_negative(data, "member_count", &mut guild.member_count);
    merge_i64_non_negative(
        data,
        "approximate_member_count",
        &mut guild.approximate_member_count,
    );
    merge_i64_non_negative(
        data,
        "approximate_presence_count",
        &mut guild.approximate_presence_count,
    );
    merge_bool(data, "widget_enabled", &mut guild.widget_enabled);
    merge_bool(
        data,
        "premium_progress_bar_enabled",
        &mut guild.premium_progress_bar_enabled,
    );
    merge_string_array(data, "features", &mut guild.features);
    if let Some(count) = array_len(data, "emojis") {
        guild.emoji_count = count;
    }
    if let Some(count) = array_len(data, "stickers") {
        guild.sticker_count = count;
    }
}

fn merge_channel_fields(channel: &mut Channel, data: &Value) {
    merge_i32(data, "type", &mut channel.kind);
    merge_snowflake(data, "guild_id", &mut channel.guild_id);
    merge_nullable_str(data, "name", &mut channel.name);
    merge_nullable_str(data, "topic", &mut channel.topic);
    merge_i32(data, "position", &mut channel.position);
    merge_bool(data, "nsfw", &mut channel.nsfw);
    merge_snowflake(data, "parent_id", &mut channel.parent_id);
    merge_i32(data, "bitrate", &mut channel.bitrate);
    merge_i32(data, "user_limit", &mut channel.user_limit);
    merge_i32(
        data,
        "rate_limit_per_user",
        &mut channel.rate_limit_per_user,
    );
    merge_i32(data, "flags", &mut channel.flags);
    merge_i32(
        data,
        "default_auto_archive_duration",
        &mut channel.default_auto_archive_duration,
    );
    merge_i32(
        data,
        "default_thread_rate_limit_per_user",
        &mut channel.default_thread_rate_limit_per_user,
    );
    merge_i32(data, "default_sort_order", &mut channel.default_sort_order);
    merge_i32(
        data,
        "default_forum_layout",
        &mut channel.default_forum_layout,
    );
    merge_snowflake(data, "owner_id", &mut channel.owner_id);
    merge_snowflake(data, "last_message_id", &mut channel.last_message_id);
    merge_i32(data, "member_count", &mut channel.member_count);
    merge_i32(data, "message_count", &mut channel.message_count);
    merge_snowflake_array(data, "applied_tags", &mut channel.applied_tags);
    if let Some(metadata) = field(data, "thread_metadata") {
        merge_bool(metadata, "archived", &mut channel.archived);
        merge_bool(metadata, "locked", &mut channel.locked);
        merge_bool(metadata, "invitable", &mut channel.invitable);
        merge_i32(
            metadata,
            "auto_archive_duration",
            &mut channel.auto_archive_duration,
        );
    }
}

fn merge_user_fields(user: &mut User, data: &Value) {
    merge_str(data, "username", &mut user.username);
    if field(data, "discriminator")
        .and_then(Value::as_str)
        .is_some()
    {
        merge_str(data, "discriminator", &mut user.discriminator);
    } else if user.discriminator.is_empty() {
        user.discriminator = "0".to_string();
    }
    merge_bool(data, "bot", &mut user.bot);
    merge_bool(data, "verified", &mut user.verified);
    merge_nullable_str(data, "global_name", &mut user.global_name);
    merge_nullable_str(data, "avatar", &mut user.avatar);
    merge_nullable_str(data, "banner", &mut user.banner);
    merge_nullable_str(data, "banner_color", &mut user.banner_color);
    merge_str(data, "locale", &mut user.locale);
    match field(data, "accent_color") {
        Some(Value::Number(number)) => {
            if let Some(value) = number.as_i64().and_then(|v| i32::try_from(v).ok()) {
                user.accent_color = value;
            }
        }
        Some(Value::Null) => user.accent_color = -1,
        _ => {}
    }
    merge_u64(data, "flags", &mut user.flags);
    merge_u64(data, "public_flags", &mut user.public_flags);
    merge_i32(data, "premium_type", &mut user.premium_type);
}

fn merge_role_fields(role: &mut Role, data: &Value) {
    merge_str(data, "name", &mut role.name);
    merge_u32(data, "color", &mut role.color);
    merge_bool(data, "hoist", &mut role.hoist);
    merge_u32(data, "position", &mut role.position);
    merge_u64_string(data, "permissions", &mut role.permissions);
    merge_bool(data, "mentionable", &mut role.mentionable);
    merge_nullable_str(data, "icon", &mut role.icon);
    merge_nullable_str(data, "unicode_emoji", &mut role.unicode_emoji);
    merge_bool(data, "managed", &mut role.managed);
    merge_u64(data, "flags", &mut role.flags);
    match field(data, "tags") {
        Some(tags @ Value::Object(_)) => role.tags_json = tags.to_string(),
        Some(Value::Null) => role.tags_json.clear(),
        _ => {}
    }
}

fn merge_emoji_fields(emoji: &mut Emoji, data: &Value) {
    merge_nullable_str(data, "name", &mut emoji.name);
    merge_bool(data, "animated", &mut emoji.animated);
    merge_bool(data, "available", &mut emoji.available);
    merge_bool(data, "managed", &mut emoji.managed);
    merge_bool(data, "require_colons", &mut emoji.require_colons);
    merge_snowflake_array(data, "roles", &mut emoji.roles);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn guild_create() -> Value {
        json!({
            "id": "100000000000000001",
            "name": "Djava",
            "owner_id": "200000000000000001",
            "icon": "abc123",
            "description": null,
            "verification_level": 2,
            "premium_tier": 3,
            "member_count": 42,
            "features": ["COMMUNITY", "NEWS"],
            "system_channel_id": "300000000000000001",
            "roles": [
                {"id": "100000000000000001", "name": "@everyone", "color": 0,
                 "hoist": false, "position": 0, "permissions": "104324673",
                 "mentionable": false},
                {"id": "400000000000000001", "name": "Admin", "color": 16711680,
                 "hoist": true, "position": 5, "permissions": "8",
                 "mentionable": true, "icon": null, "tags": {"bot_id": "200000000000000002"}}
            ],
            "channels": [
                {"id": "300000000000000002", "type": 4, "name": "Kategori", "position": 0},
                {"id": "300000000000000001", "type": 0, "name": "umum",
                 "topic": "ngobrol", "position": 1, "nsfw": false,
                 "parent_id": "300000000000000002", "rate_limit_per_user": 5,
                 "guild_id": "100000000000000001"},
                {"id": "300000000000000003", "type": 11, "name": "thread-1",
                 "parent_id": "300000000000000001",
                 "thread_metadata": {"archived": false, "locked": true,
                                     "auto_archive_duration": 1440}}
            ],
            "members": [
                {"user": {"id": "200000000000000001", "username": "farhan",
                          "discriminator": "0", "global_name": "Farhan",
                          "avatar": "deadbeef", "bot": false, "public_flags": 64},
                 "nick": "boss", "roles": ["400000000000000001"],
                 "joined_at": "2024-01-01T00:00:00.000000+00:00",
                 "deaf": false, "mute": false, "flags": 0},
                {"user": {"id": "200000000000000002", "username": "botnya",
                          "discriminator": "0", "bot": true},
                 "roles": [], "joined_at": "2024-01-02T00:00:00.000000+00:00"}
            ],
            "emojis": [
                {"id": "500000000000000001", "name": "pepe", "animated": true,
                 "available": true, "require_colons": true, "roles": []}
            ],
            "stickers": [
                {"id": "600000000000000001", "name": "stiker", "format_type": 1,
                 "type": 2, "available": true, "tags": "halo"}
            ]
        })
    }

    #[test]
    fn snowflake_validation() {
        assert!(is_valid_snowflake("100000000000000001"));
        assert!(!is_valid_snowflake(""));
        assert!(!is_valid_snowflake("0"));
        assert!(!is_valid_snowflake("12a3"));
        assert!(!is_valid_snowflake("-5"));
        assert_eq!(parse_snowflake("42"), Some(42));
    }

    #[test]
    fn guild_create_cascades_and_relations() {
        let mut cache = Cache::new();
        let guild = cache.upsert_guild(&guild_create());
        assert_eq!(guild, 1);
        let entity = cache.guild(guild).expect("guild ada");
        assert_eq!(entity.name, "Djava");
        assert_eq!(entity.owner_id, "200000000000000001");
        assert_eq!(entity.verification_level, 2);
        assert_eq!(entity.member_count, 42);
        assert!(entity.has_feature("COMMUNITY"));
        assert_eq!(entity.roles.len(), 2);
        assert_eq!(entity.channels.len(), 3);
        assert_eq!(entity.members.len(), 2);
        assert_eq!(entity.emoji_count, 1);
        assert_eq!(entity.sticker_count, 1);

        // find by snowflake / name / handle
        assert_eq!(cache.guild_handle("100000000000000001"), guild);
        assert_eq!(
            cache.find_guild_by_name("Djava").map(|g| g.handle),
            Some(guild)
        );
        assert!(cache.find_guild_by_name("djava").is_none());

        // relasi guild-channel + parent
        let umum = cache.channel_handle("300000000000000001");
        assert_ne!(umum, INVALID_CHANNEL_ID);
        let channel = cache.channel(umum).expect("channel ada");
        assert_eq!(channel.guild, guild);
        assert_eq!(channel.topic, "ngobrol");
        assert_eq!(channel.rate_limit_per_user, 5);
        assert_eq!(
            cache.channel_parent(umum),
            cache.channel_handle("300000000000000002")
        );
        let thread = cache.channel_handle("300000000000000003");
        assert!(cache.channel(thread).expect("thread").is_thread());
        assert!(cache.channel(thread).expect("thread").locked);
        assert_eq!(
            cache.find_channel_by_name("umum").map(|c| c.handle),
            Some(umum)
        );

        // relasi member-role
        let farhan = cache.user_handle("200000000000000001");
        let admin = cache.role_handle("400000000000000001");
        let member = cache.member(guild, farhan).expect("member ada");
        assert_eq!(member.nick, "boss");
        assert_eq!(member.roles, vec![admin]);
        let role = cache.role(admin).expect("role ada");
        assert_eq!(role.permissions, 8);
        assert_eq!(role.color, 16711680);
        assert!(role.hoist && role.mentionable);
        assert!(role.tags_json.contains("bot_id"));
        assert_eq!(role.guild, guild);
        assert_eq!(
            cache.find_role_by_name("Admin").map(|r| r.handle),
            Some(admin)
        );

        // user getter + find by name
        let user = cache.user(farhan).expect("user ada");
        assert_eq!(user.global_name, "Farhan");
        assert!(!user.bot);
        assert_eq!(
            cache.find_user_by_name("farhan", "0").map(|u| u.handle),
            Some(farhan)
        );

        // emoji + sticker guild
        let emoji = cache.find_guild_emoji("100000000000000001", "500000000000000001");
        assert_ne!(emoji, INVALID_EMOJI_ID);
        assert!(cache.emoji(emoji).expect("emoji").animated);
        assert_eq!(cache.guild_emoji_at("100000000000000001", 0), emoji);
        assert_eq!(cache.guild_sticker_count("100000000000000001"), 1);
        assert_eq!(
            cache
                .find_sticker("600000000000000001")
                .map(|s| s.name.as_str()),
            Some("stiker")
        );
    }

    #[test]
    fn upsert_merges_partial_and_keeps_handle() {
        let mut cache = Cache::new();
        let guild = cache.upsert_guild(&guild_create());
        // GUILD_UPDATE parsial: nama berubah, field lain utuh, null mengosongkan.
        let again = cache.upsert_guild(&json!({
            "id": "100000000000000001", "name": "Djava Baru", "icon": null
        }));
        assert_eq!(again, guild);
        let entity = cache.guild(guild).expect("guild");
        assert_eq!(entity.name, "Djava Baru");
        assert_eq!(entity.icon, "");
        assert_eq!(entity.member_count, 42);
        assert_eq!(entity.channels.len(), 3);
        assert_eq!(cache.guild_count(), 1);

        // Channel parsial tanpa type tetap merge ke entri lama.
        let umum = cache.channel_handle("300000000000000001");
        let merged = cache.upsert_channel(
            &json!({"id": "300000000000000001", "topic": null}),
            INVALID_GUILD_ID,
        );
        assert_eq!(merged, umum);
        assert_eq!(cache.channel(umum).expect("channel").topic, "");
        assert_eq!(cache.channel(umum).expect("channel").name, "umum");

        // User parsial id-saja tidak menimpa; dengan username meng-update.
        let farhan = cache.user_handle("200000000000000001");
        assert_eq!(
            cache.upsert_user(&json!({"id": "200000000000000001"})),
            farhan
        );
        assert_eq!(cache.user(farhan).expect("user").username, "farhan");
        cache.upsert_user(&json!({
            "id": "200000000000000001", "username": "farhan2", "avatar": null
        }));
        let user = cache.user(farhan).expect("user");
        assert_eq!(user.username, "farhan2");
        assert_eq!(user.avatar, "");
        assert_eq!(user.global_name, "Farhan");
    }

    #[test]
    fn invalid_payloads_rejected() {
        let mut cache = Cache::new();
        assert_eq!(
            cache.upsert_guild(&json!({"name": "tanpa id"})),
            INVALID_GUILD_ID
        );
        assert_eq!(
            cache.upsert_guild(&json!({"id": "bukan-angka", "name": "x"})),
            INVALID_GUILD_ID
        );
        assert_eq!(
            cache.upsert_channel(
                &json!({"id": "300000000000000009", "name": "tanpa type"}),
                0
            ),
            INVALID_CHANNEL_ID
        );
        assert_eq!(
            cache.upsert_user(&json!({"id": "200000000000000009"})),
            INVALID_USER_ID
        );
        assert_eq!(
            cache.upsert_role(&json!({"name": "tanpa id"}), 0),
            INVALID_ROLE_ID
        );
        assert_eq!(cache.guild_count(), 0);
        assert_eq!(cache.channel_count(), 0);
        assert_eq!(cache.user_count(), 0);
    }

    #[test]
    fn handles_monotonic_not_reused() {
        let mut cache = Cache::new();
        let first = cache.upsert_user(&json!({"id": "200000000000000001", "username": "a"}));
        let second = cache.upsert_user(&json!({"id": "200000000000000002", "username": "b"}));
        assert_eq!((first, second), (1, 2));
        assert!(cache.remove_user(first));
        // Handle bebas tidak dipakai ulang (perilaku C++ audit #12).
        let third = cache.upsert_user(&json!({"id": "200000000000000003", "username": "c"}));
        assert_eq!(third, 3);
        assert!(cache.user(first).is_none());
        // Snowflake sama sesudah hapus dapat handle baru yang lebih besar.
        let again = cache.upsert_user(&json!({"id": "200000000000000001", "username": "a"}));
        assert_eq!(again, 4);
    }

    #[test]
    fn remove_guild_cascades() {
        let mut cache = Cache::new();
        let guild = cache.upsert_guild(&guild_create());
        let umum = cache.channel_handle("300000000000000001");
        let admin = cache.role_handle("400000000000000001");
        assert!(cache.remove_guild(guild));
        assert!(cache.guild(guild).is_none());
        assert!(cache.channel(umum).is_none());
        assert!(cache.role(admin).is_none());
        assert_eq!(cache.guild_emoji_count("100000000000000001"), 0);
        assert!(cache.find_sticker("600000000000000001").is_none());
        // User tidak ikut terhapus.
        assert_ne!(cache.user_handle("200000000000000001"), INVALID_USER_ID);
        assert!(!cache.remove_guild(guild));
    }

    #[test]
    fn remove_role_and_channel_unlink() {
        let mut cache = Cache::new();
        let guild = cache.upsert_guild(&guild_create());
        let farhan = cache.user_handle("200000000000000001");
        let admin = cache.role_handle("400000000000000001");
        assert!(cache.remove_role(admin));
        assert!(cache
            .member(guild, farhan)
            .expect("member")
            .roles
            .is_empty());
        assert!(!cache.guild(guild).expect("guild").roles.contains(&admin));

        let umum = cache.channel_handle("300000000000000001");
        assert!(cache.remove_channel(umum));
        assert!(!cache.guild(guild).expect("guild").channels.contains(&umum));
        assert_eq!(
            cache.channel_handle("300000000000000001"),
            INVALID_CHANNEL_ID
        );
    }

    #[test]
    fn member_role_relation_ops() {
        let mut cache = Cache::new();
        let guild = cache.upsert_guild(&guild_create());
        let bot = cache.user_handle("200000000000000002");
        let admin = cache.role_handle("400000000000000001");
        assert!(cache.add_member_role(guild, bot, admin));
        assert!(cache.add_member_role(guild, bot, admin)); // tanpa duplikat
        assert_eq!(cache.member(guild, bot).expect("member").roles, vec![admin]);
        assert!(cache.remove_member_role(guild, bot, admin));
        assert!(!cache.remove_member_role(guild, bot, admin));
        assert!(cache.update_member_presence(guild, bot, "idle"));
        assert_eq!(
            cache.member(guild, bot).expect("member").status,
            PresenceStatus::Idle
        );
        assert!(cache.remove_member(guild, bot));
        assert!(cache.member(guild, bot).is_none());
    }

    fn message_json(id: &str, content: &str) -> Value {
        json!({
            "id": id,
            "channel_id": "300000000000000001",
            "guild_id": "100000000000000001",
            "author": {"id": "200000000000000001", "username": "farhan", "discriminator": "0"},
            "content": content,
            "timestamp": "2026-12-27T10:00:00.000000+00:00",
            "edited_timestamp": null,
            "tts": false,
            "mention_everyone": false,
            "mentions": [{"id": "200000000000000002", "username": "botnya",
                          "discriminator": "0", "bot": true}],
            "mention_roles": ["400000000000000001"],
            "attachments": [],
            "embeds": [{"title": "halo"}],
            "type": 0,
            "pinned": false,
            "flags": 0
        })
    }

    #[test]
    fn message_lifecycle() {
        let mut cache = Cache::new();
        cache.upsert_guild(&guild_create());
        let handle = cache.add_message(&message_json(
            "700000000000000001",
            "halo <@200000000000000002>",
        ));
        assert_ne!(handle, INVALID_MESSAGE_ID);
        let message = cache.message(handle).expect("message");
        assert_eq!(message.channel, cache.channel_handle("300000000000000001"));
        assert_eq!(message.author, cache.user_handle("200000000000000001"));
        assert_eq!(
            message.user_mentions,
            vec![cache.user_handle("200000000000000002")]
        );
        assert_eq!(
            message.role_mentions,
            vec![cache.role_handle("400000000000000001")]
        );
        assert_eq!(message.embed_count, 1);

        // MESSAGE_UPDATE parsial merge ke entri yang sama.
        let (same, created) = cache.upsert_message(
            &json!({"id": "700000000000000001", "content": "halo (edit)",
                    "edited_timestamp": "2026-12-27T10:01:00.000000+00:00"}),
            false,
        );
        assert_eq!((same, created), (handle, false));
        assert_eq!(
            cache.message(handle).expect("message").content,
            "halo (edit)"
        );

        // Salinan kedua snowflake sama = handle baru; index ke salinan
        // terakhir, hapus satu mengembalikan index ke yang selamat.
        let copy = cache.add_message(&message_json("700000000000000001", "halo"));
        assert_ne!(copy, handle);
        assert_eq!(cache.message_handle("700000000000000001"), copy);
        assert!(cache.remove_message(copy));
        assert_eq!(cache.message_handle("700000000000000001"), handle);
        assert_eq!(cache.remove_messages_by_snowflake("700000000000000001"), 1);
        assert_eq!(cache.message_count(), 0);

        // Payload tak lengkap ditolak; upsert tanpa create tidak membuat.
        assert_eq!(
            cache.add_message(&json!({"id": "700000000000000002", "content": "x"})),
            INVALID_MESSAGE_ID
        );
        assert_eq!(
            cache.upsert_message(&json!({"id": "700000000000000003"}), false),
            (INVALID_MESSAGE_ID, false)
        );
    }

    #[test]
    fn message_dm_channel_autocreated_and_caps() {
        let mut cache = Cache::new();
        cache.max_non_persistent_messages = 2;
        let dm = json!({
            "id": "700000000000000010", "channel_id": "300000000000000099",
            "author": {"id": "200000000000000001", "username": "farhan", "discriminator": "0"},
            "content": "dm", "tts": false, "mention_everyone": false,
            "mentions": [], "mention_roles": [], "attachments": [], "embeds": []
        });
        let first = cache.add_message(&dm);
        let channel = cache.channel_handle("300000000000000099");
        assert_ne!(channel, INVALID_CHANNEL_ID);
        assert!(cache.channel(channel).expect("dm").is_dm());
        assert_eq!(cache.message(first).expect("msg").channel, channel);

        let mut second = dm.clone();
        second["id"] = json!("700000000000000011");
        let second = cache.add_message(&second);
        assert!(cache.set_message_persistent(second, true));
        let mut third = dm.clone();
        third["id"] = json!("700000000000000012");
        cache.add_message(&third);
        let mut fourth = dm.clone();
        fourth["id"] = json!("700000000000000013");
        cache.add_message(&fourth);
        // Bucket non-persistent cap 2: yang pertama ter-evict FIFO,
        // yang persistent selamat.
        assert!(cache.message(first).is_none());
        assert!(cache.message(second).is_some());
        assert_eq!(cache.message_count(), 3);
    }

    #[test]
    fn user_eviction_skips_bots() {
        let mut cache = Cache::new();
        cache.max_cached_users = 2;
        let bot = cache.upsert_user(&json!({
            "id": "200000000000000001", "username": "bot", "bot": true
        }));
        let a = cache.upsert_user(&json!({"id": "200000000000000002", "username": "a"}));
        let b = cache.upsert_user(&json!({"id": "200000000000000003", "username": "b"}));
        assert!(cache.user(bot).is_some());
        assert!(cache.user(a).is_none());
        assert!(cache.user(b).is_some());
    }

    #[test]
    fn emoji_local_vs_guild_and_replace() {
        let mut cache = Cache::new();
        cache.upsert_guild(&guild_create());
        // Emoji lokal unicode: handle baru tiap kali, boleh dihapus.
        let local = cache.add_emoji("", "🔥");
        assert!(cache.remove_emoji(local));
        // Emoji guild ter-cache tidak boleh dihapus lewat jalur lokal.
        let guild_emoji = cache.find_guild_emoji("100000000000000001", "500000000000000001");
        assert!(!cache.remove_emoji(guild_emoji));
        // Replace: pepe hilang, wave masuk; handle pepe mati.
        cache.replace_guild_emojis(
            "100000000000000001",
            &json!([{"id": "500000000000000002", "name": "wave", "animated": false}]),
        );
        assert!(cache.emoji(guild_emoji).is_none());
        assert_eq!(cache.guild_emoji_count("100000000000000001"), 1);
        assert_eq!(
            cache
                .find_guild_by_snowflake("100000000000000001")
                .map(|g| g.emoji_count),
            Some(1)
        );
        // Application emoji terpisah dari guild.
        let app = cache.upsert_application_emoji(
            "900000000000000001",
            &json!({"id": "500000000000000003", "name": "appemoji"}),
        );
        assert_eq!(
            cache.find_application_emoji("900000000000000001", "500000000000000003"),
            app
        );
        assert!(cache.remove_application_emoji("900000000000000001", "500000000000000003"));
        assert!(cache.emoji(app).is_none());
    }

    #[test]
    fn webhook_and_interaction() {
        let mut cache = Cache::new();
        cache.upsert_guild(&guild_create());
        let webhook = cache.upsert_webhook(&json!({
            "id": "800000000000000001", "type": 1,
            "guild_id": "100000000000000001", "channel_id": "300000000000000001",
            "name": "pengumuman", "avatar": null, "token": "rahasia",
            "application_id": null
        }));
        assert_ne!(webhook, INVALID_WEBHOOK_ID);
        let entity = cache.webhook(webhook).expect("webhook");
        assert_eq!(entity.name, "pengumuman");
        assert_eq!(entity.channel, cache.channel_handle("300000000000000001"));
        assert_eq!(cache.webhook_handle("800000000000000001"), webhook);
        assert!(cache.remove_webhook(webhook));

        let interaction = cache.add_interaction(&json!({
            "id": "810000000000000001", "application_id": "900000000000000001",
            "type": 2, "token": "token-interaction",
            "guild_id": "100000000000000001", "channel_id": "300000000000000001",
            "member": {"user": {"id": "200000000000000001", "username": "farhan",
                                "discriminator": "0"}},
            "data": {"id": "820000000000000001", "name": "admin", "type": 1,
                     "options": [{"name": "ban", "type": 1, "options": [
                         {"name": "user", "type": 6, "value": "200000000000000002"},
                         {"name": "alasan", "type": 3, "value": "spam", "focused": true}
                     ]}],
                     "resolved": {"users": {"200000000000000002":
                         {"id": "200000000000000002", "username": "botnya",
                          "discriminator": "0", "bot": true}}}}
        }));
        assert_ne!(interaction, INVALID_INTERACTION_ID);
        let entity = cache.interaction(interaction).expect("interaction");
        assert_eq!(entity.command_name(), Some("admin"));
        assert_eq!(entity.user, cache.user_handle("200000000000000001"));
        assert_eq!(entity.options.len(), 3);
        assert_eq!(entity.options[1].full_name, "ban/user");
        assert_eq!(entity.options[2].value, "spam");
        assert!(entity.options[2].focused);
        assert_eq!(entity.mentions.len(), 1);
        assert!(!entity.is_expired(Instant::now()));

        // Tanpa token ditolak.
        assert_eq!(
            cache.add_interaction(&json!({"id": "810000000000000002", "type": 1})),
            INVALID_INTERACTION_ID
        );
        assert!(cache.remove_interaction(interaction));
    }

    #[test]
    fn aux_caches_ban_invite_voice_presence() {
        let mut cache = Cache::new();
        cache.note_ban_added("100000000000000001", "200000000000000009", "spam");
        assert!(cache.is_user_banned("100000000000000001", "200000000000000009"));
        assert_eq!(
            cache.ban_reason("100000000000000001", "200000000000000009"),
            Some("spam")
        );
        cache.note_ban_removed("100000000000000001", "200000000000000009");
        assert_eq!(cache.cached_ban_count("100000000000000001"), 0);

        cache.note_invite_created(Invite {
            code: "abcXYZ".to_string(),
            guild_id: "100000000000000001".to_string(),
            uses: 3,
            ..Invite::default()
        });
        assert_eq!(cache.find_invite("abcXYZ").map(|i| i.uses), Some(3));
        cache.note_invite_deleted("abcXYZ");
        assert!(cache.find_invite("abcXYZ").is_none());

        cache.note_voice_server("100000000000000001", "us-east123.discord.media");
        assert_eq!(
            cache.voice_server_endpoint("100000000000000001"),
            Some("us-east123.discord.media")
        );
        cache.note_voice_state(
            "100000000000000001",
            "200000000000000001",
            VoiceState {
                channel_id: "300000000000000005".to_string(),
                flags: voice_state_flag::SELF_MUTE,
                ..VoiceState::default()
            },
        );
        assert_eq!(
            cache
                .voice_state("100000000000000001", "200000000000000001")
                .map(|s| s.flags),
            Some(voice_state_flag::SELF_MUTE)
        );
        cache.note_member_presence(
            "100000000000000001",
            "200000000000000001",
            MemberPresence {
                status: "online".to_string(),
                ..MemberPresence::default()
            },
        );
        assert_eq!(
            cache
                .member_presence("100000000000000001", "200000000000000001")
                .map(|p| p.status.as_str()),
            Some("online")
        );
    }

    #[test]
    fn prune_threads_and_sounds() {
        let mut cache = Cache::new();
        let guild = cache.upsert_guild(&guild_create());
        // Thread 300..003 ada; sync tanpa dia -> terprune.
        cache.prune_synced_threads(guild, &["300000000000000001".to_string()], &[]);
        assert_eq!(
            cache.channel_handle("300000000000000003"),
            INVALID_CHANNEL_ID
        );
        // Channel biasa tidak ikut terprune.
        assert_ne!(
            cache.channel_handle("300000000000000001"),
            INVALID_CHANNEL_ID
        );

        cache.replace_guild_sounds(
            "",
            &json!([{"id": "610000000000000001", "name": "airhorn", "volume": 0.5,
                     "emoji_name": "📯", "available": true}]),
        );
        assert_eq!(cache.guild_sound_count(""), 1);
        assert_eq!(
            cache.guild_sound_at("", 0).map(|s| s.name.as_str()),
            Some("airhorn")
        );
        assert!(cache.remove_guild_sound("", "610000000000000001"));
    }
}
