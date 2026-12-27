//! Discord connector Rust Fase 8 — pengganti samp-discord-connector
//! lama (maddinat0r), BEDA dari samp-discord-api Farhan yang sudah
//! selesai di crate `plugin-discord`.
//!
//! Clean-room: ditulis dari `pawn/discord-connector.inc` versi lama
//! (122 native termasuk 2 alias Colour, 17 forward) + README repo
//! asli. Source C++ plugin asli tidak dibaca.
//!
//! Temuan ledger: API lama adalah SUBSET PERSIS dari plugin-discord
//! (122/122 nama native dan 17/17 forward ada di .inc plugin-discord;
//! hanya 2 signature yang diperluas di versi Farhan dengan parameter
//! opsional `ephemeral=false` di akhir — .pwn lama tetap kompatibel).
//! Karena itu crate ini adalah wrapper tipis di atas
//! `plugin_discord::DiscordPlugin`: gateway/REST/cache yang sama,
//! nama plugin + .inc lama. Menyalakan feature `plugin-discord` dan
//! `plugin-discord-connector` bersamaan akan mendaftarkan native
//! DCC_ dua kali — pilih salah satu.
//!
//! Konfigurasi sama seperti aslinya: `discord_bot_token` di
//! server.cfg atau env `DCC_BOT_TOKEN`. Token live BELUM TERBUKTI
//! (gerbang Farhan); QA mock gateway/REST ada di crate plugin-discord.

use plugin_discord::DiscordPlugin;
use samp_plugin_sdk::{Host, Plugin};

/// 122 nama native .inc lama (termasuk alias DCC_GetRoleColour dan
/// DCC_SetEmbedColour), urutan persis file .inc.
pub const LEGACY_NATIVES: &[&str] = &[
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
    "DCC_SendChannelMessage",
    "DCC_SetChannelName",
    "DCC_SetChannelTopic",
    "DCC_SetChannelPosition",
    "DCC_SetChannelNsfw",
    "DCC_SetChannelParentCategory",
    "DCC_DeleteChannel",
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
    "DCC_FindUserByName",
    "DCC_FindUserById",
    "DCC_GetUserName",
    "DCC_GetUserId",
    "DCC_GetUserDiscriminator",
    "DCC_IsUserBot",
    "DCC_IsUserVerified",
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
    "DCC_FindGuildByName",
    "DCC_FindGuildById",
    "DCC_GetGuildId",
    "DCC_GetGuildName",
    "DCC_GetGuildOwnerId",
    "DCC_GetGuildRole",
    "DCC_GetGuildRoleCount",
    "DCC_GetGuildMember",
    "DCC_GetGuildMemberCount",
    "DCC_GetGuildMemberVoiceChannel",
    "DCC_GetGuildMemberNickname",
    "DCC_GetGuildMemberRole",
    "DCC_GetGuildMemberRoleCount",
    "DCC_HasGuildMemberRole",
    "DCC_GetGuildMemberStatus",
    "DCC_GetGuildChannel",
    "DCC_GetGuildChannelCount",
    "DCC_GetAllGuilds",
    "DCC_SetGuildName",
    "DCC_CreateGuildChannel",
    "DCC_GetCreatedGuildChannel",
    "DCC_SetGuildMemberNickname",
    "DCC_SetGuildMemberVoiceChannel",
    "DCC_AddGuildMemberRole",
    "DCC_RemoveGuildMemberRole",
    "DCC_RemoveGuildMember",
    "DCC_CreateGuildMemberBan",
    "DCC_RemoveGuildMemberBan",
    "DCC_SetGuildRolePosition",
    "DCC_SetGuildRoleName",
    "DCC_SetGuildRolePermissions",
    "DCC_SetGuildRoleColor",
    "DCC_SetGuildRoleHoist",
    "DCC_SetGuildRoleMentionable",
    "DCC_CreateGuildRole",
    "DCC_GetCreatedGuildRole",
    "DCC_DeleteGuildRole",
    "DCC_GetBotPresenceStatus",
    "DCC_TriggerBotTypingIndicator",
    "DCC_SetBotNickname",
    "DCC_CreatePrivateChannel",
    "DCC_GetCreatedPrivateChannel",
    "DCC_SetBotPresenceStatus",
    "DCC_SetBotActivity",
    "DCC_EscapeMarkdown",
    "DCC_CreateEmbed",
    "DCC_DeleteEmbed",
    "DCC_SendChannelEmbedMessage",
    "DCC_AddEmbedField",
    "DCC_SetEmbedTitle",
    "DCC_SetEmbedDescription",
    "DCC_SetEmbedUrl",
    "DCC_SetEmbedTimestamp",
    "DCC_SetEmbedColor",
    "DCC_SetEmbedColour",
    "DCC_SetEmbedFooter",
    "DCC_SetEmbedThumbnail",
    "DCC_SetEmbedImage",
    "DCC_CreateEmoji",
    "DCC_DeleteEmoji",
    "DCC_GetEmojiName",
    "DCC_CreateReaction",
    "DCC_DeleteMessageReaction",
    "DCC_CreateCommand",
    "DCC_DeleteCommand",
    "DCC_GetInteractionMentionCount",
    "DCC_GetInteractionMention",
    "DCC_GetInteractionContent",
    "DCC_GetInteractionChannel",
    "DCC_GetInteractionGuild",
    "DCC_SendInteractionEmbed",
    "DCC_SendInteractionMessage",
];

/// 17 forward .inc lama.
pub const LEGACY_FORWARDS: &[&str] = &[
    "DCC_OnChannelCreate",
    "DCC_OnChannelUpdate",
    "DCC_OnChannelDelete",
    "DCC_OnMessageCreate",
    "DCC_OnMessageDelete",
    "DCC_OnMessageReaction",
    "DCC_OnUserUpdate",
    "DCC_OnGuildCreate",
    "DCC_OnGuildUpdate",
    "DCC_OnGuildDelete",
    "DCC_OnGuildMemberAdd",
    "DCC_OnGuildMemberUpdate",
    "DCC_OnGuildMemberVoiceUpdate",
    "DCC_OnGuildMemberRemove",
    "DCC_OnGuildRoleCreate",
    "DCC_OnGuildRoleUpdate",
    "DCC_OnGuildRoleDelete",
];

#[derive(Default)]
pub struct DiscordConnectorPlugin {
    inner: DiscordPlugin,
}

impl Plugin for DiscordConnectorPlugin {
    fn name(&self) -> &'static str {
        "discord-connector"
    }
    fn version(&self) -> &'static str {
        "0.1.0"
    }
    fn on_load(&mut self, host: &Host) -> Result<(), String> {
        self.inner.on_load(host)
    }
    fn on_unload(&mut self) {
        self.inner.on_unload();
    }
}

// Tidak ada export_plugin! di sini: simbol `samp_rs_plugin_init`
// sudah diekspor crate plugin-discord dan ikut ter-link ke cdylib
// crate ini (init yang sama persis). Jalur static memakai
// DiscordConnectorPlugin langsung lewat register_static.

#[cfg(test)]
mod tests {
    use super::*;

    fn inc_names(inc: &str, kind: &str) -> Vec<String> {
        inc.lines()
            .filter(|l| l.starts_with(kind))
            .filter_map(|l| {
                let rest = l[kind.len()..].trim_start();
                // Buang tag return "DCC_Channel:" bila ada.
                let rest = match rest.split_once(':') {
                    Some((tag, name)) if !tag.contains('(') && !tag.contains(' ') => name,
                    _ => rest,
                };
                rest.split('(').next().map(|n| n.trim().to_string())
            })
            .collect()
    }

    #[test]
    fn inc_lama_122_native_17_forward_persis_daftar() {
        let inc = include_str!("../pawn/discord-connector.inc");
        let natives = inc_names(inc, "native ");
        assert_eq!(natives.len(), 122);
        assert_eq!(
            natives,
            LEGACY_NATIVES.iter().map(|s| s.to_string()).collect::<Vec<_>>()
        );
        let forwards = inc_names(inc, "forward ");
        assert_eq!(forwards.len(), 17);
        assert_eq!(
            forwards,
            LEGACY_FORWARDS.iter().map(|s| s.to_string()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn subset_persis_plugin_discord() {
        // .inc plugin-discord (superset Farhan) harus memuat semua
        // nama lama; ini bukti subset yang jadi dasar wrapper.
        let superset = include_str!("../../plugin-discord/pawn/discord-connector.inc");
        let super_natives = inc_names(superset, "native ");
        for name in LEGACY_NATIVES {
            assert!(
                super_natives.iter().any(|n| n == name),
                "{name} tidak ada di plugin-discord"
            );
        }
        let super_forwards = inc_names(superset, "forward ");
        for name in LEGACY_FORWARDS {
            assert!(
                super_forwards.iter().any(|n| n == name),
                "{name} tidak ada di plugin-discord"
            );
        }
    }

    #[test]
    fn wrapper_identitas() {
        let plugin = DiscordConnectorPlugin::default();
        assert_eq!(plugin.name(), "discord-connector");
    }
}
