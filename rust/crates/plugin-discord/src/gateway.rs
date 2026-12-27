//! State machine gateway Discord v10 murni (Fase 8 P2, slice gateway).
//!
//! Tanpa socket/timer nyata: transport (slice berikutnya) memberi makan
//! frame teks/biner + kejadian close/timer ke [`Gateway`] dan menjalankan
//! [`GatewayAction`] yang keluar (kirim payload, jadwalkan heartbeat /
//! reconnect, tutup socket, dispatch event typed ke slice forwards).
//! Waktu (`now_ms`, monotonik) dan jitter (`f64` di `[0, 1]`) disuplai
//! pemanggil supaya mesin ini deterministik dan bisa diuji fixture JSON.
//!
//! Acuan perilaku: `WebSocket.cpp`/`Bot.cpp`/`main.cpp` plugin C++ Farhan
//! (samp-discord-connector-extended). Angka/aturan yang dicopy literal:
//! heartbeat interval default 41250 ms di-clamp `[1000, 120000]`, deadline
//! Hello 30 dtk dan READY/RESUMED 60 dtk, backoff reconnect full-jitter
//! `[1 dtk, min(2^count, 60) dtk]` yang hanya reset sesudah READY/RESUMED,
//! invalid-session non-resumable menunggu 1–5 dtk, close code fatal
//! 4004/4010–4014, 4007/4009 membuang sesi, payload kirim maks 4096 byte,
//! pesan masuk maks 16 MiB, `large_threshold` 100, intents default
//! [`Intents::ALL`] = 53608447, identify `compress: false` (kompresi
//! transport zlib-stream dipilih lewat parameter URL, bukan field itu).
//!
//! BELUM: inflate zlib-stream nyata. Tidak ada dependensi flate2/miniz/
//! zlib yang dideklarasikan di Cargo.toml workspace mana pun (dicek
//! 2026-12-27), dan slice ini tidak boleh mengedit Cargo.toml, jadi
//! inflate didelegasikan ke trait [`Inflater`]; integrator menambah
//! dependensi (mis. flate2) + impl-nya. Framing-nya (akumulasi chunk
//! sampai suffix flush `00 00 FF FF`, cap 16 MiB, konteks bersama per
//! koneksi) sudah lengkap di [`ZlibStreamDecoder`].

use serde_json::{json, Value};
use std::fmt;
use std::ops::{BitOr, BitOrAssign};

/// Versi gateway yang dipakai di query `?encoding=json&v=10`.
pub const GATEWAY_VERSION: u32 = 10;
/// Host gateway bawaan (Network.cpp: `gateway.discord.gg`).
pub const DEFAULT_GATEWAY_HOST: &str = "gateway.discord.gg";
/// `large_threshold` identify (WebSocket.hpp `LARGE_THRESHOLD_NUMBER`).
pub const LARGE_THRESHOLD: u32 = 100;
/// Batas payload kirim Discord; di atas ini koneksi ditutup 4002.
pub const MAX_SEND_PAYLOAD_BYTES: usize = 4096;
/// Batas pesan masuk (terkompresi maupun hasil inflate).
pub const MAX_READ_MESSAGE_BYTES: usize = 16 * 1024 * 1024;
/// Heartbeat interval bawaan bila Hello tidak membawa nilai valid.
pub const DEFAULT_HEARTBEAT_INTERVAL_MS: u64 = 41_250;
/// Deadline menunggu Hello sesudah socket terbuka.
pub const HELLO_DEADLINE_MS: u64 = 30_000;
/// Deadline menunggu READY/RESUMED sesudah Hello.
pub const READY_DEADLINE_MS: u64 = 60_000;

// ---------------------------------------------------------------- opcode

/// Opcode gateway v10 yang dipakai plugin ini (kirim + terima).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u64)]
pub enum Opcode {
    Dispatch = 0,
    Heartbeat = 1,
    Identify = 2,
    PresenceUpdate = 3,
    VoiceStateUpdate = 4,
    Resume = 6,
    Reconnect = 7,
    RequestGuildMembers = 8,
    InvalidSession = 9,
    Hello = 10,
    HeartbeatAck = 11,
    RequestSoundboardSounds = 31,
    RequestChannelInfo = 43,
}

impl Opcode {
    pub fn as_u64(self) -> u64 {
        self as u64
    }

    pub fn from_u64(value: u64) -> Option<Self> {
        Some(match value {
            0 => Self::Dispatch,
            1 => Self::Heartbeat,
            2 => Self::Identify,
            3 => Self::PresenceUpdate,
            4 => Self::VoiceStateUpdate,
            6 => Self::Resume,
            7 => Self::Reconnect,
            8 => Self::RequestGuildMembers,
            9 => Self::InvalidSession,
            10 => Self::Hello,
            11 => Self::HeartbeatAck,
            31 => Self::RequestSoundboardSounds,
            43 => Self::RequestChannelInfo,
            _ => return None,
        })
    }

    /// Payload kontrol (identify/resume/heartbeat) melompati antrean dan
    /// bebas token-bucket di transport; sisanya payload normal/presence.
    pub fn is_control(self) -> bool {
        matches!(self, Self::Heartbeat | Self::Identify | Self::Resume)
    }
}

// ---------------------------------------------------------------- intents

/// Bitmask gateway intents. Nilai bit persis `discord_intents` di
/// main.cpp plugin C++ (ledger API-COVERAGE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Intents(pub u32);

impl Intents {
    pub const GUILDS: Self = Self(1 << 0);
    pub const GUILD_MEMBERS: Self = Self(1 << 1); // privileged
    pub const GUILD_MODERATION: Self = Self(1 << 2);
    pub const GUILD_EXPRESSIONS: Self = Self(1 << 3);
    pub const GUILD_INTEGRATIONS: Self = Self(1 << 4);
    pub const GUILD_WEBHOOKS: Self = Self(1 << 5);
    pub const GUILD_INVITES: Self = Self(1 << 6);
    pub const GUILD_VOICE_STATES: Self = Self(1 << 7);
    pub const GUILD_PRESENCES: Self = Self(1 << 8); // privileged
    pub const GUILD_MESSAGES: Self = Self(1 << 9);
    pub const GUILD_MESSAGE_REACTIONS: Self = Self(1 << 10);
    pub const GUILD_MESSAGE_TYPING: Self = Self(1 << 11);
    pub const DIRECT_MESSAGES: Self = Self(1 << 12);
    pub const DIRECT_MESSAGE_REACTIONS: Self = Self(1 << 13);
    pub const DIRECT_MESSAGE_TYPING: Self = Self(1 << 14);
    pub const MESSAGE_CONTENT: Self = Self(1 << 15); // privileged
    pub const GUILD_SCHEDULED_EVENTS: Self = Self(1 << 16);
    pub const AUTO_MODERATION_CONFIGURATION: Self = Self(1 << 20);
    pub const AUTO_MODERATION_EXECUTION: Self = Self(1 << 21);
    pub const GUILD_MESSAGE_POLLS: Self = Self(1 << 24);
    pub const DIRECT_MESSAGE_POLLS: Self = Self(1 << 25);

    /// Semua intent yang dikenal ledger: 53608447 (default plugin C++).
    pub const ALL: Self = Self(
        Self::GUILDS.0
            | Self::GUILD_MEMBERS.0
            | Self::GUILD_MODERATION.0
            | Self::GUILD_EXPRESSIONS.0
            | Self::GUILD_INTEGRATIONS.0
            | Self::GUILD_WEBHOOKS.0
            | Self::GUILD_INVITES.0
            | Self::GUILD_VOICE_STATES.0
            | Self::GUILD_PRESENCES.0
            | Self::GUILD_MESSAGES.0
            | Self::GUILD_MESSAGE_REACTIONS.0
            | Self::GUILD_MESSAGE_TYPING.0
            | Self::DIRECT_MESSAGES.0
            | Self::DIRECT_MESSAGE_REACTIONS.0
            | Self::DIRECT_MESSAGE_TYPING.0
            | Self::MESSAGE_CONTENT.0
            | Self::GUILD_SCHEDULED_EVENTS.0
            | Self::AUTO_MODERATION_CONFIGURATION.0
            | Self::AUTO_MODERATION_EXECUTION.0
            | Self::GUILD_MESSAGE_POLLS.0
            | Self::DIRECT_MESSAGE_POLLS.0,
    );

    /// Intent privileged (harus diaktifkan di developer portal; tanpa
    /// itu Discord menutup koneksi dengan 4014).
    pub const PRIVILEGED: Self =
        Self(Self::GUILD_MEMBERS.0 | Self::GUILD_PRESENCES.0 | Self::MESSAGE_CONTENT.0);

    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitOr for Intents {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for Intents {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

// ---------------------------------------------------------------- presence

/// Status presence yang dikenal Discord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PresenceStatus {
    Online,
    Idle,
    DoNotDisturb,
    Invisible,
    Offline,
}

impl PresenceStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Idle => "idle",
            Self::DoNotDisturb => "dnd",
            Self::Invisible => "invisible",
            Self::Offline => "offline",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "online" => Self::Online,
            "idle" => Self::Idle,
            "dnd" => Self::DoNotDisturb,
            "invisible" => Self::Invisible,
            "offline" => Self::Offline,
            _ => return None,
        })
    }
}

/// Objek presence (`d` opcode 3, juga `presence` di identify).
/// `activities` array JSON mentah: bentuk activity kaya dibangun slice
/// Bot/natives (acuan `BuildActivityJson` Bot.cpp), di sini cukup
/// diteruskan apa adanya seperti `UpdatePresence` C++.
#[derive(Debug, Clone, PartialEq)]
pub struct Presence {
    pub since: Option<i64>,
    pub activities: Value,
    pub status: PresenceStatus,
    pub afk: bool,
}

impl Default for Presence {
    /// Presence bawaan identify: online, tanpa activity.
    fn default() -> Self {
        Self {
            since: None,
            activities: json!([]),
            status: PresenceStatus::Online,
            afk: false,
        }
    }
}

impl Presence {
    pub fn new(status: PresenceStatus, activities: Value) -> Self {
        Self {
            activities: if activities.is_array() {
                activities
            } else {
                json!([])
            },
            status,
            ..Self::default()
        }
    }

    /// Bentuk sederhana `UpdateStatus` C++: satu activity type 0
    /// (playing) bernama `activity_name`, atau tanpa activity bila kosong.
    pub fn with_activity(status: PresenceStatus, activity_name: &str) -> Self {
        let activities = if activity_name.is_empty() {
            json!([])
        } else {
            json!([{ "name": activity_name, "type": 0 }])
        };
        Self::new(status, activities)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "since": self.since,
            "activities": self.activities,
            "status": self.status.as_str(),
            "afk": self.afk,
        })
    }
}

// ---------------------------------------------------------------- error

/// Penolakan lokal payload keluar (tidak ada yang dikirim), padanan
/// `return false` + log di WebSocket.cpp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayError {
    /// Payload normal hanya boleh dikirim saat state Ready (C++ membuang
    /// diam-diam di antrean tulis; di sini eksplisit supaya slice
    /// natives bisa memutuskan sendiri).
    NotReady,
    InvalidSnowflake {
        field: &'static str,
        value: String,
    },
    InvalidArgument(String),
    PayloadTooLarge {
        bytes: usize,
    },
    /// Frame zlib-stream melebihi cap / inflate gagal: koneksi harus
    /// diputus dan reconnect (acuan C++ `TerminateConnection`).
    Inflate(String),
}

impl fmt::Display for GatewayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotReady => write!(f, "gateway not Ready"),
            Self::InvalidSnowflake { field, value } => {
                write!(f, "invalid snowflake for {field}: {value:?}")
            }
            Self::InvalidArgument(msg) => write!(f, "{msg}"),
            Self::PayloadTooLarge { bytes } => {
                write!(
                    f,
                    "gateway payload is {bytes} bytes (limit {MAX_SEND_PAYLOAD_BYTES})"
                )
            }
            Self::Inflate(msg) => write!(f, "zlib-stream inflate failed: {msg}"),
        }
    }
}

impl std::error::Error for GatewayError {}

/// Snowflake valid: digit saja, maks 20 char, tidak overflow u64,
/// bukan nol (persis `utils::IsValidSnowflake`).
pub fn is_valid_snowflake(text: &str) -> bool {
    parse_snowflake(text).is_some_and(|value| value != 0)
}

pub fn parse_snowflake(text: &str) -> Option<u64> {
    if text.is_empty() || text.len() > 20 {
        return None;
    }
    let mut value: u64 = 0;
    for byte in text.bytes() {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(u64::from(byte - b'0'))?;
    }
    Some(value)
}

fn require_snowflake(field: &'static str, value: &str) -> Result<(), GatewayError> {
    if is_valid_snowflake(value) {
        Ok(())
    } else {
        Err(GatewayError::InvalidSnowflake {
            field,
            value: value.to_owned(),
        })
    }
}

// ---------------------------------------------------------------- events

/// Event dispatch (opcode 0) ter-typed untuk slice forwards. 79 varian
/// persis `events_map` WebSocket.cpp (ledger dispatch); nama di luar itu
/// masuk [`GatewayEvent::Unknown`] supaya hook raw
/// (`DCC_OnRawGatewayEvent`) tetap menerima event Discord masa depan
/// sebelum plugin mengenalnya — sama seperti C++.
///
/// Catatan: enum `WebSocket::Event` C++ punya 3 nama ekstra yang TIDAK
/// ada di events_map sehingga tidak pernah ter-dispatch typed:
/// `PRESENCES_REPLACE` (event user-client), `STAGE_INSTANCE_REMOVE`
/// (tidak ada di Discord; yang ada `STAGE_INSTANCE_DELETE`), dan
/// `MESSAGE_CONTENT` (itu intent, bukan event). Ketiganya sengaja tidak
/// jadi varian di sini; bila Discord benar-benar mengirimnya, ia masuk
/// `Unknown` dan tetap sampai ke hook raw.
#[derive(Debug, Clone, PartialEq)]
pub enum GatewayEvent {
    Unknown { name: String, data: Value },
    Ready { data: Value },
    Resumed { data: Value },
    GuildCreate { data: Value },
    GuildUpdate { data: Value },
    GuildDelete { data: Value },
    GuildRoleCreate { data: Value },
    GuildRoleUpdate { data: Value },
    GuildRoleDelete { data: Value },
    ChannelCreate { data: Value },
    ChannelUpdate { data: Value },
    ChannelDelete { data: Value },
    ChannelPinsUpdate { data: Value },
    ThreadCreate { data: Value },
    ThreadUpdate { data: Value },
    ThreadDelete { data: Value },
    ThreadListSync { data: Value },
    ThreadMemberUpdate { data: Value },
    ThreadMembersUpdate { data: Value },
    StageInstanceCreate { data: Value },
    StageInstanceUpdate { data: Value },
    StageInstanceDelete { data: Value },
    GuildMemberAdd { data: Value },
    GuildMemberUpdate { data: Value },
    GuildMemberRemove { data: Value },
    GuildAuditLogEntryCreate { data: Value },
    GuildBanAdd { data: Value },
    GuildBanRemove { data: Value },
    GuildEmojisUpdate { data: Value },
    GuildStickersUpdate { data: Value },
    GuildIntegrationsUpdate { data: Value },
    GuildMembersChunk { data: Value },
    IntegrationCreate { data: Value },
    IntegrationUpdate { data: Value },
    IntegrationDelete { data: Value },
    WebhooksUpdate { data: Value },
    InviteCreate { data: Value },
    InviteDelete { data: Value },
    VoiceStateUpdate { data: Value },
    PresenceUpdate { data: Value },
    MessageCreate { data: Value },
    MessageUpdate { data: Value },
    MessageDelete { data: Value },
    MessageDeleteBulk { data: Value },
    MessageReactionAdd { data: Value },
    MessageReactionRemove { data: Value },
    MessageReactionRemoveAll { data: Value },
    MessageReactionRemoveEmoji { data: Value },
    TypingStart { data: Value },
    GuildScheduledEventCreate { data: Value },
    GuildScheduledEventUpdate { data: Value },
    GuildScheduledEventDelete { data: Value },
    GuildScheduledEventUserAdd { data: Value },
    GuildScheduledEventUserRemove { data: Value },
    AutoModerationRuleCreate { data: Value },
    AutoModerationRuleUpdate { data: Value },
    AutoModerationRuleDelete { data: Value },
    AutoModerationActionExecution { data: Value },
    InteractionCreate { data: Value },
    UserUpdate { data: Value },
    VoiceServerUpdate { data: Value },
    RateLimited { data: Value },
    ApplicationCommandPermissionsUpdate { data: Value },
    ChannelInfo { data: Value },
    EntitlementCreate { data: Value },
    EntitlementUpdate { data: Value },
    EntitlementDelete { data: Value },
    GuildSoundboardSoundCreate { data: Value },
    GuildSoundboardSoundUpdate { data: Value },
    GuildSoundboardSoundDelete { data: Value },
    GuildSoundboardSoundsUpdate { data: Value },
    SoundboardSounds { data: Value },
    MessagePollVoteAdd { data: Value },
    MessagePollVoteRemove { data: Value },
    SubscriptionCreate { data: Value },
    SubscriptionUpdate { data: Value },
    SubscriptionDelete { data: Value },
    VoiceChannelEffectSend { data: Value },
    VoiceChannelStatusUpdate { data: Value },
    VoiceChannelStartTimeUpdate { data: Value },
}

macro_rules! gateway_events {
    ($(($variant:ident, $name:literal)),+ $(,)?) => {
        impl GatewayEvent {
            /// Semua nama dispatch yang dikenal, urutan events_map C++.
            pub const ALL_NAMES: &'static [&'static str] = &[$($name),+];

            /// Terjemahkan pasangan (`t`, `d`) dispatch jadi event typed.
            pub fn from_dispatch(name: &str, data: Value) -> Self {
                match name {
                    $($name => Self::$variant { data },)+
                    _ => Self::Unknown { name: name.to_owned(), data },
                }
            }

            /// Nama wire (`t`) event ini.
            pub fn name(&self) -> &str {
                match self {
                    Self::Unknown { name, .. } => name,
                    $(Self::$variant { .. } => $name,)+
                }
            }

            /// Payload `d` apa adanya (objek kosong bila dispatch tanpa `d`).
            pub fn data(&self) -> &Value {
                match self {
                    Self::Unknown { data, .. } => data,
                    $(Self::$variant { data } => data,)+
                }
            }

            pub fn into_data(self) -> Value {
                match self {
                    Self::Unknown { data, .. } => data,
                    $(Self::$variant { data } => data,)+
                }
            }

            pub fn is_unknown(&self) -> bool {
                matches!(self, Self::Unknown { .. })
            }
        }
    };
}

gateway_events!(
    (Ready, "READY"),
    (Resumed, "RESUMED"),
    (GuildCreate, "GUILD_CREATE"),
    (GuildUpdate, "GUILD_UPDATE"),
    (GuildDelete, "GUILD_DELETE"),
    (GuildRoleCreate, "GUILD_ROLE_CREATE"),
    (GuildRoleUpdate, "GUILD_ROLE_UPDATE"),
    (GuildRoleDelete, "GUILD_ROLE_DELETE"),
    (ChannelCreate, "CHANNEL_CREATE"),
    (ChannelUpdate, "CHANNEL_UPDATE"),
    (ChannelDelete, "CHANNEL_DELETE"),
    (ChannelPinsUpdate, "CHANNEL_PINS_UPDATE"),
    (ThreadCreate, "THREAD_CREATE"),
    (ThreadUpdate, "THREAD_UPDATE"),
    (ThreadDelete, "THREAD_DELETE"),
    (ThreadListSync, "THREAD_LIST_SYNC"),
    (ThreadMemberUpdate, "THREAD_MEMBER_UPDATE"),
    (ThreadMembersUpdate, "THREAD_MEMBERS_UPDATE"),
    (StageInstanceCreate, "STAGE_INSTANCE_CREATE"),
    (StageInstanceUpdate, "STAGE_INSTANCE_UPDATE"),
    (StageInstanceDelete, "STAGE_INSTANCE_DELETE"),
    (GuildMemberAdd, "GUILD_MEMBER_ADD"),
    (GuildMemberUpdate, "GUILD_MEMBER_UPDATE"),
    (GuildMemberRemove, "GUILD_MEMBER_REMOVE"),
    (GuildAuditLogEntryCreate, "GUILD_AUDIT_LOG_ENTRY_CREATE"),
    (GuildBanAdd, "GUILD_BAN_ADD"),
    (GuildBanRemove, "GUILD_BAN_REMOVE"),
    (GuildEmojisUpdate, "GUILD_EMOJIS_UPDATE"),
    (GuildStickersUpdate, "GUILD_STICKERS_UPDATE"),
    (GuildIntegrationsUpdate, "GUILD_INTEGRATIONS_UPDATE"),
    (GuildMembersChunk, "GUILD_MEMBERS_CHUNK"),
    (IntegrationCreate, "INTEGRATION_CREATE"),
    (IntegrationUpdate, "INTEGRATION_UPDATE"),
    (IntegrationDelete, "INTEGRATION_DELETE"),
    (WebhooksUpdate, "WEBHOOKS_UPDATE"),
    (InviteCreate, "INVITE_CREATE"),
    (InviteDelete, "INVITE_DELETE"),
    (VoiceStateUpdate, "VOICE_STATE_UPDATE"),
    (PresenceUpdate, "PRESENCE_UPDATE"),
    (MessageCreate, "MESSAGE_CREATE"),
    (MessageUpdate, "MESSAGE_UPDATE"),
    (MessageDelete, "MESSAGE_DELETE"),
    (MessageDeleteBulk, "MESSAGE_DELETE_BULK"),
    (MessageReactionAdd, "MESSAGE_REACTION_ADD"),
    (MessageReactionRemove, "MESSAGE_REACTION_REMOVE"),
    (MessageReactionRemoveAll, "MESSAGE_REACTION_REMOVE_ALL"),
    (MessageReactionRemoveEmoji, "MESSAGE_REACTION_REMOVE_EMOJI"),
    (TypingStart, "TYPING_START"),
    (GuildScheduledEventCreate, "GUILD_SCHEDULED_EVENT_CREATE"),
    (GuildScheduledEventUpdate, "GUILD_SCHEDULED_EVENT_UPDATE"),
    (GuildScheduledEventDelete, "GUILD_SCHEDULED_EVENT_DELETE"),
    (GuildScheduledEventUserAdd, "GUILD_SCHEDULED_EVENT_USER_ADD"),
    (
        GuildScheduledEventUserRemove,
        "GUILD_SCHEDULED_EVENT_USER_REMOVE"
    ),
    (AutoModerationRuleCreate, "AUTO_MODERATION_RULE_CREATE"),
    (AutoModerationRuleUpdate, "AUTO_MODERATION_RULE_UPDATE"),
    (AutoModerationRuleDelete, "AUTO_MODERATION_RULE_DELETE"),
    (
        AutoModerationActionExecution,
        "AUTO_MODERATION_ACTION_EXECUTION"
    ),
    (InteractionCreate, "INTERACTION_CREATE"),
    (UserUpdate, "USER_UPDATE"),
    (VoiceServerUpdate, "VOICE_SERVER_UPDATE"),
    (RateLimited, "RATE_LIMITED"),
    (
        ApplicationCommandPermissionsUpdate,
        "APPLICATION_COMMAND_PERMISSIONS_UPDATE"
    ),
    (ChannelInfo, "CHANNEL_INFO"),
    (EntitlementCreate, "ENTITLEMENT_CREATE"),
    (EntitlementUpdate, "ENTITLEMENT_UPDATE"),
    (EntitlementDelete, "ENTITLEMENT_DELETE"),
    (GuildSoundboardSoundCreate, "GUILD_SOUNDBOARD_SOUND_CREATE"),
    (GuildSoundboardSoundUpdate, "GUILD_SOUNDBOARD_SOUND_UPDATE"),
    (GuildSoundboardSoundDelete, "GUILD_SOUNDBOARD_SOUND_DELETE"),
    (
        GuildSoundboardSoundsUpdate,
        "GUILD_SOUNDBOARD_SOUNDS_UPDATE"
    ),
    (SoundboardSounds, "SOUNDBOARD_SOUNDS"),
    (MessagePollVoteAdd, "MESSAGE_POLL_VOTE_ADD"),
    (MessagePollVoteRemove, "MESSAGE_POLL_VOTE_REMOVE"),
    (SubscriptionCreate, "SUBSCRIPTION_CREATE"),
    (SubscriptionUpdate, "SUBSCRIPTION_UPDATE"),
    (SubscriptionDelete, "SUBSCRIPTION_DELETE"),
    (VoiceChannelEffectSend, "VOICE_CHANNEL_EFFECT_SEND"),
    (VoiceChannelStatusUpdate, "VOICE_CHANNEL_STATUS_UPDATE"),
    (
        VoiceChannelStartTimeUpdate,
        "VOICE_CHANNEL_START_TIME_UPDATE"
    ),
);

/// Field READY yang dibutuhkan state machine + slice forwards.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReadyInfo {
    pub session_id: Option<String>,
    pub resume_gateway_url: Option<String>,
    /// `user.id` bot sendiri.
    pub user_id: Option<String>,
    /// Id guild dari array `guilds` (unavailable guild stubs).
    pub guild_ids: Vec<String>,
}

impl ReadyInfo {
    pub fn from_data(data: &Value) -> Self {
        let text = |key: &str| {
            data.get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        Self {
            session_id: text("session_id"),
            resume_gateway_url: text("resume_gateway_url"),
            user_id: data
                .get("user")
                .and_then(|user| user.get("id"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            guild_ids: data
                .get("guilds")
                .and_then(Value::as_array)
                .map(|guilds| {
                    guilds
                        .iter()
                        .filter_map(|guild| guild.get("id").and_then(Value::as_str))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

// ---------------------------------------------------------------- config

/// Konfigurasi identify/koneksi. Token tidak pernah di-log di modul ini.
#[derive(Debug, Clone, PartialEq)]
pub struct GatewayConfig {
    pub token: String,
    pub intents: Intents,
    /// `(shard_id, shard_count)`, bawaan `(0, 1)` = tanpa sharding.
    pub shard: (u32, u32),
    pub large_threshold: u32,
    /// Transport compression zlib-stream (parameter URL
    /// `&compress=zlib-stream`); opt-in seperti
    /// `discord_gateway_compress` di server.cfg C++.
    pub compress: bool,
    /// Host gateway atau URL `wss://...` penuh (dari `/gateway/bot`).
    pub gateway_url: String,
    pub properties_os: String,
    pub properties_browser: String,
    pub properties_device: String,
}

impl GatewayConfig {
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            intents: Intents::ALL,
            shard: (0, 1),
            large_threshold: LARGE_THRESHOLD,
            compress: false,
            gateway_url: DEFAULT_GATEWAY_HOST.to_owned(),
            properties_os: if cfg!(windows) { "Windows" } else { "Linux" }.to_owned(),
            properties_browser: "samp-discord-api".to_owned(),
            properties_device: "samp-discord-api".to_owned(),
        }
    }
}

/// Tujuan koneksi WebSocket hasil parse URL gateway/resume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayTarget {
    pub host: String,
    pub port: u16,
    /// Path + query, selalu memuat `encoding=json&v=10` (dan
    /// `compress=zlib-stream` bila aktif).
    pub path: String,
}

impl GatewayTarget {
    pub fn url(&self) -> String {
        format!("wss://{}:{}{}", self.host, self.port, self.path)
    }
}

/// Parse `wss://host[:port][/path]` (resume_gateway_url READY). `None`
/// bila malformed — pemanggil jatuh ke gateway bawaan, seperti
/// `ParseGatewayUrl` C++. Path tanpa query ditambah
/// `?encoding=json&v=10`.
pub fn parse_gateway_url(url: &str) -> Option<GatewayTarget> {
    let rest = match url.find("://") {
        Some(idx) => &url[idx + 3..],
        None => url,
    };
    let (authority, raw_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.contains([' ', '\t', '@']) {
        return None;
    }
    let (host, port) = match authority.rfind(':') {
        Some(idx) => {
            let port_part = &authority[idx + 1..];
            if port_part.is_empty() || !port_part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            (&authority[..idx], port_part.parse::<u16>().ok()?)
        }
        None => (authority, 443),
    };
    if host.is_empty() {
        return None;
    }
    let mut path = if raw_path.is_empty() {
        "/".to_owned()
    } else {
        raw_path.to_owned()
    };
    if !path.contains('?') {
        path.push_str("?encoding=json&v=10");
    }
    Some(GatewayTarget {
        host: host.to_owned(),
        port,
        path,
    })
}

// ---------------------------------------------------------------- state

/// State koneksi, persis `WebSocket::State` C++.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GatewayState {
    Disconnected,
    /// Resolve/TCP/TLS/WS handshake berjalan di transport.
    Connecting,
    /// Socket terbuka, menunggu Hello (opcode 10).
    AwaitingHello,
    /// Identify terkirim, menunggu READY.
    Identifying,
    /// Resume terkirim, menunggu RESUMED.
    Resuming,
    Ready,
    WaitingReconnect,
    Stopped,
}

impl GatewayState {
    /// State dengan socket terbuka yang mengharapkan payload gateway.
    pub fn is_open(self) -> bool {
        matches!(
            self,
            Self::AwaitingHello | Self::Identifying | Self::Resuming | Self::Ready
        )
    }
}

/// Kelas antrean tulis transport: kontrol melompati antrean + bebas
/// token-bucket, presence hanya nilai terakhir yang berarti (diganti
/// bila masih antre), normal kena token-bucket 120/60 dtk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WriteKind {
    Control,
    Normal,
    Presence,
}

/// Perintah ke transport/slice lain hasil satu langkah state machine.
#[derive(Debug, Clone, PartialEq)]
pub enum GatewayAction {
    /// Buka koneksi WebSocket ke target ini (TLS SNI = `host`).
    Connect { target: GatewayTarget },
    /// Kirim satu frame teks JSON.
    Send { kind: WriteKind, payload: String },
    /// Jadwalkan timer heartbeat sekali jalan sesudah `delay_ms`;
    /// saat jatuh tempo panggil [`Gateway::on_heartbeat_timer`].
    ScheduleHeartbeat { delay_ms: u64 },
    /// Jadwalkan reconnect sesudah `delay_ms`; saat jatuh tempo panggil
    /// [`Gateway::on_reconnect_timer`] (atau [`Gateway::tick`]).
    ScheduleReconnect { delay_ms: u64 },
    /// Tutup socket dengan close code ini (`0` = hard close tanpa
    /// close frame, mis. write sedang berjalan di transport).
    Close { code: u16 },
    /// Buang konteks inflater zlib-stream: konteks bersama tidak boleh
    /// bocor antar koneksi.
    ResetInflater,
    /// Event dispatch typed; slice forwards menjalankan forward typed
    /// dulu, baru hook raw dari `event.name()`/`event.data()` (urutan
    /// C++), termasuk untuk `Unknown`.
    Dispatch(GatewayEvent),
    /// Payload diabaikan / kondisi tak fatal yang di C++ hanya di-log.
    Warning(String),
}

fn clamp_jitter(jitter: f64) -> f64 {
    if jitter.is_nan() {
        0.0
    } else {
        jitter.clamp(0.0, 1.0)
    }
}

/// Delay backoff reconnect untuk percobaan ke-`reconnect_count`
/// (sudah termasuk increment): full jitter seragam di
/// `[1000, min(2^count, 60) * 1000]` ms, persis `ScheduleReconnect` C++.
pub fn backoff_delay_ms(reconnect_count: u32, jitter: f64) -> u64 {
    let cap_seconds = (1u64 << reconnect_count.min(6)).min(60);
    let cap_ms = cap_seconds * 1000;
    1000 + ((cap_ms - 1000) as f64 * clamp_jitter(jitter)) as u64
}

/// Close code yang tidak boleh reconnect (token/intents/shard salah):
/// 4004 auth failed, 4010 invalid shard, 4011 sharding required,
/// 4012 invalid API version, 4013 invalid intents, 4014 disallowed
/// intents.
pub fn is_fatal_close_code(code: u16) -> bool {
    matches!(code, 4004 | 4010 | 4011 | 4012 | 4013 | 4014)
}

/// Close code yang membuang sesi (identify baru): 4007 invalid
/// sequence, 4009 session timed out.
pub fn is_session_clearing_close_code(code: u16) -> bool {
    matches!(code, 4007 | 4009)
}

// ---------------------------------------------------------------- zlib

/// Inflate zlib-stream dengan konteks bersama per koneksi.
///
/// BELUM ada impl di crate ini (tidak ada dependensi flate2/miniz di
/// workspace; lihat catatan modul). Integrator mengimplementasikan ini
/// di atas `flate2::Decompress` (header zlib, flush sync, tanpa reset
/// antar pesan) atau zlib C `inflate` seperti C++.
pub trait Inflater {
    /// Inflate satu pesan utuh (sudah diakhiri suffix flush) ke `out`,
    /// menambah di belakang isi yang ada. Harus berhenti dan error bila
    /// hasil melebihi `cap` byte. Konteks TIDAK direset antar pesan.
    fn inflate(&mut self, chunk: &[u8], out: &mut Vec<u8>, cap: usize) -> Result<(), String>;
    /// Buang konteks bersama (koneksi baru).
    fn reset(&mut self);
}

/// Framing zlib-stream: chunk biner diakumulasi sampai berakhiran
/// suffix flush `00 00 FF FF`, baru di-inflate sebagai satu pesan.
#[derive(Debug, Default)]
pub struct ZlibStreamDecoder {
    buffer: Vec<u8>,
}

impl ZlibStreamDecoder {
    pub const FLUSH_SUFFIX: [u8; 4] = [0x00, 0x00, 0xFF, 0xFF];

    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.buffer.clear();
    }

    pub fn buffered_len(&self) -> usize {
        self.buffer.len()
    }

    /// Beri makan satu frame biner. `Ok(None)` = pesan belum utuh,
    /// tunggu frame berikutnya. `Err` = cap terlampaui / inflate gagal;
    /// pemanggil memutus koneksi dan reconnect.
    pub fn push(
        &mut self,
        chunk: &[u8],
        inflater: &mut dyn Inflater,
    ) -> Result<Option<Vec<u8>>, GatewayError> {
        self.buffer.extend_from_slice(chunk);
        if self.buffer.len() > MAX_READ_MESSAGE_BYTES {
            self.buffer.clear();
            return Err(GatewayError::Inflate(format!(
                "compressed buffer exceeded {MAX_READ_MESSAGE_BYTES} bytes"
            )));
        }
        if self.buffer.len() < 4 || !self.buffer.ends_with(&Self::FLUSH_SUFFIX) {
            return Ok(None);
        }
        let compressed = std::mem::take(&mut self.buffer);
        let mut inflated = Vec::new();
        inflater
            .inflate(&compressed, &mut inflated, MAX_READ_MESSAGE_BYTES)
            .map_err(GatewayError::Inflate)?;
        if inflated.len() > MAX_READ_MESSAGE_BYTES {
            return Err(GatewayError::Inflate(format!(
                "inflated message exceeded {MAX_READ_MESSAGE_BYTES} bytes"
            )));
        }
        Ok(Some(inflated))
    }
}

// ---------------------------------------------------------------- gateway

/// State machine satu koneksi gateway (satu shard per proses, seperti
/// C++). Semua metode menerima `now_ms` monotonik dan `jitter` di
/// `[0, 1]` dari RNG pemanggil; tidak ada jam/RNG/socket di dalam.
#[derive(Debug)]
pub struct Gateway {
    config: GatewayConfig,
    state: GatewayState,
    fatal_stop: bool,
    session_id: Option<String>,
    resume_gateway_url: Option<String>,
    /// Sequence dispatch terakhir; `None` = belum ada (heartbeat
    /// mengirim `"d": null`, bukan 0).
    sequence: Option<u64>,
    heartbeat_interval_ms: u64,
    hello_received: bool,
    awaiting_ack: bool,
    /// Batas Hello/READY; `None` = tidak ada deadline berjalan.
    deadline_ms: Option<u64>,
    reconnect_count: u32,
    reconnect_at_ms: Option<u64>,
    /// Presence terakhir (objek `d` opcode 3): di-replay sesudah
    /// READY/RESUMED dan jadi presence awal identify.
    last_presence: Option<Value>,
    zlib: ZlibStreamDecoder,
}

impl Gateway {
    pub fn new(config: GatewayConfig) -> Self {
        Self {
            config,
            state: GatewayState::Disconnected,
            fatal_stop: false,
            session_id: None,
            resume_gateway_url: None,
            sequence: None,
            heartbeat_interval_ms: DEFAULT_HEARTBEAT_INTERVAL_MS,
            hello_received: false,
            awaiting_ack: false,
            deadline_ms: None,
            reconnect_count: 0,
            reconnect_at_ms: None,
            last_presence: None,
            zlib: ZlibStreamDecoder::new(),
        }
    }

    pub fn config(&self) -> &GatewayConfig {
        &self.config
    }

    pub fn state(&self) -> GatewayState {
        self.state
    }

    pub fn is_ready(&self) -> bool {
        self.state == GatewayState::Ready
    }

    /// True sesudah close code fatal; tidak reconnect sampai
    /// [`Gateway::clear_fatal_stop`] (padanan restart proses di C++).
    pub fn fatal_stop(&self) -> bool {
        self.fatal_stop
    }

    pub fn clear_fatal_stop(&mut self) {
        self.fatal_stop = false;
        if self.state == GatewayState::Stopped {
            self.state = GatewayState::Disconnected;
        }
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn resume_gateway_url(&self) -> Option<&str> {
        self.resume_gateway_url.as_deref()
    }

    pub fn sequence(&self) -> Option<u64> {
        self.sequence
    }

    pub fn heartbeat_interval_ms(&self) -> u64 {
        self.heartbeat_interval_ms
    }

    pub fn awaiting_ack(&self) -> bool {
        self.awaiting_ack
    }

    pub fn reconnect_count(&self) -> u32 {
        self.reconnect_count
    }

    /// Resume hanya bila ada session_id DAN sequence (C++ `CanResume`).
    pub fn can_resume(&self) -> bool {
        self.session_id.as_deref().is_some_and(|s| !s.is_empty()) && self.sequence.is_some()
    }

    /// Target koneksi berikutnya: resume_gateway_url bila bisa resume
    /// dan parse-nya valid, selain itu gateway dari konfigurasi.
    pub fn connect_target(&self) -> GatewayTarget {
        let mut target = None;
        if self.can_resume() {
            if let Some(url) = &self.resume_gateway_url {
                target = parse_gateway_url(url);
            }
        }
        let mut target = target.unwrap_or_else(|| {
            if self.config.gateway_url.contains("://") {
                parse_gateway_url(&self.config.gateway_url).unwrap_or(GatewayTarget {
                    host: DEFAULT_GATEWAY_HOST.to_owned(),
                    port: 443,
                    path: "/?encoding=json&v=10".to_owned(),
                })
            } else {
                GatewayTarget {
                    host: self.config.gateway_url.clone(),
                    port: 443,
                    path: "/?encoding=json&v=10".to_owned(),
                }
            }
        });
        if self.config.compress && !target.path.contains("compress=") {
            target.path.push_str("&compress=zlib-stream");
        }
        target
    }

    // ------------------------------------------------------------ lifecycle

    /// Mulai (re)koneksi: transport membuka socket ke target.
    /// Backoff counter sengaja TIDAK direset di sini; hanya
    /// READY/RESUMED yang membuktikan sesi bekerja.
    pub fn begin_connect(&mut self) -> Vec<GatewayAction> {
        if self.fatal_stop || self.state == GatewayState::Stopped {
            return vec![GatewayAction::Warning(
                "gateway fatal-stopped; not connecting".to_owned(),
            )];
        }
        self.state = GatewayState::Connecting;
        self.reconnect_at_ms = None;
        vec![GatewayAction::Connect {
            target: self.connect_target(),
        }]
    }

    /// Socket WebSocket terbuka: tunggu Hello (deadline 30 dtk).
    /// Identify/resume hanya dikirim sesudah Hello.
    pub fn on_socket_open(&mut self, now_ms: u64) -> Vec<GatewayAction> {
        self.state = GatewayState::AwaitingHello;
        self.hello_received = false;
        self.awaiting_ack = false;
        self.deadline_ms = Some(now_ms.saturating_add(HELLO_DEADLINE_MS));
        self.zlib.reset();
        vec![GatewayAction::ResetInflater]
    }

    /// Timer reconnect jatuh tempo.
    pub fn on_reconnect_timer(&mut self) -> Vec<GatewayAction> {
        if self.state != GatewayState::WaitingReconnect {
            return Vec::new();
        }
        self.begin_connect()
    }

    /// Cek deadline Hello/READY dan reconnect yang jatuh tempo.
    /// Transport yang memakai timer sendiri cukup memanggil ini saat
    /// deadline; memanggilnya berkala juga aman.
    pub fn tick(&mut self, now_ms: u64, jitter: f64) -> Vec<GatewayAction> {
        if self.state == GatewayState::WaitingReconnect {
            if self.reconnect_at_ms.is_some_and(|at| now_ms >= at) {
                return self.begin_connect();
            }
            return Vec::new();
        }
        let waiting = matches!(
            self.state,
            GatewayState::AwaitingHello | GatewayState::Identifying | GatewayState::Resuming
        );
        if waiting && self.deadline_ms.is_some_and(|at| now_ms >= at) {
            return self.terminate(
                Terminate {
                    reconnect: true,
                    close_code: 4000,
                    clear_session: false,
                    fatal: false,
                    delay_override_ms: None,
                    emit_close: true,
                },
                now_ms,
                jitter,
                "gateway did not complete Hello/identify in time; reconnecting",
            );
        }
        Vec::new()
    }

    /// Putus atas permintaan pemanggil (`Disconnect` C++): close 4000
    /// bila reconnect (sesi tetap resumable), 1000 bila tidak.
    pub fn disconnect(&mut self, reconnect: bool, now_ms: u64, jitter: f64) -> Vec<GatewayAction> {
        self.terminate(
            Terminate {
                reconnect,
                close_code: if reconnect { 4000 } else { 1000 },
                clear_session: false,
                fatal: false,
                delay_override_ms: None,
                emit_close: true,
            },
            now_ms,
            jitter,
            "",
        )
    }

    /// Berhenti total (shutdown plugin); tidak ada reconnect.
    pub fn stop(&mut self) -> Vec<GatewayAction> {
        let was_open = self.state.is_open() || self.state == GatewayState::Connecting;
        self.state = GatewayState::Stopped;
        self.deadline_ms = None;
        self.reconnect_at_ms = None;
        self.hello_received = false;
        self.awaiting_ack = false;
        if was_open {
            vec![GatewayAction::Close { code: 1000 }]
        } else {
            Vec::new()
        }
    }

    /// Socket tertutup. `code` = close code dari Discord, `None` =
    /// error transport tanpa close frame (reconnect, sesi dipertahankan).
    pub fn on_close(&mut self, code: Option<u16>, now_ms: u64, jitter: f64) -> Vec<GatewayAction> {
        if self.state == GatewayState::Stopped {
            return Vec::new();
        }
        let (reconnect, clear_session, fatal, note) = match code {
            Some(code) if is_fatal_close_code(code) => (
                false,
                true,
                true,
                format!(
                    "gateway closed with fatal code {code}; not reconnecting. \
                     Fix the bot token/intents/shard configuration and restart."
                ),
            ),
            Some(code) if is_session_clearing_close_code(code) => (
                true,
                true,
                false,
                format!(
                    "gateway closed with code {code}; session is not resumable, \
                     reconnecting with a fresh identify"
                ),
            ),
            Some(code) => (
                true,
                false,
                false,
                format!(
                    "gateway closed with code {code}; reconnecting{}",
                    if self.can_resume() {
                        " and resuming session"
                    } else {
                        ""
                    }
                ),
            ),
            None => (
                true,
                false,
                false,
                "gateway transport error; reconnecting".to_owned(),
            ),
        };
        self.terminate(
            Terminate {
                reconnect,
                close_code: 0,
                clear_session,
                fatal,
                delay_override_ms: None,
                emit_close: false, // socket sudah tertutup
            },
            now_ms,
            jitter,
            &note,
        )
    }

    fn clear_session(&mut self) {
        self.session_id = None;
        self.sequence = None;
        self.resume_gateway_url = None;
    }

    /// Satu-satunya jalan keluar koneksi (padanan `TerminateConnection`
    /// C++, idempoten untuk reconnect yang sudah terjadwal).
    fn terminate(
        &mut self,
        term: Terminate,
        now_ms: u64,
        jitter: f64,
        note: &str,
    ) -> Vec<GatewayAction> {
        if self.state == GatewayState::Stopped {
            return Vec::new();
        }
        if term.fatal {
            self.fatal_stop = true;
        }
        if term.clear_session {
            self.clear_session();
        }
        let will_reconnect = term.reconnect && !self.fatal_stop;
        if self.state == GatewayState::WaitingReconnect {
            if will_reconnect {
                return Vec::new(); // reconnect sudah terjadwal
            }
            self.reconnect_at_ms = None;
            self.state = GatewayState::Disconnected;
            return Vec::new();
        }
        let was_open = self.state.is_open() || self.state == GatewayState::Connecting;
        self.hello_received = false;
        self.awaiting_ack = false;
        self.deadline_ms = None;
        self.zlib.reset();

        let mut actions = Vec::new();
        if !note.is_empty() {
            actions.push(GatewayAction::Warning(note.to_owned()));
        }
        if term.emit_close && was_open {
            actions.push(GatewayAction::Close {
                code: term.close_code,
            });
        }
        if will_reconnect {
            self.state = GatewayState::WaitingReconnect;
            self.reconnect_count = self.reconnect_count.saturating_add(1);
            let delay_ms = term
                .delay_override_ms
                .unwrap_or_else(|| backoff_delay_ms(self.reconnect_count, jitter));
            self.reconnect_at_ms = Some(now_ms.saturating_add(delay_ms));
            actions.push(GatewayAction::ScheduleReconnect { delay_ms });
        } else {
            self.state = GatewayState::Disconnected;
            self.reconnect_at_ms = None;
        }
        actions
    }

    // ------------------------------------------------------------ inbound

    /// Satu frame biner. Dengan compress aktif frame di-inflate dulu
    /// (mungkin belum utuh: hasil kosong); tanpa compress frame biner
    /// diperlakukan sebagai teks, seperti C++.
    pub fn on_binary(
        &mut self,
        chunk: &[u8],
        inflater: &mut dyn Inflater,
        now_ms: u64,
        jitter: f64,
    ) -> Vec<GatewayAction> {
        if !self.config.compress {
            return self.on_text(&String::from_utf8_lossy(chunk), now_ms, jitter);
        }
        match self.zlib.push(chunk, inflater) {
            Ok(None) => Vec::new(),
            Ok(Some(bytes)) => self.on_text(&String::from_utf8_lossy(&bytes), now_ms, jitter),
            Err(err) => self.terminate(
                Terminate {
                    reconnect: true,
                    close_code: 0,
                    clear_session: false,
                    fatal: false,
                    delay_override_ms: None,
                    emit_close: true,
                },
                now_ms,
                jitter,
                &format!("{err}; reconnecting cleanly"),
            ),
        }
    }

    /// Satu frame teks JSON gateway.
    pub fn on_text(&mut self, text: &str, now_ms: u64, jitter: f64) -> Vec<GatewayAction> {
        let payload: Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(err) => {
                return vec![GatewayAction::Warning(format!(
                    "gateway payload JSON error ({} bytes): {err}",
                    text.len()
                ))];
            }
        };
        if !payload.is_object() {
            return vec![GatewayAction::Warning(format!(
                "gateway payload is not a JSON object ({} bytes); ignoring",
                text.len()
            ))];
        }
        let Some(opcode) = payload.get("op").and_then(Value::as_u64) else {
            return vec![GatewayAction::Warning(
                "gateway payload has no valid opcode; ignoring".to_owned(),
            )];
        };
        let data = payload.get("d").cloned();
        match Opcode::from_u64(opcode) {
            Some(Opcode::Dispatch) => self.on_dispatch(&payload, data, now_ms),
            Some(Opcode::Heartbeat) => {
                // Server meminta heartbeat segera; timer berkala tidak
                // digeser (perilaku C++).
                if self.hello_received && self.state.is_open() {
                    vec![self.send_heartbeat()]
                } else {
                    Vec::new()
                }
            }
            Some(Opcode::Reconnect) => self.terminate(
                Terminate {
                    reconnect: true,
                    close_code: 4000,
                    clear_session: false,
                    fatal: false,
                    delay_override_ms: None,
                    emit_close: true,
                },
                now_ms,
                jitter,
                "gateway requested reconnect; attempting reconnect",
            ),
            Some(Opcode::InvalidSession) => {
                let resumable = data.as_ref().and_then(Value::as_bool).unwrap_or(false);
                if resumable {
                    self.terminate(
                        Terminate {
                            reconnect: true,
                            close_code: 4000,
                            clear_session: false,
                            fatal: false,
                            delay_override_ms: None,
                            emit_close: true,
                        },
                        now_ms,
                        jitter,
                        "gateway invalid session (resumable); reconnecting and resuming",
                    )
                } else {
                    // Tunggu 1–5 dtk acak sebelum identify baru.
                    let delay_ms = 1000 + (4000.0 * clamp_jitter(jitter)) as u64;
                    self.terminate(
                        Terminate {
                            reconnect: true,
                            close_code: 4000,
                            clear_session: true,
                            fatal: false,
                            delay_override_ms: Some(delay_ms),
                            emit_close: true,
                        },
                        now_ms,
                        jitter,
                        "gateway invalid session (not resumable); clearing session \
                         and re-identifying",
                    )
                }
            }
            Some(Opcode::Hello) => self.on_hello(data.as_ref(), now_ms, jitter),
            Some(Opcode::HeartbeatAck) => {
                self.awaiting_ack = false;
                Vec::new()
            }
            Some(other) => vec![GatewayAction::Warning(format!(
                "unhandled payload opcode {}",
                other.as_u64()
            ))],
            None => vec![GatewayAction::Warning(format!(
                "unhandled payload opcode {opcode}"
            ))],
        }
    }

    fn on_hello(&mut self, data: Option<&Value>, now_ms: u64, jitter: f64) -> Vec<GatewayAction> {
        if self.hello_received {
            return vec![GatewayAction::Warning(
                "duplicate gateway Hello; ignoring".to_owned(),
            )];
        }
        let mut interval_ms = DEFAULT_HEARTBEAT_INTERVAL_MS as i64;
        if let Some(value) = data
            .and_then(|d| d.get("heartbeat_interval"))
            .and_then(Value::as_f64)
        {
            interval_ms = value as i64;
        }
        // Clamp: 0/negatif = busy-loop, raksasa = zombie tak terdeteksi.
        self.heartbeat_interval_ms = interval_ms.clamp(1000, 120_000) as u64;
        self.hello_received = true;
        self.awaiting_ack = false;
        self.deadline_ms = Some(now_ms.saturating_add(READY_DEADLINE_MS));

        // Heartbeat pertama sesudah interval * jitter, per protokol.
        let first_delay = (self.heartbeat_interval_ms as f64 * clamp_jitter(jitter)) as u64;
        let mut actions = vec![GatewayAction::ScheduleHeartbeat {
            delay_ms: first_delay,
        }];
        // Baru sekarang boleh autentikasi.
        if self.can_resume() {
            self.state = GatewayState::Resuming;
            actions.push(GatewayAction::Send {
                kind: WriteKind::Control,
                payload: self.resume_payload(),
            });
        } else {
            self.state = GatewayState::Identifying;
            actions.push(GatewayAction::Send {
                kind: WriteKind::Control,
                payload: self.identify_payload(),
            });
        }
        actions
    }

    fn on_dispatch(
        &mut self,
        payload: &Value,
        data: Option<Value>,
        _now_ms: u64,
    ) -> Vec<GatewayAction> {
        // "s" boleh null; hanya bilangan non-negatif yang menggeser seq.
        if let Some(seq) = payload.get("s").and_then(Value::as_u64) {
            self.sequence = Some(seq);
        }
        let Some(name) = payload.get("t").and_then(Value::as_str) else {
            return vec![GatewayAction::Warning(
                "gateway dispatch has no valid event name; ignoring".to_owned(),
            )];
        };
        let data = data.unwrap_or_else(|| json!({}));
        let event = GatewayEvent::from_dispatch(name, data);
        let mut actions = Vec::new();
        match &event {
            GatewayEvent::Ready { data } => {
                let info = ReadyInfo::from_data(data);
                if info.session_id.is_none() {
                    actions.push(GatewayAction::Warning(
                        "READY without session_id; resume will not be possible".to_owned(),
                    ));
                }
                self.session_id = info.session_id;
                self.resume_gateway_url = info.resume_gateway_url;
                self.state = GatewayState::Ready;
                self.reconnect_count = 0; // sesi terbukti: reset backoff
                self.deadline_ms = None;
            }
            GatewayEvent::Resumed { .. } => {
                self.state = GatewayState::Ready;
                self.reconnect_count = 0;
                self.deadline_ms = None;
            }
            GatewayEvent::Unknown { name, .. } => {
                actions.push(GatewayAction::Warning(format!(
                    "unknown gateway event '{name}'"
                )));
            }
            _ => {}
        }
        let replay_presence = matches!(
            event,
            GatewayEvent::Ready { .. } | GatewayEvent::Resumed { .. }
        );
        actions.push(GatewayAction::Dispatch(event));
        if replay_presence {
            if let Some(presence) = &self.last_presence {
                actions.push(GatewayAction::Send {
                    kind: WriteKind::Presence,
                    payload: json!({ "op": Opcode::PresenceUpdate.as_u64(), "d": presence })
                        .to_string(),
                });
            }
        }
        actions
    }

    // ------------------------------------------------------------ heartbeat

    /// Payload heartbeat opcode 1: `d` = sequence terakhir atau null.
    pub fn heartbeat_payload(&self) -> String {
        json!({ "op": Opcode::Heartbeat.as_u64(), "d": self.sequence }).to_string()
    }

    fn send_heartbeat(&mut self) -> GatewayAction {
        self.awaiting_ack = true;
        GatewayAction::Send {
            kind: WriteKind::Control,
            payload: self.heartbeat_payload(),
        }
    }

    /// Timer heartbeat jatuh tempo. ACK yang hilang = koneksi zombie
    /// (half-open): tutup 4000 supaya sesi tetap resumable.
    pub fn on_heartbeat_timer(&mut self, now_ms: u64, jitter: f64) -> Vec<GatewayAction> {
        if !matches!(
            self.state,
            GatewayState::Identifying | GatewayState::Resuming | GatewayState::Ready
        ) {
            return Vec::new();
        }
        if self.awaiting_ack {
            return self.terminate(
                Terminate {
                    reconnect: true,
                    close_code: 4000,
                    clear_session: false,
                    fatal: false,
                    delay_override_ms: None,
                    emit_close: true,
                },
                now_ms,
                jitter,
                "gateway heartbeat ACK missing; connection is a zombie, \
                 reconnecting and resuming",
            );
        }
        vec![
            self.send_heartbeat(),
            GatewayAction::ScheduleHeartbeat {
                delay_ms: self.heartbeat_interval_ms,
            },
        ]
    }

    // ------------------------------------------------------------ outbound

    /// Payload identify opcode 2, bentuk persis `Identify()` C++.
    /// Presence awal = presence terakhir yang diset (supaya reconnect
    /// tidak berkedip "online"), selain itu presence bawaan.
    pub fn identify_payload(&self) -> String {
        let presence = self
            .last_presence
            .clone()
            .unwrap_or_else(|| Presence::default().to_json());
        json!({
            "op": Opcode::Identify.as_u64(),
            "d": {
                "token": self.config.token,
                // Kompresi per-payload legacy tetap mati; zlib-stream
                // transport dipilih parameter URL.
                "compress": false,
                "intents": self.config.intents.bits(),
                "large_threshold": self.config.large_threshold,
                "shard": [self.config.shard.0, self.config.shard.1],
                "presence": presence,
                "properties": {
                    "os": self.config.properties_os,
                    "browser": self.config.properties_browser,
                    "device": self.config.properties_device,
                },
            },
        })
        .to_string()
    }

    /// Payload resume opcode 6. Hanya valid bila [`Gateway::can_resume`];
    /// pemanggil internal sudah memeriksanya (C++ jatuh ke identify
    /// bila tidak bisa resume — lihat `on_hello`).
    pub fn resume_payload(&self) -> String {
        json!({
            "op": Opcode::Resume.as_u64(),
            "d": {
                "token": self.config.token,
                "session_id": self.session_id,
                "seq": self.sequence,
            },
        })
        .to_string()
    }

    /// Set presence (opcode 3). Selalu disimpan untuk replay sesudah
    /// READY/RESUMED + presence awal identify; dikirim sekarang hanya
    /// bila Ready (C++ mengantre lalu membuang bila belum Ready).
    pub fn update_presence(&mut self, presence: &Presence) -> Vec<GatewayAction> {
        self.update_presence_json(presence.to_json())
            .unwrap_or_default()
    }

    /// Bentuk `UpdateStatus` C++: status + activity playing opsional.
    pub fn update_status(
        &mut self,
        status: PresenceStatus,
        activity_name: &str,
    ) -> Vec<GatewayAction> {
        self.update_presence(&Presence::with_activity(status, activity_name))
    }

    /// Presence objek utuh dari pemanggil (`UpdatePresenceFull` C++);
    /// harus objek JSON.
    pub fn update_presence_json(
        &mut self,
        presence: Value,
    ) -> Result<Vec<GatewayAction>, GatewayError> {
        if !presence.is_object() {
            return Err(GatewayError::InvalidArgument(
                "presence is not an object".to_owned(),
            ));
        }
        let payload = json!({ "op": Opcode::PresenceUpdate.as_u64(), "d": presence }).to_string();
        self.last_presence = Some(presence);
        if self.is_ready() {
            Ok(vec![GatewayAction::Send {
                kind: WriteKind::Presence,
                payload,
            }])
        } else {
            Ok(Vec::new())
        }
    }

    fn queue_normal(&self, payload: Value) -> Result<Vec<GatewayAction>, GatewayError> {
        let text = payload.to_string();
        if text.len() > MAX_SEND_PAYLOAD_BYTES {
            return Err(GatewayError::PayloadTooLarge { bytes: text.len() });
        }
        if !self.is_ready() {
            return Err(GatewayError::NotReady);
        }
        Ok(vec![GatewayAction::Send {
            kind: WriteKind::Normal,
            payload: text,
        }])
    }

    /// Opcode 8 Request Guild Members bentuk penuh
    /// (`RequestGuildMembersEx` C++). `user_ids` non-kosong (maks 100)
    /// meminta member persis itu dan query/limit dihilangkan; selain
    /// itu query (`""` = semua) + limit (0 = semua yang cocok).
    /// `nonce` maks 32 byte, di-echo di GUILD_MEMBERS_CHUNK.
    #[allow(clippy::too_many_arguments)]
    pub fn request_guild_members(
        &self,
        guild_id: &str,
        query: &str,
        limit: i64,
        presences: bool,
        nonce: &str,
        user_ids: &[String],
    ) -> Result<Vec<GatewayAction>, GatewayError> {
        require_snowflake("guild_id", guild_id)?;
        if limit < 0 {
            return Err(GatewayError::InvalidArgument(format!(
                "RequestGuildMembers: limit must be >= 0 (0 = all matching), got {limit}"
            )));
        }
        if nonce.len() > 32 {
            return Err(GatewayError::InvalidArgument(format!(
                "RequestGuildMembers: nonce is {} bytes (Discord max 32)",
                nonce.len()
            )));
        }
        if user_ids.len() > 100 {
            return Err(GatewayError::InvalidArgument(format!(
                "RequestGuildMembers: at most 100 user_ids per request, got {}",
                user_ids.len()
            )));
        }
        for user_id in user_ids {
            require_snowflake("user_id", user_id)?;
        }
        let mut d = json!({ "guild_id": guild_id, "presences": presences });
        if user_ids.is_empty() {
            d["query"] = json!(query);
            d["limit"] = json!(limit);
        } else {
            d["user_ids"] = json!(user_ids);
        }
        if !nonce.is_empty() {
            d["nonce"] = json!(nonce);
        }
        self.queue_normal(json!({ "op": Opcode::RequestGuildMembers.as_u64(), "d": d }))
    }

    /// Sinkronisasi semua member satu guild (`RequestGuildMembers` C++).
    pub fn request_all_guild_members(
        &self,
        guild_id: &str,
    ) -> Result<Vec<GatewayAction>, GatewayError> {
        self.request_guild_members(guild_id, "", 0, false, "", &[])
    }

    /// Opcode 4 Update Voice State: join/pindah (`channel_id` Some)
    /// atau keluar voice (`None` -> null di wire).
    pub fn voice_state_update(
        &self,
        guild_id: &str,
        channel_id: Option<&str>,
        self_mute: bool,
        self_deaf: bool,
    ) -> Result<Vec<GatewayAction>, GatewayError> {
        require_snowflake("guild_id", guild_id)?;
        if let Some(channel_id) = channel_id {
            require_snowflake("channel_id", channel_id)?;
        }
        self.queue_normal(json!({
            "op": Opcode::VoiceStateUpdate.as_u64(),
            "d": {
                "guild_id": guild_id,
                "channel_id": channel_id,
                "self_mute": self_mute,
                "self_deaf": self_deaf,
            },
        }))
    }

    /// Opcode 31 Request Soundboard Sounds untuk 1..N guild; daftar
    /// panjang harus di-chunk pemanggil (batas 4096 byte).
    pub fn request_soundboard_sounds(
        &self,
        guild_ids: &[String],
    ) -> Result<Vec<GatewayAction>, GatewayError> {
        if guild_ids.is_empty() {
            return Err(GatewayError::InvalidArgument(
                "RequestSoundboardSounds: no guild_ids".to_owned(),
            ));
        }
        for guild_id in guild_ids {
            require_snowflake("guild_id", guild_id)?;
        }
        self.queue_normal(json!({
            "op": Opcode::RequestSoundboardSounds.as_u64(),
            "d": { "guild_ids": guild_ids },
        }))
    }

    /// Opcode 43 Request Channel Info; `fields` hanya `"status"` dan
    /// `"voice_start_time"` (duplikat dilipat, kosong = keduanya).
    pub fn request_channel_info(
        &self,
        guild_id: &str,
        fields: &[String],
    ) -> Result<Vec<GatewayAction>, GatewayError> {
        require_snowflake("guild_id", guild_id)?;
        let mut unique: Vec<String> = Vec::new();
        for field in fields {
            if field != "status" && field != "voice_start_time" {
                return Err(GatewayError::InvalidArgument(format!(
                    "RequestChannelInfo: unknown field '{field}' \
                     (expected 'status' or 'voice_start_time')"
                )));
            }
            if !unique.contains(field) {
                unique.push(field.clone());
            }
        }
        if unique.is_empty() {
            unique = vec!["status".to_owned(), "voice_start_time".to_owned()];
        }
        self.queue_normal(json!({
            "op": Opcode::RequestChannelInfo.as_u64(),
            "d": { "guild_id": guild_id, "fields": unique },
        }))
    }
}

struct Terminate {
    reconnect: bool,
    close_code: u16,
    clear_session: bool,
    fatal: bool,
    delay_override_ms: Option<u64>,
    emit_close: bool,
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn gateway() -> Gateway {
        Gateway::new(GatewayConfig::new("test-token"))
    }

    fn sends(actions: &[GatewayAction]) -> Vec<(WriteKind, Value)> {
        actions
            .iter()
            .filter_map(|action| match action {
                GatewayAction::Send { kind, payload } => {
                    Some((*kind, serde_json::from_str(payload).unwrap()))
                }
                _ => None,
            })
            .collect()
    }

    fn dispatches(actions: &[GatewayAction]) -> Vec<&GatewayEvent> {
        actions
            .iter()
            .filter_map(|action| match action {
                GatewayAction::Dispatch(event) => Some(event),
                _ => None,
            })
            .collect()
    }

    /// Gateway yang sudah Ready dengan sesi `sess-1`, seq 42.
    fn ready_gateway() -> Gateway {
        let mut gw = gateway();
        gw.begin_connect();
        gw.on_socket_open(0);
        gw.on_text(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#, 0, 0.5);
        gw.on_text(
            r#"{"op":0,"s":42,"t":"READY","d":{"session_id":"sess-1",
                "resume_gateway_url":"wss://gateway-us-east1-d.discord.gg",
                "user":{"id":"111"},"guilds":[{"id":"222"},{"id":"333"}]}}"#,
            10,
            0.5,
        );
        assert!(gw.is_ready());
        gw
    }

    #[test]
    fn intents_all_matches_ledger() {
        assert_eq!(Intents::ALL.bits(), 53_608_447);
        assert!(Intents::ALL.contains(Intents::PRIVILEGED));
        assert_eq!(
            (Intents::GUILDS | Intents::GUILD_MESSAGES).bits(),
            (1 << 0) | (1 << 9)
        );
    }

    #[test]
    fn hello_triggers_exact_identify_payload() {
        let mut gw = gateway();
        let actions = gw.begin_connect();
        assert_eq!(
            actions,
            vec![GatewayAction::Connect {
                target: GatewayTarget {
                    host: "gateway.discord.gg".to_owned(),
                    port: 443,
                    path: "/?encoding=json&v=10".to_owned(),
                },
            }]
        );
        assert_eq!(gw.on_socket_open(1000), vec![GatewayAction::ResetInflater]);
        assert_eq!(gw.state(), GatewayState::AwaitingHello);

        let actions = gw.on_text(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#, 1100, 0.5);
        // Heartbeat pertama: interval * jitter = 20625.
        assert_eq!(
            actions[0],
            GatewayAction::ScheduleHeartbeat { delay_ms: 20_625 }
        );
        let sent = sends(&actions);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, WriteKind::Control);
        assert_eq!(
            sent[0].1,
            json!({
                "op": 2,
                "d": {
                    "token": "test-token",
                    "compress": false,
                    "intents": 53608447,
                    "large_threshold": 100,
                    "shard": [0, 1],
                    "presence": {
                        "since": null, "activities": [],
                        "status": "online", "afk": false,
                    },
                    "properties": {
                        "os": if cfg!(windows) { "Windows" } else { "Linux" },
                        "browser": "samp-discord-api",
                        "device": "samp-discord-api",
                    },
                },
            })
        );
        assert_eq!(gw.state(), GatewayState::Identifying);
        assert_eq!(gw.heartbeat_interval_ms(), 41_250);
    }

    #[test]
    fn hello_interval_clamped_and_duplicate_ignored() {
        let mut gw = gateway();
        gw.on_socket_open(0);
        gw.on_text(r#"{"op":10,"d":{"heartbeat_interval":0}}"#, 0, 0.0);
        assert_eq!(gw.heartbeat_interval_ms(), 1000);
        let actions = gw.on_text(r#"{"op":10,"d":{"heartbeat_interval":999999}}"#, 1, 0.0);
        assert!(matches!(actions[0], GatewayAction::Warning(_)));
        assert_eq!(gw.heartbeat_interval_ms(), 1000);

        let mut gw = gateway();
        gw.on_socket_open(0);
        gw.on_text(r#"{"op":10,"d":{}}"#, 0, 0.0);
        assert_eq!(gw.heartbeat_interval_ms(), DEFAULT_HEARTBEAT_INTERVAL_MS);
    }

    #[test]
    fn heartbeat_sequence_null_then_value_and_ack() {
        let mut gw = gateway();
        gw.on_socket_open(0);
        gw.on_text(r#"{"op":10,"d":{"heartbeat_interval":40000}}"#, 0, 0.0);
        // Belum ada dispatch: d null, bukan 0.
        let actions = gw.on_heartbeat_timer(40_000, 0.0);
        assert_eq!(sends(&actions)[0].1, json!({ "op": 1, "d": null }));
        assert_eq!(
            actions[1],
            GatewayAction::ScheduleHeartbeat { delay_ms: 40_000 }
        );
        assert!(gw.awaiting_ack());
        gw.on_text(r#"{"op":11,"d":null}"#, 40_100, 0.0);
        assert!(!gw.awaiting_ack());

        gw.on_text(
            r#"{"op":0,"s":7,"t":"MESSAGE_CREATE","d":{"id":"1","content":"halo"}}"#,
            41_000,
            0.0,
        );
        assert_eq!(gw.sequence(), Some(7));
        // s null tidak menggeser sequence.
        gw.on_text(
            r#"{"op":0,"s":null,"t":"TYPING_START","d":{}}"#,
            41_100,
            0.0,
        );
        assert_eq!(gw.sequence(), Some(7));
        let actions = gw.on_heartbeat_timer(80_000, 0.0);
        assert_eq!(sends(&actions)[0].1, json!({ "op": 1, "d": 7 }));
    }

    #[test]
    fn missing_ack_is_zombie_reconnect() {
        let mut gw = ready_gateway();
        gw.on_heartbeat_timer(50_000, 0.0);
        assert!(gw.awaiting_ack());
        let actions = gw.on_heartbeat_timer(91_250, 0.0);
        assert!(actions.contains(&GatewayAction::Close { code: 4000 }));
        assert!(actions
            .iter()
            .any(|a| matches!(a, GatewayAction::ScheduleReconnect { .. })));
        assert_eq!(gw.state(), GatewayState::WaitingReconnect);
        assert!(gw.can_resume(), "sesi dipertahankan untuk resume");
    }

    #[test]
    fn server_heartbeat_request_sends_immediately() {
        let mut gw = ready_gateway();
        let actions = gw.on_text(r#"{"op":1,"d":null}"#, 1000, 0.0);
        assert_eq!(sends(&actions)[0].1, json!({ "op": 1, "d": 42 }));
        assert!(gw.awaiting_ack());
    }

    #[test]
    fn ready_stores_session_and_resume_flow() {
        let mut gw = ready_gateway();
        assert_eq!(gw.session_id(), Some("sess-1"));
        assert_eq!(gw.sequence(), Some(42));
        assert_eq!(gw.reconnect_count(), 0);
        assert!(gw.can_resume());
        // Target reconnect memakai resume_gateway_url.
        assert_eq!(gw.connect_target().host, "gateway-us-east1-d.discord.gg");
        assert_eq!(gw.connect_target().path, "/?encoding=json&v=10");

        // Putus -> reconnect terjadwal -> socket baru -> Hello -> Resume.
        let actions = gw.on_close(Some(1006), 2000, 0.0);
        assert_eq!(gw.state(), GatewayState::WaitingReconnect);
        assert!(actions
            .iter()
            .any(|a| matches!(a, GatewayAction::ScheduleReconnect { delay_ms: 1000 })));
        gw.on_reconnect_timer();
        gw.on_socket_open(3000);
        let actions = gw.on_text(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#, 3100, 0.0);
        assert_eq!(gw.state(), GatewayState::Resuming);
        assert_eq!(
            sends(&actions)[0].1,
            json!({
                "op": 6,
                "d": { "token": "test-token", "session_id": "sess-1", "seq": 42 },
            })
        );
        let actions = gw.on_text(r#"{"op":0,"s":43,"t":"RESUMED","d":{}}"#, 3200, 0.0);
        assert!(gw.is_ready());
        assert_eq!(gw.reconnect_count(), 0);
        assert!(matches!(
            dispatches(&actions)[0],
            GatewayEvent::Resumed { .. }
        ));
    }

    #[test]
    fn invalid_session_resumable_keeps_session() {
        let mut gw = ready_gateway();
        let actions = gw.on_text(r#"{"op":9,"d":true}"#, 1000, 0.5);
        assert!(actions.contains(&GatewayAction::Close { code: 4000 }));
        assert_eq!(gw.state(), GatewayState::WaitingReconnect);
        assert!(gw.can_resume());
    }

    #[test]
    fn invalid_session_not_resumable_clears_and_waits_1_to_5s() {
        let mut gw = ready_gateway();
        let actions = gw.on_text(r#"{"op":9,"d":false}"#, 1000, 0.5);
        assert!(!gw.can_resume());
        assert_eq!(gw.session_id(), None);
        assert_eq!(gw.sequence(), None);
        // jitter 0.5 -> 1000 + 2000 = 3000 ms.
        assert!(actions
            .iter()
            .any(|a| matches!(a, GatewayAction::ScheduleReconnect { delay_ms: 3000 })));
        // Hello berikutnya identify, bukan resume.
        gw.on_reconnect_timer();
        gw.on_socket_open(4000);
        let actions = gw.on_text(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#, 4100, 0.0);
        assert_eq!(sends(&actions)[0].1["op"], json!(2));
    }

    #[test]
    fn opcode7_reconnect_keeps_session() {
        let mut gw = ready_gateway();
        let actions = gw.on_text(r#"{"op":7,"d":null}"#, 1000, 0.0);
        assert!(actions.contains(&GatewayAction::Close { code: 4000 }));
        assert_eq!(gw.state(), GatewayState::WaitingReconnect);
        assert!(gw.can_resume());
    }

    #[test]
    fn dispatch_events_typed_and_unknown_raw() {
        let mut gw = ready_gateway();
        let actions = gw.on_text(
            r#"{"op":0,"s":50,"t":"MESSAGE_CREATE","d":{"id":"9","channel_id":"5",
                "author":{"id":"7"},"content":"ping"}}"#,
            1000,
            0.0,
        );
        match dispatches(&actions)[0] {
            GatewayEvent::MessageCreate { data } => {
                assert_eq!(data["content"], json!("ping"));
            }
            other => panic!("expected MessageCreate, got {other:?}"),
        }
        for (name, check) in [
            ("GUILD_CREATE", "GuildCreate"),
            ("GUILD_MEMBERS_CHUNK", "GuildMembersChunk"),
            ("INTERACTION_CREATE", "InteractionCreate"),
            ("VOICE_STATE_UPDATE", "VoiceStateUpdate"),
            ("MESSAGE_POLL_VOTE_ADD", "MessagePollVoteAdd"),
        ] {
            let frame = format!(r#"{{"op":0,"s":51,"t":"{name}","d":{{"x":1}}}}"#);
            let actions = gw.on_text(&frame, 1000, 0.0);
            let event = dispatches(&actions)[0];
            assert_eq!(event.name(), name, "{check}");
            assert!(!event.is_unknown());
            assert_eq!(event.data()["x"], json!(1));
        }
        // Event masa depan: Unknown, tetap ter-dispatch untuk hook raw.
        let actions = gw.on_text(
            r#"{"op":0,"s":52,"t":"SOME_FUTURE_EVENT","d":{"a":true}}"#,
            1000,
            0.0,
        );
        match dispatches(&actions)[0] {
            GatewayEvent::Unknown { name, data } => {
                assert_eq!(name, "SOME_FUTURE_EVENT");
                assert_eq!(data["a"], json!(true));
            }
            other => panic!("expected Unknown, got {other:?}"),
        }
        assert_eq!(gw.sequence(), Some(52));
    }

    #[test]
    fn all_79_ledger_events_roundtrip() {
        assert_eq!(GatewayEvent::ALL_NAMES.len(), 79);
        for name in GatewayEvent::ALL_NAMES {
            let event = GatewayEvent::from_dispatch(name, json!({ "k": 1 }));
            assert!(!event.is_unknown(), "{name} harus typed");
            assert_eq!(event.name(), *name);
        }
        // Tiga nama enum C++ yang tidak ada di events_map -> Unknown.
        for name in [
            "PRESENCES_REPLACE",
            "STAGE_INSTANCE_REMOVE",
            "MESSAGE_CONTENT",
        ] {
            assert!(GatewayEvent::from_dispatch(name, json!({})).is_unknown());
        }
    }

    #[test]
    fn ready_info_extraction() {
        let info = ReadyInfo::from_data(&json!({
            "session_id": "s", "resume_gateway_url": "wss://x",
            "user": { "id": "111" }, "guilds": [{ "id": "1" }, { "id": "2" }],
        }));
        assert_eq!(info.session_id.as_deref(), Some("s"));
        assert_eq!(info.user_id.as_deref(), Some("111"));
        assert_eq!(info.guild_ids, vec!["1".to_owned(), "2".to_owned()]);
    }

    #[test]
    fn backoff_full_jitter_capped_and_reset_only_on_ready() {
        assert_eq!(backoff_delay_ms(1, 0.0), 1000);
        assert_eq!(backoff_delay_ms(1, 1.0), 2000);
        assert_eq!(backoff_delay_ms(2, 1.0), 4000);
        assert_eq!(backoff_delay_ms(6, 1.0), 60_000);
        assert_eq!(backoff_delay_ms(100, 1.0), 60_000);
        assert_eq!(backoff_delay_ms(3, 0.5), 1000 + 3500);

        // Gagal beruntun: counter naik terus, tidak reset oleh Hello.
        let mut gw = gateway();
        for expected in 1..=3 {
            gw.begin_connect();
            gw.on_socket_open(0);
            gw.on_text(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#, 0, 0.0);
            gw.on_close(Some(1006), 0, 0.0);
            assert_eq!(gw.reconnect_count(), expected);
            gw.on_reconnect_timer();
        }
        // READY mereset.
        gw.on_socket_open(0);
        gw.on_text(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#, 0, 0.0);
        gw.on_text(
            r#"{"op":0,"s":1,"t":"READY","d":{"session_id":"s"}}"#,
            0,
            0.0,
        );
        assert_eq!(gw.reconnect_count(), 0);
    }

    #[test]
    fn close_codes_fatal_clearing_and_default() {
        for code in [4004u16, 4010, 4011, 4012, 4013, 4014] {
            let mut gw = ready_gateway();
            gw.on_close(Some(code), 0, 0.0);
            assert!(gw.fatal_stop(), "{code}");
            assert_eq!(gw.state(), GatewayState::Disconnected);
            assert_eq!(gw.session_id(), None);
            assert!(matches!(gw.begin_connect()[0], GatewayAction::Warning(_)));
        }
        for code in [4007u16, 4009] {
            let mut gw = ready_gateway();
            gw.on_close(Some(code), 0, 0.0);
            assert!(!gw.fatal_stop());
            assert_eq!(gw.state(), GatewayState::WaitingReconnect);
            assert!(!gw.can_resume(), "{code} membuang sesi");
        }
        let mut gw = ready_gateway();
        gw.on_close(None, 0, 0.0);
        assert_eq!(gw.state(), GatewayState::WaitingReconnect);
        assert!(gw.can_resume());
    }

    #[test]
    fn deadline_hello_and_ready() {
        let mut gw = gateway();
        gw.begin_connect();
        gw.on_socket_open(0);
        assert!(gw.tick(HELLO_DEADLINE_MS - 1, 0.0).is_empty());
        let actions = gw.tick(HELLO_DEADLINE_MS, 0.0);
        assert!(actions.contains(&GatewayAction::Close { code: 4000 }));
        assert_eq!(gw.state(), GatewayState::WaitingReconnect);

        let mut gw = gateway();
        gw.on_socket_open(0);
        gw.on_text(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#, 100, 0.0);
        assert!(gw.tick(100 + READY_DEADLINE_MS - 1, 0.0).is_empty());
        gw.tick(100 + READY_DEADLINE_MS, 0.0);
        assert_eq!(gw.state(), GatewayState::WaitingReconnect);
    }

    #[test]
    fn presence_store_replay_and_identify_reuse() {
        let mut gw = gateway();
        // Belum Ready: disimpan, tidak dikirim.
        assert!(gw.update_status(PresenceStatus::Idle, "SA-MP").is_empty());
        gw.on_socket_open(0);
        let actions = gw.on_text(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#, 0, 0.0);
        // Identify memakai presence tersimpan, bukan "online".
        assert_eq!(
            sends(&actions)[0].1["d"]["presence"],
            json!({
                "since": null,
                "activities": [{ "name": "SA-MP", "type": 0 }],
                "status": "idle", "afk": false,
            })
        );
        // READY me-replay presence sesudah dispatch.
        let actions = gw.on_text(
            r#"{"op":0,"s":1,"t":"READY","d":{"session_id":"s"}}"#,
            10,
            0.0,
        );
        assert!(matches!(actions[0], GatewayAction::Dispatch(_)));
        let sent = sends(&actions);
        assert_eq!(sent[0].0, WriteKind::Presence);
        assert_eq!(sent[0].1["op"], json!(3));
        assert_eq!(sent[0].1["d"]["status"], json!("idle"));
        // Saat Ready langsung terkirim.
        let actions = gw.update_status(PresenceStatus::DoNotDisturb, "");
        assert_eq!(sends(&actions)[0].1["d"]["status"], json!("dnd"));
        assert_eq!(sends(&actions)[0].1["d"]["activities"], json!([]));
    }

    #[test]
    fn request_guild_members_shapes_and_validation() {
        let gw = ready_gateway();
        let actions = gw.request_all_guild_members("123456789").unwrap();
        assert_eq!(
            sends(&actions)[0].1,
            json!({
                "op": 8,
                "d": { "guild_id": "123456789", "presences": false,
                       "query": "", "limit": 0 },
            })
        );
        let actions = gw
            .request_guild_members(
                "123456789",
                "diabaikan",
                5,
                true,
                "nonce-1",
                &["111".to_owned(), "222".to_owned()],
            )
            .unwrap();
        assert_eq!(
            sends(&actions)[0].1,
            json!({
                "op": 8,
                "d": { "guild_id": "123456789", "presences": true,
                       "user_ids": ["111", "222"], "nonce": "nonce-1" },
            })
        );
        assert!(gw.request_all_guild_members("bukan-angka").is_err());
        assert!(gw.request_all_guild_members("0").is_err());
        assert!(gw
            .request_guild_members("123", "", -1, false, "", &[])
            .is_err());
        assert!(gw
            .request_guild_members("123", "", 0, false, &"x".repeat(33), &[])
            .is_err());
        let many: Vec<String> = (0..101).map(|i| format!("{}", i + 1)).collect();
        assert!(gw
            .request_guild_members("123", "", 0, false, "", &many)
            .is_err());
    }

    #[test]
    fn voice_state_join_leave_and_validation() {
        let gw = ready_gateway();
        let actions = gw
            .voice_state_update("123", Some("456"), true, false)
            .unwrap();
        assert_eq!(
            sends(&actions)[0].1,
            json!({
                "op": 4,
                "d": { "guild_id": "123", "channel_id": "456",
                       "self_mute": true, "self_deaf": false },
            })
        );
        let actions = gw.voice_state_update("123", None, false, false).unwrap();
        assert_eq!(sends(&actions)[0].1["d"]["channel_id"], Value::Null);
        assert!(gw.voice_state_update("x", None, false, false).is_err());
        assert!(gw
            .voice_state_update("123", Some(""), false, false)
            .is_err());
    }

    #[test]
    fn soundboard_and_channel_info() {
        let gw = ready_gateway();
        let actions = gw.request_soundboard_sounds(&["123".to_owned()]).unwrap();
        assert_eq!(
            sends(&actions)[0].1,
            json!({ "op": 31, "d": { "guild_ids": ["123"] } })
        );
        assert!(gw.request_soundboard_sounds(&[]).is_err());

        let actions = gw.request_channel_info("123", &[]).unwrap();
        assert_eq!(
            sends(&actions)[0].1,
            json!({
                "op": 43,
                "d": { "guild_id": "123",
                       "fields": ["status", "voice_start_time"] },
            })
        );
        let actions = gw
            .request_channel_info("123", &["status".to_owned(), "status".to_owned()])
            .unwrap();
        assert_eq!(sends(&actions)[0].1["d"]["fields"], json!(["status"]));
        assert!(gw
            .request_channel_info("123", &["bogus".to_owned()])
            .is_err());
    }

    #[test]
    fn normal_payload_requires_ready_and_size_cap() {
        let gw = gateway();
        assert_eq!(
            gw.request_all_guild_members("123"),
            Err(GatewayError::NotReady)
        );
        let gw = ready_gateway();
        let huge: Vec<String> = (0..300).map(|_| "123456789012345678".to_owned()).collect();
        assert!(matches!(
            gw.request_soundboard_sounds(&huge),
            Err(GatewayError::PayloadTooLarge { .. })
        ));
    }

    #[test]
    fn malformed_frames_ignored() {
        let mut gw = ready_gateway();
        for frame in [
            "bukan json",
            "[1,2,3]",
            r#"{"d":{}}"#,
            r#"{"op":"0","t":"READY"}"#,
            r#"{"op":0,"s":99,"d":{}}"#, // tanpa t: seq tetap naik (C++)
            r#"{"op":99,"d":{}}"#,
        ] {
            let actions = gw.on_text(frame, 0, 0.0);
            assert!(
                actions
                    .iter()
                    .all(|a| matches!(a, GatewayAction::Warning(_))),
                "{frame}"
            );
            assert!(gw.is_ready());
        }
        assert_eq!(gw.sequence(), Some(99));
    }

    #[test]
    fn gateway_url_parsing_and_compress_param() {
        let target = parse_gateway_url("wss://gateway.discord.gg").unwrap();
        assert_eq!(target.host, "gateway.discord.gg");
        assert_eq!(target.port, 443);
        assert_eq!(target.path, "/?encoding=json&v=10");
        let target = parse_gateway_url("wss://example.com:8443/?encoding=json&v=10").unwrap();
        assert_eq!(target.port, 8443);
        assert!(parse_gateway_url("wss://").is_none());
        assert!(parse_gateway_url("wss://ho st").is_none());
        assert!(parse_gateway_url("wss://host:abc").is_none());

        let mut config = GatewayConfig::new("t");
        config.compress = true;
        let gw = Gateway::new(config);
        assert_eq!(
            gw.connect_target().path,
            "/?encoding=json&v=10&compress=zlib-stream"
        );
    }

    /// Inflater palsu: membuang suffix flush, sisanya apa adanya.
    struct StripSuffix;
    impl Inflater for StripSuffix {
        fn inflate(&mut self, chunk: &[u8], out: &mut Vec<u8>, _cap: usize) -> Result<(), String> {
            out.extend_from_slice(&chunk[..chunk.len() - 4]);
            Ok(())
        }
        fn reset(&mut self) {}
    }

    #[test]
    fn zlib_stream_framing_waits_for_flush_suffix() {
        let mut decoder = ZlibStreamDecoder::new();
        let mut inflater = StripSuffix;
        assert_eq!(decoder.push(b"{\"op\":11", &mut inflater).unwrap(), None);
        assert_eq!(decoder.push(b",\"d\":null}", &mut inflater).unwrap(), None);
        let done = decoder
            .push(&[0x00, 0x00, 0xFF, 0xFF], &mut inflater)
            .unwrap()
            .unwrap();
        assert_eq!(done, br#"{"op":11,"d":null}"#);
        assert_eq!(decoder.buffered_len(), 0);
    }

    #[test]
    fn binary_frame_inflates_through_gateway() {
        let mut config = GatewayConfig::new("t");
        config.compress = true;
        let mut gw = Gateway::new(config);
        gw.on_socket_open(0);
        let mut inflater = StripSuffix;
        let mut frame = br#"{"op":10,"d":{"heartbeat_interval":41250}}"#.to_vec();
        frame.extend_from_slice(&[0x00, 0x00, 0xFF, 0xFF]);
        // Chunk terbelah: belum ada aksi sampai suffix tiba.
        assert!(gw.on_binary(&frame[..10], &mut inflater, 0, 0.0).is_empty());
        let actions = gw.on_binary(&frame[10..], &mut inflater, 0, 0.0);
        assert_eq!(gw.state(), GatewayState::Identifying);
        assert_eq!(sends(&actions)[0].1["op"], json!(2));
    }

    #[test]
    fn snowflake_validation() {
        assert!(is_valid_snowflake("123456789012345678"));
        assert!(!is_valid_snowflake(""));
        assert!(!is_valid_snowflake("0"));
        assert!(!is_valid_snowflake("12a3"));
        assert!(!is_valid_snowflake(" 123"));
        assert!(!is_valid_snowflake("99999999999999999999999")); // >20 char
        assert!(!is_valid_snowflake("18446744073709551616")); // overflow u64
    }
}
