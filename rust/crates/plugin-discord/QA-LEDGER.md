# QA Ledger samp-discord-api Rust (P2)

Status 28 Des 2026: 574/574 native terdaftar signature persis .inc,
83/83 forward ter-cover fixture dispatch, crate 105 test hijau
(cache/gateway/REST mock/transport mock WS/natives per domain),
workspace 890/890. Live bot token BELUM TERBUKTI (gerbang Farhan):
gateway Discord asli, REST live, voice transport audio di luar ledger.
Batas ABI: format callback varargs s/a ditolak (C++ valid), perlu
perubahan host/ABI. Per-native mock satu-satu belum: fixture per
domain + payload builder; status di bawah = terdaftar+fixture domain.

# QA Ledger — plugin-discord (port Rust samp-discord-api)

Ledger QA per domain untuk port Rust plugin Discord (Fase 8 P2). Satu baris = satu native/forward Pawn yang wajib kompatibel 1:1 dengan plugin C++.

- Sumber signature: `/home/hatch/workspace/samp-discord-connector-extended/build/artifact/pawno/include/discord-connector.inc` (Discord Connector 0.3.9, repo `samp-discord-connector-extended`). Signature di tabel disalin persis dari `.inc` (komentar ekor dibuang); nomor baris `.inc` ada di kolom pertama.
- Generator: `tools/parse_inc.py` di crate ini. `python3 tools/parse_inc.py` mencetak hitungan dan gagal bila total ≠ 574 native / 83 forward; `--verify-ledger` memeriksa signature ledger ini persis sama dengan `.inc`; `--write-ledger` menulis ulang ledger ini **(me-reset semua status ke TERDAFTAR+FIXTURE — jangan jalankan sesudah status diisi)**.
- Status port Rust: `TERDAFTAR+FIXTURE` = belum diporting. Nilai lain yang disepakati: `PORT` (terdaftar, belum teruji), `MOCK` (lolos uji mock/fixture), `LIVE` (lolos uji token asli). Awal ledger: semua `TERDAFTAR+FIXTURE`.
- Cara uji (minimum untuk naik status): `fixture` = lokal murni / cache getter / builder / forward dari payload gateway fixture, tanpa jaringan; `mock` = mock REST/gateway (assert method/path/body + callback `status`/`body`/format); `live-token` = wajib token bot asli (state gateway, DM, voice, interaksi nyata, lifecycle gateway). Baris `mock`/`fixture` tetap butuh smoke `live-token` per domain sebelum rilis.
- Sumber C++: file `src/natives*.cpp` asal di repo C++ (definisi `AMX_DEFINE_NATIVE_IMPL`/makro `*_GETTER`, lalu registrasi `AMX_DEFINE_NATIVE`). `natives.cpp` = file asli upstream (tanpa suffix domain). Forward tidak punya file natives — dipicu dispatch gateway, kolomnya `—`.
- Klasifikasi domain: aturan nama berurutan + override eksplisit di `tools/parse_inc.py`. Invite mandiri (`DCC_GetInvite` dsb.) masuk webhook mengikuti fragment `webhook.inc.txt`; embed builder/setter lokal masuk misc (kirim embed masuk message/interaction); lobby, permission helper, `DCC_EscapeMarkdown` masuk misc; scheduled event masuk guild; SKU/entitlement/subscription masuk application; sticker/soundboard masuk emoji; command/component/modal/autocomplete masuk interaction; REST generik + JSON helper + raw gateway event masuk generic.

## Ringkasan per domain

| Domain | Native | Forward | Total |
|---|---:|---:|---:|
| channel | 82 | 17 | 99 |
| message | 53 | 11 | 64 |
| user | 27 | 1 | 28 |
| role | 36 | 3 | 39 |
| guild | 96 | 15 | 111 |
| member | 45 | 8 | 53 |
| emoji | 42 | 7 | 49 |
| webhook | 26 | 3 | 29 |
| interaction | 76 | 4 | 80 |
| automod | 5 | 4 | 9 |
| application | 26 | 6 | 32 |
| bot | 12 | 3 | 15 |
| misc | 38 | 0 | 38 |
| generic | 10 | 1 | 11 |
| **total** | **574** | **83** | **657** |

## Tag, enum, stock, define

- Tag yang muncul di signature (25): `DCC_ActionRow`, `DCC_BotPresenceStatus`, `DCC_ButtonStyle`, `DCC_Channel`, `DCC_ChannelType`, `DCC_Command`, `DCC_CommandOptionType`, `DCC_Component`, `DCC_ComponentType`, `DCC_Embed`, `DCC_Emoji`, `DCC_Guild`, `DCC_Interaction`, `DCC_InteractionType`, `DCC_Message`, `DCC_MessageReactionType`, `DCC_Modal`, `DCC_Option`, `DCC_PermissionOverwriteType`, `DCC_Role`, `DCC_TextInputStyle`, `DCC_User`, `DCC_UserPresenceStatus`, `Float`, `bool`.
- `#define DCC_*`: 438 (termasuk konstanta intent, flag, ukuran buffer, dan handle invalid `DCC_INVALID_CHANNEL`, `DCC_INVALID_USER`, `DCC_INVALID_ROLE`, `DCC_INVALID_GUILD`, `DCC_INVALID_COMPONENT`, `DCC_INVALID_ACTION_ROW`, `DCC_INVALID_MODAL`, `DCC_INVALID_EMBED`, `DCC_INVALID_MESSAGE`, `DCC_INVALID_EMOJI`). Define tidak jadi baris ledger; port Rust wajib menyediakan `.inc` yang sama persis.
- Stock (2): helper Pawn murni di `.inc`, bukan native — tidak perlu diporting ke Rust, cukup `.inc` yang sama:
  - baris 279: `stock DCC_ClearBotNickname(DCC_Guild:guild)`
  - baris 287: `stock DCC_ClearBotActivity()`
- Enum (15): nilai wajib sama persis di `.inc` port Rust:

  - `DCC_ChannelType`: `GUILD_TEXT = 0`, `DM = 1`, `GUILD_VOICE = 2`, `GROUP_DM = 3`, `GUILD_CATEGORY = 4`, `GUILD_ANNOUNCEMENT = 5`, `GUILD_STORE = 6`, `ANNOUNCEMENT_THREAD = 10`, `PUBLIC_THREAD = 11`, `PRIVATE_THREAD = 12`, `GUILD_STAGE_VOICE = 13`, `GUILD_DIRECTORY = 14`, `GUILD_FORUM = 15`, `GUILD_MEDIA = 16`
  - `DCC_UserPresenceStatus`: `INVALID = 0`, `ONLINE = 1`, `IDLE = 2`, `DO_NOT_DISTURB = 3`, `OFFLINE = 4`
  - `DCC_BotPresenceStatus`: `INVALID = 0`, `ONLINE`, `IDLE`, `DO_NOT_DISTURB`, `INVISIBLE`, `OFFLINE`
  - `DCC_MessageReactionType`: `REACTION_ADD = 0`, `REACTION_REMOVE`, `REACTION_REMOVE_ALL`, `REACTION_REMOVE_EMOJI`
  - `DCC_ComponentType`: `DCC_COMPONENT_ACTION_ROW = 1`, `DCC_COMPONENT_BUTTON = 2`, `DCC_COMPONENT_STRING_SELECT = 3`, `DCC_COMPONENT_TEXT_INPUT = 4`, `DCC_COMPONENT_USER_SELECT = 5`, `DCC_COMPONENT_ROLE_SELECT = 6`, `DCC_COMPONENT_MENTION_SELECT = 7`, `DCC_COMPONENT_CHANNEL_SELECT = 8`, `DCC_COMPONENT_LABEL = 18`, `DCC_COMPONENT_FILE_UPLOAD = 19`
  - `DCC_ButtonStyle`: `DCC_STYLE_PRIMARY = 1`, `DCC_STYLE_SECONDARY = 2`, `DCC_STYLE_SUCCESS = 3`, `DCC_STYLE_DANGER = 4`, `DCC_STYLE_LINK = 5`
  - `DCC_TextInputStyle`: `DCC_TEXT_STYLE_SHORT = 1`, `DCC_TEXT_STYLE_PARAGRAPH = 2`
  - `DCC_InteractionType`: `DCC_INTERACTION_COMMAND = 2`, `DCC_INTERACTION_COMPONENT = 3`, `DCC_INTERACTION_MODAL_SUBMIT = 5`
  - `DCC_CommandOptionType`: `DCC_OPTION_SUB_COMMAND = 1`, `DCC_OPTION_SUB_COMMAND_GROUP = 2`, `DCC_OPTION_STRING = 3`, `DCC_OPTION_INTEGER = 4`, `DCC_OPTION_BOOLEAN = 5`, `DCC_OPTION_USER = 6`, `DCC_OPTION_CHANNEL = 7`, `DCC_OPTION_ROLE = 8`, `DCC_OPTION_MENTIONABLE = 9`, `DCC_OPTION_NUMBER = 10`, `DCC_OPTION_ATTACHMENT = 11`
  - `DCC_GuildVerificationLevel`: `DCC_GUILD_VERIFICATION_NONE = 0`, `DCC_GUILD_VERIFICATION_LOW = 1`, `DCC_GUILD_VERIFICATION_MEDIUM = 2`, `DCC_GUILD_VERIFICATION_HIGH = 3`, `DCC_GUILD_VERIFICATION_VERY_HIGH = 4`
  - `DCC_GuildMfaLevel`: `DCC_GUILD_MFA_NONE = 0`, `DCC_GUILD_MFA_ELEVATED = 1`
  - `DCC_GuildPremiumTier`: `DCC_GUILD_PREMIUM_NONE = 0`, `DCC_GUILD_PREMIUM_TIER_1 = 1`, `DCC_GUILD_PREMIUM_TIER_2 = 2`, `DCC_GUILD_PREMIUM_TIER_3 = 3`
  - `DCC_PermissionOverwriteType`: `DCC_OVERWRITE_ROLE = 0`, `DCC_OVERWRITE_MEMBER = 1`
  - `DCC_StickerFormat`: `DCC_STICKER_FORMAT_PNG = 1`, `DCC_STICKER_FORMAT_APNG = 2`, `DCC_STICKER_FORMAT_LOTTIE = 3`, `DCC_STICKER_FORMAT_GIF = 4`
  - `DCC_StickerType`: `DCC_STICKER_TYPE_STANDARD = 1`, `DCC_STICKER_TYPE_GUILD = 2`

## Anomali signature

- Varargs `{Float, _}:...`: 275 native (forward 0). Hampir semua pola callback async `callback[]/format[]/{Float, _}:...` — port Rust harus membaca argumen variadic AMX sesuai format string (`d/i/f/b/s/a+size`, `r` tidak didukung callback REST).
- Parameter ref `&...`: 93 native, total 100 parameter ref (forward 0). Getter cache gaya lama menulis hasil lewat ref, bukan return.
- String-out `dest[]/path[]/value[]` + ukuran: 110 native (heuristik nama dest/path/value + parameter `max_size/maxlen/size/*_size`). Wajib hormati ukuran, truncation, dan NUL; beberapa getter mengosongkan dest saat gagal (lihat komentar `.inc`, mis. `DCC_JsonGetString`).
- Float bertipe eksplisit (di luar tag-set varargs): 5 — `DCC_JsonGetFloat`, `DCC_CreateGuildSoundboardSound`, `DCC_ModifyGuildSoundboardSound`, `DCC_OnVoiceChannelEffectSend`, `DCC_OnRateLimited`.
- Alias Colour: 2 — `DCC_GetRoleColour` = `DCC_GetRoleColor` (baris 226); `DCC_SetEmbedColour` = `DCC_SetEmbedColor` (baris 306). Pawn mengikat alias ke native target yang sama; port Rust cukup mendaftarkan nama target, tapi `.inc` harus tetap memuat aliasnya agar script lama compile. Jangan daftarkan implementasi terpisah.
- Default parameter: 416 native punya ≥1 default (termasuk `callback[] = ""`, `max_size = sizeof dest`, handle `= DCC_...:0`). Default di-resolve compiler Pawn; native Rust menerima argumen penuh, tapi jumlah argumen minimum AMX harus mengikuti pemanggilan terpendek yang sah.
- Return: bool 418 native, tagged (handle/enum/Float) 26, cell polos 130. Native bool async = `true` ter-queue, `false` argumen invalid (tanpa callback); hasil HTTP datang lewat callback.
- Array 2D: 1 — `DCC_OnMessageDeleteBulk` (forward bulk-delete; baca `count` × `DCC_ID_SIZE`).
- Native tanpa file C++ ketemu: 0. Alias Colour memang tidak punya definisi sendiri (menumpang targetnya).
- Impl C++ tanpa deklarasi `.inc`: 1 — `DCC_GetCachedApplicationEmoji` terdefinisi + teregistrasi di `natives_emoji.cpp` tapi tidak dideklarasikan di `.inc`, jadi tidak bisa dipanggil script Pawn. Keputusan port: jangan daftarkan (atau daftarkan hanya bila integrator memutuskan sebaliknya); tidak masuk hitungan 574.
- Cara uji total: fixture 320, mock 314, live-token 23 (dari 657 baris).

## channel (82 native, 17 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 164 | native | `native DCC_Channel:DCC_FindChannelByName(const channel_name[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_Channel |
| 165 | native | `native DCC_Channel:DCC_FindChannelById(const channel_id[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_Channel |
| 167 | native | `native DCC_GetChannelId(DCC_Channel:channel, dest[DCC_ID_SIZE], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 168 | native | `native DCC_GetChannelType(DCC_Channel:channel, &DCC_ChannelType:type);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 169 | native | `native DCC_GetChannelGuild(DCC_Channel:channel, &DCC_Guild:guild);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 170 | native | `native DCC_GetChannelName(DCC_Channel:channel, dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 171 | native | `native DCC_GetChannelTopic(DCC_Channel:channel, dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 172 | native | `native DCC_GetChannelPosition(DCC_Channel:channel, &position);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 173 | native | `native DCC_IsChannelNsfw(DCC_Channel:channel, &bool:is_nsfw);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 174 | native | `native DCC_GetChannelParentCategory(DCC_Channel:channel, &DCC_Channel:category);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 178 | native | `native DCC_SetChannelName(DCC_Channel:channel, const name[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 179 | native | `native DCC_SetChannelTopic(DCC_Channel:channel, const topic[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 180 | native | `native DCC_SetChannelPosition(DCC_Channel:channel, position);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 181 | native | `native DCC_SetChannelNsfw(DCC_Channel:channel, bool:is_nsfw);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 182 | native | `native DCC_SetChannelParentCategory(DCC_Channel:channel, DCC_Channel:parent_category);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 183 | native | `native DCC_DeleteChannel(DCC_Channel:channel);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 250 | native | `native DCC_GetGuildChannel(DCC_Guild:guild, offset, &DCC_Channel:channel);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 251 | native | `native DCC_GetGuildChannelCount(DCC_Guild:guild, &count);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 255 | native | `native DCC_CreateGuildChannel(DCC_Guild:guild, const name[], DCC_ChannelType:type, const callback[] = "", const format[] = "", {Float, _}:...);` | natives.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2 |
| 256 | native | `native DCC_Channel:DCC_GetCreatedGuildChannel();` | natives.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_Channel |
| 283 | native | `native DCC_CreatePrivateChannel(DCC_User:user, const callback[], const format[] = "", {Float, _}:...);` | natives.cpp | TERDAFTAR+FIXTURE | live-token | varargs, default×1 |
| 284 | native | `native DCC_Channel:DCC_GetCreatedPrivateChannel();` | natives.cpp | TERDAFTAR+FIXTURE | live-token | return:DCC_Channel |
| 428 | forward | `forward DCC_OnChannelCreate(DCC_Channel:channel);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 429 | forward | `forward DCC_OnChannelUpdate(DCC_Channel:channel);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 430 | forward | `forward DCC_OnChannelDelete(DCC_Channel:channel);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 790 | native | `native bool:DCC_FetchGuildChannels(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 794 | native | `native bool:DCC_FetchGuildActiveThreads(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1009 | native | `native bool:DCC_FetchChannel(const channel_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1012 | native | `native bool:DCC_ModifyChannel(DCC_Channel:channel, const name[] = "", const topic[] = "", nsfw = -1, rate_limit_per_user = -1, const parent_id[] = "", position = -1, bitrate = -1, user_limit = -1, flags = -1, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×12, return:bool |
| 1015 | native | `native bool:DCC_ModifyThread(DCC_Channel:thread, const name[] = "", archived = -1, locked = -1, invitable = -1, auto_archive_duration = -1, rate_limit_per_user = -1, const applied_tags[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×10, return:bool |
| 1020 | native | `native bool:DCC_ModifyForumChannel(DCC_Channel:channel, default_auto_archive_duration = -1, default_thread_rate_limit_per_user = -1, default_sort_order = -1, default_forum_layout = -1, const default_reaction_emoji_id[] = "", const default_reaction_emoji_name[] = "", const available_tags_json[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×10, return:bool |
| 1023 | native | `native bool:DCC_DeleteChannelEx(DCC_Channel:channel, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1026 | native | `native bool:DCC_PutChannelPermissionOverwrite(DCC_Channel:channel, const overwrite_id[], DCC_PermissionOverwriteType:type, const allow[] = "0", const deny[] = "0", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 1028 | native | `native bool:DCC_DeleteChannelPermissionOverwrite(DCC_Channel:channel, const overwrite_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1030 | native | `native bool:DCC_GetChannelInvites(DCC_Channel:channel, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1034 | native | `native bool:DCC_CreateChannelInvite(DCC_Channel:channel, max_age = 86400, max_uses = 0, bool:temporary = false, bool:unique = false, target_type = DCC_INVITE_TARGET_NONE, const target_user_id[] = "", const target_application_id[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×10, return:bool |
| 1037 | native | `native bool:DCC_FollowAnnouncementChannel(DCC_Channel:channel, DCC_Channel:webhook_channel, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1040 | native | `native bool:DCC_TriggerChannelTyping(DCC_Channel:channel, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1043 | native | `native bool:DCC_AddGroupDmRecipient(DCC_Channel:channel, const user_id[], const access_token[] = "", const nick[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1045 | native | `native bool:DCC_RemoveGroupDmRecipient(DCC_Channel:channel, const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1049 | native | `native bool:DCC_ModifyGuildChannelPositions(DCC_Guild:guild, const positions[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1051 | native | `native bool:DCC_SetVoiceChannelStatus(DCC_Channel:channel, const status[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1055 | native | `native bool:DCC_CreateThreadFromMessage(DCC_Channel:channel, const message_id[], const name[], auto_archive_duration = DCC_THREAD_ARCHIVE_1_DAY, rate_limit_per_user = -1, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 1059 | native | `native bool:DCC_CreateThread(DCC_Channel:channel, const name[], DCC_ChannelType:type = PUBLIC_THREAD, auto_archive_duration = DCC_THREAD_ARCHIVE_1_DAY, invitable = -1, rate_limit_per_user = -1, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×7, return:bool |
| 1062 | native | `native bool:DCC_CreateForumThread(DCC_Channel:channel, const name[], const message_content[], const applied_tags[] = "", auto_archive_duration = -1, rate_limit_per_user = -1, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 1064 | native | `native bool:DCC_JoinThread(DCC_Channel:thread, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1066 | native | `native bool:DCC_LeaveThread(DCC_Channel:thread, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1068 | native | `native bool:DCC_AddThreadMember(DCC_Channel:thread, const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1070 | native | `native bool:DCC_RemoveThreadMember(DCC_Channel:thread, const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1072 | native | `native bool:DCC_GetThreadMember(DCC_Channel:thread, const user_id[], bool:with_member = false, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1075 | native | `native bool:DCC_ListThreadMembers(DCC_Channel:thread, bool:with_member = false, const after[] = "", limit = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 1079 | native | `native bool:DCC_ListPublicArchivedThreads(DCC_Channel:channel, const before[] = "", limit = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1081 | native | `native bool:DCC_ListPrivateArchivedThreads(DCC_Channel:channel, const before[] = "", limit = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1084 | native | `native bool:DCC_ListJoinedPrivateArchivedThreads(DCC_Channel:channel, const before[] = "", limit = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1086 | native | `native bool:DCC_ListActiveGuildThreads(DCC_Guild:guild, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1090 | native | `native bool:DCC_CreateStageInstance(DCC_Channel:channel, const topic[], privacy_level = DCC_STAGE_PRIVACY_GUILD_ONLY, bool:send_start_notification = false, const guild_scheduled_event_id[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 1092 | native | `native bool:DCC_GetStageInstance(DCC_Channel:channel, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1094 | native | `native bool:DCC_ModifyStageInstance(DCC_Channel:channel, const topic[] = "", privacy_level = -1, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 1096 | native | `native bool:DCC_DeleteStageInstance(DCC_Channel:channel, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1102 | native | `native DCC_Channel:DCC_GetCreatedChannel();` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_Channel |
| 1104 | native | `native DCC_GetChannelBitrate(DCC_Channel:channel, &bitrate);` | natives_channel.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 1105 | native | `native DCC_GetChannelUserLimit(DCC_Channel:channel, &user_limit);` | natives_channel.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 1106 | native | `native DCC_GetChannelRateLimitPerUser(DCC_Channel:channel, &rate_limit);` | natives_channel.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 1107 | native | `native DCC_GetChannelFlags(DCC_Channel:channel, &flags);` | natives_channel.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 1108 | native | `native DCC_IsChannelArchived(DCC_Channel:thread, &bool:is_archived);` | natives_channel.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 1109 | native | `native DCC_IsChannelLocked(DCC_Channel:thread, &bool:is_locked);` | natives_channel.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 1111 | native | `native DCC_GetChannelOwnerId(DCC_Channel:channel, dest[], max_size = sizeof dest);` | natives_channel.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 1115 | native | `native DCC_GetChannelParentId(DCC_Channel:channel, dest[], max_size = sizeof dest);` | natives_channel.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 1118 | native | `native DCC_GetStageInstanceTopic(DCC_Channel:channel, dest[], max_size = sizeof dest);` | natives_channel.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 1119 | native | `native DCC_GetStageInstancePrivacyLevel(DCC_Channel:channel, &privacy_level);` | natives_channel.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 1126 | forward | `forward DCC_OnThreadCreate(DCC_Channel:thread);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1127 | forward | `forward DCC_OnThreadUpdate(DCC_Channel:thread);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1128 | forward | `forward DCC_OnThreadDelete(DCC_Channel:thread);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1131 | forward | `forward DCC_OnThreadListSync(DCC_Guild:guild, thread_count, member_count);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1134 | forward | `forward DCC_OnThreadMemberUpdate(DCC_Channel:thread, const user_id[], flags);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1135 | forward | `forward DCC_OnThreadMembersUpdate(DCC_Channel:thread, member_count, added_count, removed_count);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1136 | forward | `forward DCC_OnStageInstanceCreate(DCC_Channel:channel, const topic[], privacy_level);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1137 | forward | `forward DCC_OnStageInstanceUpdate(DCC_Channel:channel, const topic[], privacy_level);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1138 | forward | `forward DCC_OnStageInstanceDelete(DCC_Channel:channel, const topic[], privacy_level);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1388 | native | `native bool:DCC_CreateDMChannel(const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1392 | native | `native bool:DCC_CreateGroupDMChannel(const access_tokens_json[], const nicks_json[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1393 | native | `native bool:DCC_AddGroupDMRecipient(const channel_id[], const user_id[], const access_token[], const nick[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1394 | native | `native bool:DCC_RemoveGroupDMRecipient(const channel_id[], const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1612 | native | `native bool:DCC_RequestChannelInfo(const guild_id[], const fields[] = "");` | natives_emoji.cpp | TERDAFTAR+FIXTURE | live-token | default×1, return:bool |
| 1667 | forward | `forward DCC_OnChannelInfo(const guild_id[], const channels_json[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2496 | native | `native bool:DCC_CreateGuildChannelEx(const guild_id[], const options_json[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2510 | native | `native bool:DCC_ModifyChannelEx(const channel_id[], const options_json[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2515 | native | `native bool:DCC_FetchChannelMemberPermissions(const channel_id[], const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2516 | native | `native bool:DCC_FetchChannelRolePermissions(const channel_id[], const role_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_channel.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2667 | native | `native bool:DCC_GetCachedVoiceServerEndpoint(const guild_id[], dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2668 | native | `native bool:DCC_GetCachedVoiceChannelStatus(const channel_id[], dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2670 | native | `native bool:DCC_GetCachedVoiceChannelStartTime(const channel_id[], dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2671 | native | `native bool:DCC_GetCachedVoiceChannelId(const guild_id[], const user_id[], dest[DCC_ID_SIZE], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2673 | native | `native bool:DCC_GetCachedVoiceStateFlags(const guild_id[], const user_id[], &flags);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2675 | native | `native bool:DCC_GetCachedVoiceRequestToSpeak(const guild_id[], const user_id[], dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2682 | forward | `forward DCC_OnVoiceServerUpdate(const guild_id[], const endpoint[], const token[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2687 | forward | `forward DCC_OnVoiceChannelEffectSend(const guild_id[], const channel_id[], const user_id[], const emoji_id[], const emoji_name[], bool:emoji_animated, animation_type, animation_id, const sound_id[], Float:sound_volume);` | — | TERDAFTAR+FIXTURE | fixture | Float |
| 2689 | forward | `forward DCC_OnVoiceChannelStatusUpdate(const guild_id[], const channel_id[], const status[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2692 | forward | `forward DCC_OnVoiceChannelStartTimeUpdate(const guild_id[], const channel_id[], const voice_start_time[]);` | — | TERDAFTAR+FIXTURE | fixture | — |

## message (53 native, 11 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 176 | native | `native DCC_SendChannelMessage(DCC_Channel:channel, const message[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2 |
| 177 | native | `native DCC_SendChannelMessageEx(DCC_Channel:channel, const message[], DCC_Embed:embed, DCC_ActionRow:rows[], rows_size, const callback[] = "", const format[] = "", {Float, _}:...);` | natives.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2 |
| 187 | native | `native DCC_GetMessageId(DCC_Message:message, dest[DCC_ID_SIZE], max_size = DCC_ID_SIZE);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 188 | native | `native DCC_GetMessageChannel(DCC_Message:message, &DCC_Channel:channel);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 189 | native | `native DCC_GetMessageAuthor(DCC_Message:message, &DCC_User:author);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 190 | native | `native DCC_GetMessageContent(DCC_Message:message, dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 191 | native | `native DCC_IsMessageTts(DCC_Message:message, &bool:is_tts);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 192 | native | `native DCC_IsMessageMentioningEveryone(DCC_Message:message, &bool:mentions_everyone);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 193 | native | `native DCC_GetMessageUserMentionCount(DCC_Message:message, &mentioned_user_count);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 194 | native | `native DCC_GetMessageUserMention(DCC_Message:message, offset, &DCC_User:mentioned_user);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 195 | native | `native DCC_GetMessageRoleMentionCount(DCC_Message:message, &mentioned_role_count);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 196 | native | `native DCC_GetMessageRoleMention(DCC_Message:message, offset, &DCC_Role:mentioned_role);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 198 | native | `native DCC_DeleteMessage(DCC_Message:message);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 200 | native | `native DCC_Message:DCC_GetCreatedMessage();` | natives.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_Message |
| 202 | native | `native DCC_DeleteInternalMessage(DCC_Message:message);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 204 | native | `native DCC_EditMessage(DCC_Message:message, const content[], DCC_Embed:embed = DCC_Embed:0);` | natives.cpp | TERDAFTAR+FIXTURE | mock | default×1 |
| 206 | native | `native DCC_SetMessagePersistent(DCC_Message:message, bool:persistent);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 207 | native | `native DCC_CacheChannelMessage(const channel_id[DCC_ID_SIZE], const message_id[DCC_ID_SIZE], const callback[] = "", const format[] = "", {Float, _}:...);` | natives.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2 |
| 299 | native | `native DCC_SendChannelEmbedMessage(DCC_Channel:channel, DCC_Embed:embed, const message[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3 |
| 317 | native | `native DCC_CreateReaction(DCC_Message:message, DCC_Emoji:reaction_emoji);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 318 | native | `native DCC_DeleteMessageReaction(DCC_Message:message, DCC_Emoji:reaction_emoji = DCC_Emoji:0);` | natives.cpp | TERDAFTAR+FIXTURE | mock | default×1 |
| 433 | forward | `forward DCC_OnMessageCreate(DCC_Message:message);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 434 | forward | `forward DCC_OnMessageDelete(DCC_Message:message);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 435 | forward | `forward DCC_OnMessageReaction(DCC_Message:message, DCC_User:reaction_user, DCC_Emoji:emoji, DCC_MessageReactionType:reaction_type);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 506 | native | `native bool:DCC_FetchMessage(const channel_id[], const message_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 510 | native | `native bool:DCC_FetchChannelMessages(const channel_id[], limit = 50, const before_id[] = "", const after_id[] = "", const around_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 520 | native | `native bool:DCC_SendMessageEx(const channel_id[], const content[], const reply_message_id[] = "", bool:fail_if_reply_missing = true, const allowed_mentions_json[] = "", const sticker_ids[] = "", flags = 0, bool:tts = false, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×8, return:bool |
| 529 | native | `native bool:DCC_SendMessageWithAttachment(const channel_id[], const content[], const file_path[], const filename[] = "", const content_type[] = "", const reply_message_id[] = "", const allowed_mentions_json[] = "", const sticker_ids[] = "", flags = 0, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×8, return:bool |
| 533 | native | `native bool:DCC_CreatePollMessage(const channel_id[], const question[], const answers[], const content[] = "", duration_hours = 24, bool:allow_multiselect = false, layout_type = DCC_POLL_LAYOUT_DEFAULT, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 543 | native | `native bool:DCC_EditMessageById(const channel_id[], const message_id[], const content[], bool:set_content = true, const embeds_json[] = "", const allowed_mentions_json[] = "", flags = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 546 | native | `native bool:DCC_DeleteMessageById(const channel_id[], const message_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 550 | native | `native bool:DCC_BulkDeleteMessages(const channel_id[], const message_ids[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 553 | native | `native bool:DCC_CrosspostMessage(const channel_id[], const message_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 558 | native | `native bool:DCC_PinMessage(const channel_id[], const message_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 559 | native | `native bool:DCC_UnpinMessage(const channel_id[], const message_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 564 | native | `native bool:DCC_FetchChannelPins(const channel_id[], const before_timestamp[] = "", limit = 50, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 568 | native | `native bool:DCC_AddMessageReaction(const channel_id[], const message_id[], const emoji[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 569 | native | `native bool:DCC_RemoveOwnMessageReaction(const channel_id[], const message_id[], const emoji[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 571 | native | `native bool:DCC_RemoveUserMessageReaction(const channel_id[], const message_id[], const emoji[], const user_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 574 | native | `native bool:DCC_RemoveMessageEmojiReactions(const channel_id[], const message_id[], const emoji[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 575 | native | `native bool:DCC_RemoveAllMessageReactions(const channel_id[], const message_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 580 | native | `native bool:DCC_FetchMessageReactions(const channel_id[], const message_id[], const emoji[], reaction_type = -1, const after_user_id[] = "", limit = 25, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 586 | native | `native bool:DCC_FetchPollAnswerVoters(const channel_id[], const message_id[], answer_id, const after_user_id[] = "", limit = 25, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 589 | native | `native bool:DCC_EndPoll(const channel_id[], const message_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 599 | native | `native bool:DCC_GetMessageType(DCC_Message:message, &type);` | natives_message.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 600 | native | `native bool:DCC_IsMessagePinned(DCC_Message:message, &bool:is_pinned);` | natives_message.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 603 | native | `native bool:DCC_GetMessageTimestamp(DCC_Message:message, dest[], max_size = sizeof dest);` | natives_message.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 604 | native | `native bool:DCC_GetMessageEditedTimestamp(DCC_Message:message, dest[], max_size = sizeof dest);` | natives_message.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 606 | native | `native bool:DCC_GetMessageFlags(DCC_Message:message, &flags);` | natives_message.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 607 | native | `native bool:DCC_GetMessageAttachmentCount(DCC_Message:message, &count);` | natives_message.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 608 | native | `native bool:DCC_GetMessageEmbedCount(DCC_Message:message, &count);` | natives_message.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 609 | native | `native bool:DCC_HasMessagePoll(DCC_Message:message, &bool:has_poll);` | natives_message.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 624 | forward | `forward DCC_OnMessageUpdate(DCC_Message:message, DCC_Channel:channel, DCC_Guild:guild, const message_id[], const channel_id[], const guild_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 628 | forward | `forward DCC_OnMessageDeleteBulk(DCC_Channel:channel, DCC_Guild:guild, const channel_id[], const guild_id[], const message_ids[][DCC_ID_SIZE], count);` | — | TERDAFTAR+FIXTURE | fixture | array-2D |
| 632 | forward | `forward DCC_OnChannelPinsUpdate(DCC_Channel:channel, DCC_Guild:guild, const channel_id[], const guild_id[], const last_pin_timestamp[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 636 | forward | `forward DCC_OnMessagePollVoteAdd(DCC_Message:message, DCC_Channel:channel, DCC_Guild:guild, DCC_User:user, const message_id[], const channel_id[], const guild_id[], const user_id[], answer_id);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 637 | forward | `forward DCC_OnMessagePollVoteRemove(DCC_Message:message, DCC_Channel:channel, DCC_Guild:guild, DCC_User:user, const message_id[], const channel_id[], const guild_id[], const user_id[], answer_id);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 639 | forward | `forward DCC_OnTypingStart(DCC_Channel:channel, DCC_Guild:guild, DCC_User:user, const channel_id[], const guild_id[], const user_id[], timestamp);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 878 | native | `native bool:DCC_SearchGuildMessages(const guild_id[], const content[] = "", const author_id[] = "", const channel_id[] = "", limit = 25, offset = 0, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×7, return:bool |
| 2841 | native | `native bool:DCC_SendMessageFull(const channel_id[], const content[], const options_json[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2851 | native | `native bool:DCC_EditMessageFull(const channel_id[], const message_id[], const options_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2866 | native | `native bool:DCC_SearchGuildMessagesEx(const guild_id[], const options_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2890 | forward | `forward DCC_OnMessageDeleteEx(DCC_Message:message, DCC_Channel:channel, DCC_Guild:guild, const message_id[], const channel_id[], const guild_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2891 | forward | `forward DCC_OnMessageReactionEx(DCC_Message:message, DCC_Channel:channel, DCC_Guild:guild, DCC_User:user, DCC_Emoji:emoji, DCC_MessageReactionType:reaction_type, const message_id[], const channel_id[], const guild_id[], const user_id[], const emoji_id[], const emoji_name[], bool:burst, reaction_kind);` | — | TERDAFTAR+FIXTURE | fixture | — |

## user (27 native, 1 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 209 | native | `native DCC_User:DCC_FindUserByName(const user_name[], const user_discriminator[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_User |
| 210 | native | `native DCC_User:DCC_FindUserById(const user_id[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_User |
| 212 | native | `native DCC_GetUserName(DCC_User:user, dest[DCC_USERNAME_SIZE], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 213 | native | `native DCC_GetUserId(DCC_User:user, dest[DCC_ID_SIZE], max_size = DCC_ID_SIZE);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 214 | native | `native DCC_GetUserDiscriminator(DCC_User:user, dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 215 | native | `native DCC_IsUserBot(DCC_User:user, &bool:is_bot);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 216 | native | `native DCC_IsUserVerified(DCC_User:user, &bool:is_verified);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 438 | forward | `forward DCC_OnUserUpdate(DCC_User:user);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 797 | native | `native bool:DCC_FetchCurrentUserGuilds(const before[] = "", const after[] = "", limit = 200, bool:with_counts = false, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 1379 | native | `native bool:DCC_FetchUser(const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1380 | native | `native bool:DCC_FetchCurrentUser(const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1383 | native | `native bool:DCC_ModifyCurrentUser(const options_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1384 | native | `native bool:DCC_ListCurrentUserGuilds(limit = 200, const before_id[] = "", const after_id[] = "", bool:with_counts = false, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 1385 | native | `native bool:DCC_LeaveGuild(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1399 | native | `native bool:DCC_ListCurrentUserConnections(const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1407 | native | `native bool:DCC_GetUserGlobalName(DCC_User:user, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 1408 | native | `native bool:DCC_GetUserAvatar(DCC_User:user, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 1409 | native | `native bool:DCC_GetUserBanner(DCC_User:user, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 1410 | native | `native bool:DCC_GetUserAccentColor(DCC_User:user, &color);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 1411 | native | `native bool:DCC_GetUserFlags(DCC_User:user, &flags_low, &flags_high);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×2, return:bool |
| 1412 | native | `native bool:DCC_GetUserPublicFlags(DCC_User:user, &flags_low, &flags_high);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×2, return:bool |
| 1413 | native | `native bool:DCC_GetUserPremiumType(DCC_User:user, &premium_type);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2773 | native | `native bool:DCC_GetUserBannerColor(DCC_User:user, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2793 | native | `native bool:DCC_GetUserAvatarCdnUrl(const user_id[], const avatar_hash[] = "", const discriminator[] = "", const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×5, return:bool |
| 2794 | native | `native bool:DCC_GetUserBannerCdnUrl(const user_id[], const banner_hash[], const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2795 | native | `native bool:DCC_GetDefaultAvatarCdnUrl(const user_id[], const discriminator[] = "", dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×2, return:bool |
| 2802 | native | `native bool:DCC_GetCachedUserAvatarUrl(DCC_User:user, const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2803 | native | `native bool:DCC_GetCachedUserBannerUrl(DCC_User:user, const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |

## role (36 native, 3 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 220 | native | `native DCC_Role:DCC_FindRoleByName(DCC_Guild:guild, const role_name[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_Role |
| 221 | native | `native DCC_Role:DCC_FindRoleById(const role_id[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_Role |
| 223 | native | `native DCC_GetRoleId(DCC_Role:role, dest[DCC_ID_SIZE], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 224 | native | `native DCC_GetRoleName(DCC_Role:role, dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 225 | native | `native DCC_GetRoleColor(DCC_Role:role, &color);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 226 | native | `native DCC_GetRoleColour(DCC_Role:role, &colour) = DCC_GetRoleColor;` | natives.cpp (alias) | TERDAFTAR+FIXTURE | fixture | alias→DCC_GetRoleColor, ref×1 |
| 227 | native | `native DCC_GetRolePermissions(DCC_Role:role, &perm_high, &perm_low);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×2 |
| 228 | native | `native DCC_IsRoleHoist(DCC_Role:role, &bool:is_hoist);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 229 | native | `native DCC_GetRolePosition(DCC_Role:role, &position);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 230 | native | `native DCC_IsRoleMentionable(DCC_Role:role, &bool:is_mentionable);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 240 | native | `native DCC_GetGuildRole(DCC_Guild:guild, offset, &DCC_Role:role);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 241 | native | `native DCC_GetGuildRoleCount(DCC_Guild:guild, &count);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 264 | native | `native DCC_SetGuildRolePosition(DCC_Guild:guild, DCC_Role:role, position);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 265 | native | `native DCC_SetGuildRoleName(DCC_Guild:guild, DCC_Role:role, const name[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 266 | native | `native DCC_SetGuildRolePermissions(DCC_Guild:guild, DCC_Role:role, perm_high, perm_low);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 267 | native | `native DCC_SetGuildRoleColor(DCC_Guild:guild, DCC_Role:role, color);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 268 | native | `native DCC_SetGuildRoleHoist(DCC_Guild:guild, DCC_Role:role, bool:hoist);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 269 | native | `native DCC_SetGuildRoleMentionable(DCC_Guild:guild, DCC_Role:role, bool:mentionable);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 270 | native | `native DCC_CreateGuildRole(DCC_Guild:guild, const name[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2 |
| 271 | native | `native DCC_Role:DCC_GetCreatedGuildRole();` | natives.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_Role |
| 272 | native | `native DCC_DeleteGuildRole(DCC_Guild:guild, DCC_Role:role);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 450 | forward | `forward DCC_OnGuildRoleCreate(DCC_Guild:guild, DCC_Role:role);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 451 | forward | `forward DCC_OnGuildRoleUpdate(DCC_Guild:guild, DCC_Role:role);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 452 | forward | `forward DCC_OnGuildRoleDelete(DCC_Guild:guild, DCC_Role:role);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 887 | native | `native bool:DCC_FetchGuildRolePermissions(const guild_id[], const role_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1356 | native | `native bool:DCC_ListGuildRoles(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1357 | native | `native bool:DCC_FetchGuildRole(const guild_id[], const role_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1361 | native | `native bool:DCC_CreateGuildRoleEx(const guild_id[], const options_json[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1362 | native | `native bool:DCC_ModifyGuildRole(const guild_id[], const role_id[], const options_json[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1363 | native | `native bool:DCC_DeleteGuildRoleById(const guild_id[], const role_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1366 | native | `native bool:DCC_ModifyGuildRolePositions(const guild_id[], const positions_json[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1369 | native | `native bool:DCC_GetGuildRoleMemberCounts(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1372 | native | `native bool:DCC_IsRoleManaged(DCC_Role:role, &bool:is_managed);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 1373 | native | `native bool:DCC_GetRoleIcon(DCC_Role:role, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 1374 | native | `native bool:DCC_GetRoleUnicodeEmoji(DCC_Role:role, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 1375 | native | `native bool:DCC_GetRoleFlags(DCC_Role:role, &flags_low, &flags_high);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×2, return:bool |
| 1376 | native | `native bool:DCC_GetRoleTags(DCC_Role:role, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2798 | native | `native bool:DCC_GetRoleIconCdnUrl(const role_id[], const icon_hash[], const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2806 | native | `native bool:DCC_GetCachedRoleIconUrl(DCC_Role:role, const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |

## guild (96 native, 15 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 234 | native | `native DCC_Guild:DCC_FindGuildByName(const guild_name[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_Guild |
| 235 | native | `native DCC_Guild:DCC_FindGuildById(const guild_id[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | return:DCC_Guild |
| 237 | native | `native DCC_GetGuildId(DCC_Guild:guild, dest[DCC_ID_SIZE], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 238 | native | `native DCC_GetGuildName(DCC_Guild:guild, dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 239 | native | `native DCC_GetGuildOwnerId(DCC_Guild:guild, dest[DCC_ID_SIZE], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 252 | native | `native DCC_GetAllGuilds(DCC_Guild:dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | mock | default×1 |
| 254 | native | `native DCC_SetGuildName(DCC_Guild:guild, const name[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 262 | native | `native DCC_CreateGuildMemberBan(DCC_Guild:guild, DCC_User:user, const reason[] = "");` | natives.cpp | TERDAFTAR+FIXTURE | mock | default×1 |
| 263 | native | `native DCC_RemoveGuildMemberBan(DCC_Guild:guild, DCC_User:user);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 441 | forward | `forward DCC_OnGuildCreate(DCC_Guild:guild);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 442 | forward | `forward DCC_OnGuildUpdate(DCC_Guild:guild);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 443 | forward | `forward DCC_OnGuildDelete(DCC_Guild:guild);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 774 | native | `native bool:DCC_CreateGuild(const name[], const options_json[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 776 | native | `native bool:DCC_FetchGuild(const guild_id[], bool:with_counts = false, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 784 | native | `native bool:DCC_ModifyGuild(const guild_id[], const options_json[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 786 | native | `native bool:DCC_DeleteGuild(const guild_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 788 | native | `native bool:DCC_FetchGuildPreview(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 801 | native | `native bool:DCC_FetchGuildBans(const guild_id[], limit = 1000, const before[] = "", const after[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 803 | native | `native bool:DCC_FetchGuildBan(const guild_id[], const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 806 | native | `native bool:DCC_CreateGuildBan(const guild_id[], const user_id[], delete_message_seconds = 0, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 808 | native | `native bool:DCC_RemoveGuildBan(const guild_id[], const user_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 811 | native | `native bool:DCC_BulkBanGuildMembers(const guild_id[], const user_ids_json[], delete_message_seconds = 0, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 813 | native | `native bool:DCC_FetchGuildPruneCount(const guild_id[], days = 7, const include_roles[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 815 | native | `native bool:DCC_BeginGuildPrune(const guild_id[], days = 7, bool:compute_prune_count = true, const include_roles[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 819 | native | `native bool:DCC_FetchGuildVanityUrl(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 821 | native | `native bool:DCC_FetchGuildWidget(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 823 | native | `native bool:DCC_ModifyGuildWidget(const guild_id[], bool:enabled, const channel_id[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 825 | native | `native bool:DCC_FetchGuildWidgetJson(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 827 | native | `native bool:DCC_FetchGuildWelcomeScreen(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 830 | native | `native bool:DCC_ModifyGuildWelcomeScreen(const guild_id[], const options_json[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 832 | native | `native bool:DCC_FetchGuildOnboarding(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 835 | native | `native bool:DCC_ModifyGuildOnboarding(const guild_id[], const options_json[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 839 | native | `native bool:DCC_CreateGuildTemplate(const guild_id[], const name[], const description[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 841 | native | `native bool:DCC_FetchGuildTemplates(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 843 | native | `native bool:DCC_FetchGuildTemplate(const template_code[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 846 | native | `native bool:DCC_ModifyGuildTemplate(const guild_id[], const template_code[], const name[], const description[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 848 | native | `native bool:DCC_SyncGuildTemplate(const guild_id[], const template_code[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 850 | native | `native bool:DCC_DeleteGuildTemplate(const guild_id[], const template_code[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 853 | native | `native bool:DCC_CreateGuildFromTemplate(const template_code[], const name[], const icon[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 857 | native | `native bool:DCC_FetchGuildIntegrations(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 859 | native | `native bool:DCC_DeleteGuildIntegration(const guild_id[], const integration_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 862 | native | `native bool:DCC_FetchGuildAuditLog(const guild_id[], const user_id[] = "", action_type = -1, const before[] = "", limit = 50, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 864 | native | `native bool:DCC_ModifyGuildMfaLevel(const guild_id[], level, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 867 | native | `native bool:DCC_ModifyGuildIncidentActions(const guild_id[], const invites_disabled_until[], const dms_disabled_until[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 871 | native | `native bool:DCC_FetchGuildInvites(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 873 | native | `native bool:DCC_FetchGuildVoiceRegions(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 875 | native | `native bool:DCC_FetchVoiceRegions(const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 880 | native | `native bool:DCC_FetchGuildMemberVerification(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 883 | native | `native bool:DCC_ModifyGuildMemberVerification(const guild_id[], const options_json[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 891 | native | `native bool:DCC_GetGuildWidgetJsonUrl(const guild_id[], dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 893 | native | `native bool:DCC_GetGuildWidgetPngUrl(const guild_id[], const style[] = "", dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×2, return:bool |
| 895 | native | `native bool:DCC_GetGuildDescription(DCC_Guild:guild, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 896 | native | `native bool:DCC_GetGuildIcon(DCC_Guild:guild, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 897 | native | `native bool:DCC_GetGuildBanner(DCC_Guild:guild, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 898 | native | `native bool:DCC_GetGuildVanityUrlCode(DCC_Guild:guild, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 899 | native | `native bool:DCC_GetGuildSystemChannelId(DCC_Guild:guild, dest[DCC_ID_SIZE], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 900 | native | `native bool:DCC_GetGuildVerificationLevel(DCC_Guild:guild, &level);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 901 | native | `native bool:DCC_GetGuildMfaLevel(DCC_Guild:guild, &level);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 902 | native | `native bool:DCC_GetGuildPremiumTier(DCC_Guild:guild, &tier);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 907 | native | `native bool:DCC_GetGuildFeatureCount(DCC_Guild:guild, &count);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 908 | native | `native bool:DCC_GetGuildFeature(DCC_Guild:guild, offset, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 911 | native | `native bool:DCC_IsGuildUserBanned(const guild_id[], const user_id[]);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | return:bool |
| 912 | native | `native bool:DCC_GetCachedGuildBanCount(const guild_id[], &count);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 913 | native | `native bool:DCC_GetCachedInviteCount(&count);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 914 | native | `native bool:DCC_GetCachedInviteGuild(const code[], dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 915 | native | `native bool:DCC_GetCachedInviteChannel(const code[], dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 920 | forward | `forward DCC_OnGuildBanAdd(const guild_id[], const user_id[], const username[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 921 | forward | `forward DCC_OnGuildBanRemove(const guild_id[], const user_id[], const username[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 922 | forward | `forward DCC_OnGuildIntegrationsUpdate(const guild_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 923 | forward | `forward DCC_OnIntegrationCreate(const guild_id[], const integration_id[], const name[], const type[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 924 | forward | `forward DCC_OnIntegrationUpdate(const guild_id[], const integration_id[], const name[], const type[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 925 | forward | `forward DCC_OnIntegrationDelete(const guild_id[], const integration_id[], const application_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 929 | forward | `forward DCC_OnGuildAuditLogEntryCreate(const guild_id[], const entry_id[], const user_id[], action_type, const target_id[], const reason[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2194 | native | `native bool:DCC_FetchGuildScheduledEvents(const guild_id[], bool:with_user_count = false, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2205 | native | `native bool:DCC_CreateGuildScheduledEvent(const guild_id[], const channel_id[], const name[], const description[], const scheduled_start_time[], const scheduled_end_time[], privacy_level, entity_type, const entity_metadata_json[] = "", const image[] = "", const recurrence_rule_json[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 2206 | native | `native bool:DCC_FetchGuildScheduledEvent(const guild_id[], const event_id[], bool:with_user_count = false, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2213 | native | `native bool:DCC_ModifyGuildScheduledEvent(const guild_id[], const event_id[], const channel_id[] = "", const name[] = "", const description[] = "", const scheduled_start_time[] = "", const scheduled_end_time[] = "", privacy_level = -1, entity_type = -1, const entity_metadata_json[] = "", status = -1, const image[] = "", const recurrence_rule_json[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×14, return:bool |
| 2214 | native | `native bool:DCC_DeleteGuildScheduledEvent(const guild_id[], const event_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2217 | native | `native bool:DCC_FetchGuildScheduledEventUsers(const guild_id[], const event_id[], limit = 100, bool:with_member = false, const before_user_id[] = "", const after_user_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 2338 | forward | `forward DCC_OnGuildScheduledEventCreate(const guild_id[], const event_id[], const channel_id[], const creator_id[], const name[], entity_type, status, const scheduled_start_time[], const scheduled_end_time[], user_count);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2339 | forward | `forward DCC_OnGuildScheduledEventUpdate(const guild_id[], const event_id[], const channel_id[], const creator_id[], const name[], entity_type, status, const scheduled_start_time[], const scheduled_end_time[], user_count);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2340 | forward | `forward DCC_OnGuildScheduledEventDelete(const guild_id[], const event_id[], const channel_id[], const creator_id[], const name[], entity_type, status, const scheduled_start_time[], const scheduled_end_time[], user_count);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2342 | forward | `forward DCC_OnGuildScheduledEventUserAdd(const guild_id[], const event_id[], const user_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2343 | forward | `forward DCC_OnGuildScheduledEventUserRemove(const guild_id[], const event_id[], const user_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2612 | native | `native bool:DCC_GetGuildSplash(DCC_Guild:guild, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2613 | native | `native bool:DCC_GetGuildDiscoverySplash(DCC_Guild:guild, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2614 | native | `native bool:DCC_GetGuildPreferredLocale(DCC_Guild:guild, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2615 | native | `native bool:DCC_GetGuildRulesChannelId(DCC_Guild:guild, dest[DCC_ID_SIZE], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2616 | native | `native bool:DCC_GetGuildPublicUpdatesChannelId(DCC_Guild:guild, dest[DCC_ID_SIZE], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2617 | native | `native bool:DCC_GetGuildAfkChannelId(DCC_Guild:guild, dest[DCC_ID_SIZE], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2618 | native | `native bool:DCC_GetGuildWidgetChannelId(DCC_Guild:guild, dest[DCC_ID_SIZE], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2619 | native | `native bool:DCC_GetGuildNsfwLevel(DCC_Guild:guild, &level);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2620 | native | `native bool:DCC_GetGuildExplicitContentFilter(DCC_Guild:guild, &level);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2621 | native | `native bool:DCC_GetGuildDefaultMessageNotifications(DCC_Guild:guild, &level);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2622 | native | `native bool:DCC_GetGuildAfkTimeout(DCC_Guild:guild, &timeout_seconds);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2623 | native | `native bool:DCC_GetGuildSystemChannelFlags(DCC_Guild:guild, &flags);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2624 | native | `native bool:DCC_GetGuildApproximateMemberCount(DCC_Guild:guild, &count);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2625 | native | `native bool:DCC_GetGuildApproximatePresenceCount(DCC_Guild:guild, &count);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2626 | native | `native bool:DCC_IsGuildWidgetEnabled(DCC_Guild:guild, &bool:enabled);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2627 | native | `native bool:DCC_IsGuildPremiumProgressBarEnabled(DCC_Guild:guild, &bool:enabled);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2629 | native | `native bool:DCC_GetGuildFeatures(DCC_Guild:guild, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2631 | native | `native bool:DCC_HasGuildFeature(DCC_Guild:guild, const feature[]);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | return:bool |
| 2638 | native | `native bool:DCC_GetGuildIconCdnUrl(const guild_id[], const icon_hash[], const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2639 | native | `native bool:DCC_GetGuildSplashCdnUrl(const guild_id[], const splash_hash[], const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2640 | native | `native bool:DCC_GetGuildDiscoverySplashCdnUrl(const guild_id[], const discovery_splash_hash[], const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2641 | native | `native bool:DCC_GetGuildBannerCdnUrl(const guild_id[], const banner_hash[], const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2643 | native | `native bool:DCC_GetCachedGuildIconUrl(DCC_Guild:guild, const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2644 | native | `native bool:DCC_GetCachedGuildSplashUrl(DCC_Guild:guild, const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2645 | native | `native bool:DCC_GetCachedGuildDiscoverySplashUrl(DCC_Guild:guild, const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2646 | native | `native bool:DCC_GetCachedGuildBannerUrl(DCC_Guild:guild, const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2873 | native | `native bool:DCC_FetchGuildWidgetPng(const guild_id[], const style[], const file_path[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_message.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |

## member (45 native, 8 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 242 | native | `native DCC_GetGuildMember(DCC_Guild:guild, offset, &DCC_User:user);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 243 | native | `native DCC_GetGuildMemberCount(DCC_Guild:guild, &count);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 244 | native | `native DCC_GetGuildMemberVoiceChannel(DCC_Guild:guild, DCC_User:user, &DCC_Channel:channel);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 245 | native | `native DCC_GetGuildMemberNickname(DCC_Guild:guild, DCC_User:user, dest[DCC_NICKNAME_SIZE], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 246 | native | `native DCC_GetGuildMemberRole(DCC_Guild:guild, DCC_User:user, offset, &DCC_Role:role);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 247 | native | `native DCC_GetGuildMemberRoleCount(DCC_Guild:guild, DCC_User:user, &count);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 248 | native | `native DCC_HasGuildMemberRole(DCC_Guild:guild, DCC_User:user, DCC_Role:role, &bool:has_role);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 249 | native | `native DCC_GetGuildMemberStatus(DCC_Guild:guild, DCC_User:user, &DCC_UserPresenceStatus:status);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 257 | native | `native DCC_SetGuildMemberNickname(DCC_Guild:guild, DCC_User:user, const nickname[]);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 258 | native | `native DCC_SetGuildMemberVoiceChannel(DCC_Guild:guild, DCC_User:user, DCC_Channel:channel);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 259 | native | `native DCC_AddGuildMemberRole(DCC_Guild:guild, DCC_User:user, DCC_Role:role);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 260 | native | `native DCC_RemoveGuildMemberRole(DCC_Guild:guild, DCC_User:user, DCC_Role:role);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 261 | native | `native DCC_RemoveGuildMember(DCC_Guild:guild, DCC_User:user);` | natives.cpp | TERDAFTAR+FIXTURE | mock | — |
| 445 | forward | `forward DCC_OnGuildMemberAdd(DCC_Guild:guild, DCC_User:user);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 446 | forward | `forward DCC_OnGuildMemberUpdate(DCC_Guild:guild, DCC_User:user);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 447 | forward | `forward DCC_OnGuildMemberVoiceUpdate(DCC_Guild:guild, DCC_User:user, DCC_Channel:channel);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 448 | forward | `forward DCC_OnGuildMemberRemove(DCC_Guild:guild, DCC_User:user);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 885 | native | `native bool:DCC_FetchGuildMemberPermissions(const guild_id[], const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_guild.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 904 | native | `native bool:DCC_GetGuildCachedMemberCount(DCC_Guild:guild, &count);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 1327 | native | `native bool:DCC_FetchGuildMember(const guild_id[], const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1328 | native | `native bool:DCC_ListGuildMembers(const guild_id[], limit = 100, const after_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1329 | native | `native bool:DCC_SearchGuildMembers(const guild_id[], const query[], limit = 25, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1334 | native | `native bool:DCC_AddGuildMember(const guild_id[], const user_id[], const access_token[], const options_json[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1339 | native | `native bool:DCC_ModifyGuildMember(const guild_id[], const user_id[], const options_json[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1341 | native | `native bool:DCC_TimeoutGuildMember(const guild_id[], const user_id[], const until[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1344 | native | `native bool:DCC_ModifyCurrentGuildMember(const guild_id[], const options_json[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1345 | native | `native bool:DCC_FetchCurrentUserGuildMember(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1346 | native | `native bool:DCC_KickGuildMember(const guild_id[], const user_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1347 | native | `native bool:DCC_AddGuildMemberRoleById(const guild_id[], const user_id[], const role_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1348 | native | `native bool:DCC_RemoveGuildMemberRoleById(const guild_id[], const user_id[], const role_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1350 | native | `native bool:DCC_GetGuildVoiceState(const guild_id[], const user_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1353 | native | `native bool:DCC_ModifyGuildVoiceState(const guild_id[], const user_id[], const options_json[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1434 | forward | `forward DCC_OnVoiceStateUpdate(DCC_Guild:guild, DCC_User:user, DCC_Channel:channel, const guild_id[], const user_id[], const channel_id[], bool:mute, bool:deaf, bool:self_mute, bool:self_deaf, bool:self_stream, bool:self_video, bool:suppress, const request_to_speak_timestamp[], const session_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1438 | forward | `forward DCC_OnPresenceUpdate(DCC_Guild:guild, DCC_User:user, const guild_id[], const user_id[], const status[], const activities_json[], const client_status_json[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1608 | native | `native bool:DCC_UpdateVoiceState(const guild_id[], const channel_id[] = "", bool:self_mute = false, bool:self_deaf = false);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | live-token | default×3, return:bool |
| 2729 | native | `native bool:DCC_RequestGuildMembers(const guild_id[], const query[] = "", limit = 0, bool:presences = false, const nonce[] = "", const user_ids_csv[] = "");` | natives_interaction.cpp | TERDAFTAR+FIXTURE | live-token | default×5, return:bool |
| 2764 | forward | `forward DCC_OnGuildMembersChunk(const guild_id[], chunk_index, chunk_count, const nonce[], member_count);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2776 | native | `native bool:DCC_GetGuildMemberAvatar(DCC_Guild:guild, DCC_User:user, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2777 | native | `native bool:DCC_GetGuildMemberBanner(DCC_Guild:guild, DCC_User:user, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2778 | native | `native bool:DCC_GetGuildMemberFlags(DCC_Guild:guild, DCC_User:user, &flags_low, &flags_high);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×2, return:bool |
| 2779 | native | `native bool:DCC_GetGuildMemberJoinedAt(DCC_Guild:guild, DCC_User:user, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2780 | native | `native bool:DCC_GetGuildMemberPremiumSince(DCC_Guild:guild, DCC_User:user, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2781 | native | `native bool:DCC_GetGuildMemberCommunicationDisabledUntil(DCC_Guild:guild, DCC_User:user, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2782 | native | `native bool:DCC_IsGuildMemberMuted(DCC_Guild:guild, DCC_User:user, &bool:muted);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2783 | native | `native bool:DCC_IsGuildMemberDeafened(DCC_Guild:guild, DCC_User:user, &bool:deafened);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2784 | native | `native bool:DCC_IsGuildMemberPending(DCC_Guild:guild, DCC_User:user, &bool:pending);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2796 | native | `native bool:DCC_GetMemberAvatarCdnUrl(const guild_id[], const user_id[], const avatar_hash[], const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2797 | native | `native bool:DCC_GetMemberBannerCdnUrl(const guild_id[], const user_id[], const banner_hash[], const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2804 | native | `native bool:DCC_GetCachedMemberAvatarUrl(DCC_Guild:guild, DCC_User:user, const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2805 | native | `native bool:DCC_GetCachedMemberBannerUrl(DCC_Guild:guild, DCC_User:user, const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2994 | native | `native bool:DCC_GetMemberPresenceStatus(const guild_id[], const member_id[], dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2999 | native | `native bool:DCC_GetMemberPresenceJson(const guild_id[], const member_id[], dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 3010 | forward | `forward DCC_OnGuildMembersChunkEx(const guild_id[], chunk_index, chunk_count, const nonce[], member_count, presence_count, not_found_count);` | — | TERDAFTAR+FIXTURE | fixture | — |

## emoji (42 native, 7 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 312 | native | `native DCC_Emoji:DCC_CreateEmoji(const name[DCC_EMOJI_NAME_SIZE], const snowflake[DCC_ID_SIZE] = "");` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×1, return:DCC_Emoji |
| 313 | native | `native DCC_DeleteEmoji(DCC_Emoji:emoji);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | — |
| 314 | native | `native DCC_GetEmojiName(DCC_Emoji:emoji, dest[DCC_EMOJI_NAME_SIZE], maxlen = DCC_EMOJI_NAME_SIZE);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 905 | native | `native bool:DCC_GetGuildEmojiCount(DCC_Guild:guild, &count);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 906 | native | `native bool:DCC_GetGuildStickerCount(DCC_Guild:guild, &count);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 930 | forward | `forward DCC_OnGuildEmojisUpdate(const guild_id[], emoji_count);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 931 | forward | `forward DCC_OnGuildStickersUpdate(const guild_id[], sticker_count);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1505 | native | `native bool:DCC_FetchGuildEmojis(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1513 | native | `native bool:DCC_CreateGuildEmoji(const guild_id[], const name[], const image_file[] = "", const image_data_uri[] = "", const roles[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 1515 | native | `native bool:DCC_FetchGuildEmoji(const guild_id[], const emoji_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1520 | native | `native bool:DCC_ModifyGuildEmoji(const guild_id[], const emoji_id[], const name[] = "", const roles[] = "", bool:set_roles = false, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 1523 | native | `native bool:DCC_DeleteGuildEmoji(const guild_id[], const emoji_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1528 | native | `native bool:DCC_FetchGuildStickers(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1535 | native | `native bool:DCC_CreateGuildSticker(const guild_id[], const name[], const description[], const tags[], const file_path[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1537 | native | `native bool:DCC_FetchGuildSticker(const guild_id[], const sticker_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1542 | native | `native bool:DCC_ModifyGuildSticker(const guild_id[], const sticker_id[], const name[] = "", const description[] = "", bool:set_description = false, const tags[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×7, return:bool |
| 1545 | native | `native bool:DCC_DeleteGuildSticker(const guild_id[], const sticker_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1548 | native | `native bool:DCC_FetchSticker(const sticker_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1552 | native | `native bool:DCC_FetchStickerPacks(const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1555 | native | `native bool:DCC_FetchStickerPack(const pack_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1560 | native | `native bool:DCC_FetchSoundboardDefaultSounds(const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1563 | native | `native bool:DCC_FetchGuildSoundboardSounds(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1572 | native | `native bool:DCC_CreateGuildSoundboardSound(const guild_id[], const name[], const sound_file[] = "", const sound_data_uri[] = "", Float:volume = -1.0, const emoji_id[] = "", const emoji_name[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, Float, default×8, return:bool |
| 1574 | native | `native bool:DCC_FetchGuildSoundboardSound(const guild_id[], const sound_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1579 | native | `native bool:DCC_ModifyGuildSoundboardSound(const guild_id[], const sound_id[], const name[] = "", Float:volume = -1.0, const emoji_id[] = "", const emoji_name[] = "", bool:clear_emoji = false, const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, Float, default×8, return:bool |
| 1582 | native | `native bool:DCC_DeleteGuildSoundboardSound(const guild_id[], const sound_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1588 | native | `native bool:DCC_SendSoundboardSound(const channel_id[], const sound_id[], const source_guild_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | live-token | varargs, default×3, return:bool |
| 1601 | native | `native bool:DCC_RequestSoundboardSounds(const guild_ids[]);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | live-token | return:bool |
| 1622 | native | `native bool:DCC_GetCachedGuildEmojiCount(const guild_id[], &count);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 1625 | native | `native DCC_Emoji:DCC_GetCachedGuildEmoji(const guild_id[], offset);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | fixture | return:DCC_Emoji |
| 1628 | native | `native bool:DCC_GetEmojiId(DCC_Emoji:emoji, dest[], max_size = sizeof dest);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 1631 | native | `native bool:DCC_IsEmojiAnimated(DCC_Emoji:emoji, &bool:is_animated);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 1633 | native | `native bool:DCC_GetCachedGuildStickerCount(const guild_id[], &count);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 1637 | native | `native bool:DCC_GetCachedGuildSticker(const guild_id[], offset, id_dest[], name_dest[], max_id_size = sizeof id_dest, max_name_size = sizeof name_dest);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | fixture | default×2, return:bool |
| 1640 | native | `native bool:DCC_GetCachedGuildSoundCount(const guild_id[], &count);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 1641 | native | `native bool:DCC_GetCachedGuildSound(const guild_id[], offset, id_dest[], name_dest[], max_id_size = sizeof id_dest, max_name_size = sizeof name_dest);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | fixture | default×2, return:bool |
| 1652 | forward | `forward DCC_OnGuildSoundboardSoundCreate(const guild_id[], const sound_id[], const name[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1653 | forward | `forward DCC_OnGuildSoundboardSoundUpdate(const guild_id[], const sound_id[], const name[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1656 | forward | `forward DCC_OnGuildSoundboardSoundDelete(const guild_id[], const sound_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1659 | forward | `forward DCC_OnGuildSoundboardSoundsUpdate(const guild_id[], sound_count);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1662 | forward | `forward DCC_OnSoundboardSounds(const guild_id[], sound_count);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2529 | native | `native bool:DCC_FetchApplicationEmojis(const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2534 | native | `native bool:DCC_CreateApplicationEmoji(const application_id[], const name[], const image_file[] = "", const image_data_uri[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 2536 | native | `native bool:DCC_FetchApplicationEmoji(const application_id[], const emoji_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2538 | native | `native bool:DCC_ModifyApplicationEmoji(const application_id[], const emoji_id[], const name[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2541 | native | `native bool:DCC_DeleteApplicationEmoji(const application_id[], const emoji_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2544 | native | `native bool:DCC_GetCachedApplicationEmojiCount(const application_id[], &count);` | natives_emoji.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2648 | native | `native bool:DCC_GetEmojiCdnUrl(const emoji_id[], bool:animated = false, const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×4, return:bool |
| 2651 | native | `native bool:DCC_GetStickerCdnUrl(const sticker_id[], format_type = 1, size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |

## webhook (26 native, 3 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 926 | forward | `forward DCC_OnWebhooksUpdate(const guild_id[], const channel_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 927 | forward | `forward DCC_OnInviteCreate(const guild_id[], const channel_id[], const code[], const inviter_id[], max_age, max_uses, bool:temporary, uses);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 928 | forward | `forward DCC_OnInviteDelete(const guild_id[], const channel_id[], const code[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1724 | native | `native bool:DCC_CreateChannelWebhook(const channel_id[], const name[], const avatar_data[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1726 | native | `native bool:DCC_GetChannelWebhooks(const channel_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1728 | native | `native bool:DCC_GetGuildWebhooks(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1730 | native | `native bool:DCC_GetWebhook(const webhook_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1734 | native | `native bool:DCC_ModifyWebhook(const webhook_id[], const name[] = "", const avatar_data[] = "", const channel_id[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 1736 | native | `native bool:DCC_DeleteWebhook(const webhook_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1740 | native | `native bool:DCC_GetWebhookWithToken(const webhook_id[], const token[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1744 | native | `native bool:DCC_ModifyWebhookWithToken(const webhook_id[], const token[], const name[] = "", const avatar_data[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1746 | native | `native bool:DCC_DeleteWebhookWithToken(const webhook_id[], const token[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1765 | native | `native bool:DCC_ExecuteWebhook(const webhook_id[], const token[], const content[] = "", const embeds_json[] = "", const components_json[] = "", const username[] = "", const avatar_url[] = "", bool:tts = false, const thread_id[] = "", bool:wait = false, const allowed_mentions_json[] = "", flags = 0, const thread_name[] = "", const applied_tags[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×14, return:bool |
| 1769 | native | `native bool:DCC_ExecuteWebhookWithFile(const webhook_id[], const token[], const content[], const file_path[], const filename[] = "", const content_type[] = "", const username[] = "", const avatar_url[] = "", bool:tts = false, const thread_id[] = "", bool:wait = false, const embeds_json[] = "", const components_json[] = "", const allowed_mentions_json[] = "", flags = 0, const thread_name[] = "", const applied_tags[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×15, return:bool |
| 1772 | native | `native bool:DCC_ExecuteSlackWebhook(const webhook_id[], const token[], const body_json[], bool:wait = false, const thread_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1777 | native | `native bool:DCC_ExecuteGitHubWebhook(const webhook_id[], const token[], const body_json[], bool:wait = false, const thread_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1782 | native | `native bool:DCC_GetWebhookMessage(const webhook_id[], const token[], const message_id[], const thread_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1787 | native | `native bool:DCC_EditWebhookMessage(const webhook_id[], const token[], const message_id[], const content[] = "", bool:clear_content = false, const embeds_json[] = "", const components_json[] = "", const allowed_mentions_json[] = "", flags = -1, const thread_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×9, return:bool |
| 1789 | native | `native bool:DCC_DeleteWebhookMessage(const webhook_id[], const token[], const message_id[], const thread_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1796 | native | `native bool:DCC_GetInvite(const code[], bool:with_counts = false, bool:with_expiration = false, const scheduled_event_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 1798 | native | `native bool:DCC_DeleteInvite(const code[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1802 | native | `native bool:DCC_GetInviteTargetUsers(const code[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1807 | native | `native bool:DCC_UpdateInviteTargetUsers(const code[], const user_ids[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1809 | native | `native bool:DCC_AddInviteTargetUser(const code[], const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1811 | native | `native bool:DCC_RemoveInviteTargetUser(const code[], const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1814 | native | `native bool:DCC_BulkAddInviteTargetUsers(const code[], const user_ids[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1816 | native | `native bool:DCC_BulkDeleteInviteTargetUsers(const code[], const user_ids[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1820 | native | `native bool:DCC_GetInviteTargetUsersJobStatus(const code[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2901 | native | `native bool:DCC_ExecuteGitHubWebhookEx(const webhook_id[], const token[], const body_json[], const event_name[], bool:wait = false, const thread_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_webhook.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |

## interaction (76 native, 4 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 321 | native | `native DCC_Command:DCC_CreateCommand(const command_name[DCC_COMMAND_SIZE], const description[DCC_COMMAND_DESCRIPTION_SIZE], const callback[], bool:allow_everyone = true, DCC_Guild:guild = DCC_INVALID_GUILD);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×2, return:DCC_Command |
| 322 | native | `native DCC_DeleteCommand(DCC_Command:command);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | — |
| 323 | native | `native DCC_Option:DCC_AddCommandOption(const name[], const description[], DCC_CommandOptionType:type, bool:required = true, DCC_Option:parent_option = DCC_Option:0);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×2, return:DCC_Option |
| 326 | native | `native DCC_GetInteractionOptionCount(DCC_Interaction:interaction, &option_count);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 327 | native | `native DCC_GetInteractionOption(DCC_Interaction:interaction, offset, path[], value[], &DCC_CommandOptionType:type, path_size = sizeof path, value_size = sizeof value);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, string-out, default×2 |
| 328 | native | `native DCC_GetInteractionMentionCount(DCC_Interaction:interaction, &mentioned_user_count);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 329 | native | `native DCC_GetInteractionMention(DCC_Interaction:interaction, offset, &DCC_User:mentioned_user);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 330 | native | `native DCC_GetInteractionContent(DCC_Interaction:interaction, dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 331 | native | `native DCC_GetInteractionChannel(DCC_Interaction:interaction, &DCC_Channel:channel);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 332 | native | `native DCC_GetInteractionGuild(DCC_Interaction:interaction, &DCC_Guild:guild);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 333 | native | `native DCC_SendInteractionEmbed(DCC_Interaction:interaction, DCC_Embed:embed, const message[] = "", bool:ephemeral = false);` | natives.cpp | TERDAFTAR+FIXTURE | live-token | default×2 |
| 334 | native | `native DCC_SendInteractionMessage(DCC_Interaction:interaction, const message[] = "", bool:ephemeral = false);` | natives.cpp | TERDAFTAR+FIXTURE | live-token | default×2 |
| 335 | native | `native DCC_SendInteractionModal(DCC_Interaction:interaction, DCC_Modal:modal);` | natives.cpp | TERDAFTAR+FIXTURE | live-token | — |
| 338 | native | `native DCC_Component:DCC_CreateButton(const text[], DCC_ButtonStyle:style, const custom_id[], const url[] = "", bool:disabled = false, DCC_Emoji:emoji = DCC_Emoji:0);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×3, return:DCC_Component |
| 339 | native | `native DCC_Component:DCC_CreateSelectMenu(DCC_ComponentType:type, const custom_id[], const placeholder[] = "", min_values = 1, max_values = 1, bool:disabled = false);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×4, return:DCC_Component |
| 340 | native | `native bool:DCC_AddSelectMenuOption(DCC_Component:menu, const label[], const value[], const description[] = "", DCC_Emoji:emoji = DCC_Emoji:0, bool:is_default = false);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×3, return:bool |
| 341 | native | `native DCC_Component:DCC_CreateTextInput(const custom_id[], DCC_TextInputStyle:style, const label[], min_length = -1, max_length = -1, bool:required = true, const value[] = "", const placeholder[] = "");` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×5, return:DCC_Component |
| 342 | native | `native DCC_Component:DCC_CreateFileUpload(const custom_id[], min_values = 1, max_values = 1, bool:required = true);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×3, return:DCC_Component |
| 343 | native | `native DCC_ActionRow:DCC_CreateActionRow();` | natives.cpp | TERDAFTAR+FIXTURE | fixture | return:DCC_ActionRow |
| 344 | native | `native bool:DCC_AddComponentToActionRow(DCC_ActionRow:row, DCC_Component:component);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | return:bool |
| 347 | native | `native DCC_Modal:DCC_CreateModal(const title[], const custom_id[]);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | return:DCC_Modal |
| 348 | native | `native bool:DCC_AddModalInput(DCC_Modal:modal, const custom_id[], DCC_TextInputStyle:style, const label[], min_length = -1, max_length = -1, bool:required = true, const value[] = "", const placeholder[] = "");` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×5, return:bool |
| 352 | native | `native bool:DCC_AddModalComponent(DCC_Modal:modal, DCC_Component:component, const label[] = "", const description[] = "");` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×2, return:bool |
| 355 | native | `native DCC_GetInteractionMenuValue(DCC_Interaction:interaction, offset, dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 356 | native | `native DCC_GetInteractionMenuCount(DCC_Interaction:interaction, &count);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 357 | native | `native DCC_GetModalInputValue(DCC_Interaction:interaction, const custom_id[], dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 358 | native | `native DCC_GetModalSelectCount(DCC_Interaction:interaction, const custom_id[], &count);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 359 | native | `native DCC_GetModalSelectValue(DCC_Interaction:interaction, const custom_id[], offset, dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 360 | native | `native DCC_GetModalAttachmentCount(DCC_Interaction:interaction, const custom_id[], &count);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | ref×1 |
| 361 | native | `native DCC_GetModalAttachmentId(DCC_Interaction:interaction, const custom_id[], offset, dest[DCC_ID_SIZE], max_size = DCC_ID_SIZE);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 362 | native | `native DCC_GetModalAttachmentUrl(DCC_Interaction:interaction, const custom_id[], offset, dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 418 | forward | `forward DCC_OnInteraction(DCC_Interaction:interaction, DCC_User:user, DCC_InteractionType:type, const custom_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 1916 | native | `native bool:DCC_FetchApplicationCommands(const guild_id[] = "", bool:with_localizations = false, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1925 | native | `native bool:DCC_CreateApplicationCommand(const command_json[], const guild_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1927 | native | `native bool:DCC_FetchApplicationCommand(const command_id[], const guild_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1929 | native | `native bool:DCC_EditApplicationCommand(const command_id[], const command_json[], const guild_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1931 | native | `native bool:DCC_DeleteApplicationCommand(const command_id[], const guild_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1936 | native | `native bool:DCC_BulkOverwriteApplicationCommands(const commands_json[], const guild_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1941 | native | `native bool:DCC_FetchGuildCommandPermissions(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1943 | native | `native bool:DCC_FetchApplicationCommandPermissions(const guild_id[], const command_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1950 | native | `native bool:DCC_EditApplicationCommandPermissions(const guild_id[], const command_id[], const permissions_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1953 | native | `native bool:DCC_BulkEditGuildCommandPermissions(const guild_id[], const permissions_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1961 | native | `native bool:DCC_CreateInteractionResponse(DCC_Interaction:interaction, response_type, const data_json[] = "", bool:with_response = false, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 1965 | native | `native bool:DCC_DeferInteractionResponse(DCC_Interaction:interaction, bool:ephemeral = false, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1967 | native | `native bool:DCC_DeferInteractionUpdate(DCC_Interaction:interaction, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1970 | native | `native bool:DCC_UpdateInteractionMessage(DCC_Interaction:interaction, const data_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1974 | native | `native bool:DCC_SendInteractionAutocomplete(DCC_Interaction:interaction, const choices_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | live-token | varargs, default×2, return:bool |
| 1977 | native | `native bool:DCC_SendInteractionModalJson(DCC_Interaction:interaction, const modal_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | live-token | varargs, default×2, return:bool |
| 1981 | native | `native bool:DCC_GetOriginalInteractionResponse(DCC_Interaction:interaction, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1986 | native | `native bool:DCC_EditOriginalInteractionResponse(DCC_Interaction:interaction, const data_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1988 | native | `native bool:DCC_DeleteOriginalInteractionResponse(DCC_Interaction:interaction, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1996 | native | `native bool:DCC_CreateInteractionFollowup(DCC_Interaction:interaction, const data_json[], bool:wait = false, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 1998 | native | `native bool:DCC_GetInteractionFollowup(DCC_Interaction:interaction, const message_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1999 | native | `native bool:DCC_EditInteractionFollowup(DCC_Interaction:interaction, const message_id[], const data_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2000 | native | `native bool:DCC_DeleteInteractionFollowup(DCC_Interaction:interaction, const message_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2005 | native | `native bool:DCC_GetInteractionType(DCC_Interaction:interaction, &DCC_InteractionType:type);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2007 | native | `native bool:DCC_GetInteractionId(DCC_Interaction:interaction, dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2011 | native | `native bool:DCC_GetInteractionFocusedOption(DCC_Interaction:interaction, path[], value[], &DCC_CommandOptionType:type, path_size = sizeof path, value_size = sizeof value);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, string-out, default×2, return:bool |
| 2024 | native | `native bool:DCC_BuildTextDisplayComponent(const content[], dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2025 | native | `native bool:DCC_BuildSeparatorComponent(bool:divider = true, spacing = DCC_SEPARATOR_SPACING_SMALL, dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2026 | native | `native bool:DCC_BuildThumbnailComponent(const url[], const description[] = "", bool:spoiler = false, dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2029 | native | `native bool:DCC_BuildMediaGalleryComponent(const items_json[], dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2031 | native | `native bool:DCC_BuildFileComponent(const url[], bool:spoiler = false, dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×2, return:bool |
| 2034 | native | `native bool:DCC_BuildSectionComponent(const components_json[], const accessory_json[], dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2037 | native | `native bool:DCC_BuildContainerComponent(const components_json[], accent_color = -1, bool:spoiler = false, dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2045 | forward | `forward DCC_OnAutocomplete(DCC_Interaction:interaction, DCC_User:user, const command_name[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2049 | forward | `forward DCC_OnApplicationCommandPermissionsUpdate(const command_id[], const guild_id[], const permissions_json[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2698 | native | `native bool:DCC_GetInteractionLocale(DCC_Interaction:interaction, locale[], guild_locale[], locale_size = sizeof locale, guild_locale_size = sizeof guild_locale);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | default×2, return:bool |
| 2705 | native | `native bool:DCC_GetInteractionResolved(DCC_Interaction:interaction, const kind[], const id[], dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2707 | native | `native bool:DCC_GetInteractionEntitlements(DCC_Interaction:interaction, dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2711 | native | `native bool:DCC_GetInteractionAuthorizingOwners(DCC_Interaction:interaction, dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2716 | native | `native bool:DCC_SetAutoDeferCommands(bool:enabled);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | return:bool |
| 2717 | native | `native bool:DCC_GetAutoDeferCommands();` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | return:bool |
| 2913 | native | `native bool:DCC_ModifyApplicationCommandPermissionsEx(const guild_id[], const command_id[], const permissions_json[], const bearer_token[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2914 | native | `native bool:DCC_ModifyGuildApplicationCommandPermissionsEx(const guild_id[], const permissions_json[], const bearer_token[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2922 | native | `native bool:DCC_BuildAutocompleteChoice(const name[], const value[], dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2923 | native | `native bool:DCC_BuildAutocompleteChoiceInt(const name[], value, dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2936 | native | `native bool:DCC_GetInteractionDataJson(DCC_Interaction:interaction, dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 2942 | native | `native bool:DCC_GetInteractionCommandJson(DCC_Interaction:interaction, dest[], max_size = sizeof dest);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 3020 | forward | `forward DCC_OnInteractionCreate(DCC_Interaction:interaction, DCC_User:user, type, const command_name[]);` | — | TERDAFTAR+FIXTURE | fixture | — |

## automod (5 native, 4 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 2157 | native | `native bool:DCC_FetchAutoModRules(const guild_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2158 | native | `native bool:DCC_FetchAutoModRule(const guild_id[], const rule_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2182 | native | `native bool:DCC_CreateAutoModRule(const guild_id[], const name[], event_type, trigger_type, const trigger_metadata_json[], const actions_json[], bool:enabled = false, const exempt_roles[] = "", const exempt_channels[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 2188 | native | `native bool:DCC_ModifyAutoModRule(const guild_id[], const rule_id[], const name[] = "", event_type = -1, const trigger_metadata_json[] = "", const actions_json[] = "", enabled = -1, const exempt_roles[] = "", const exempt_channels[] = "", const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×10, return:bool |
| 2189 | native | `native bool:DCC_DeleteAutoModRule(const guild_id[], const rule_id[], const audit_reason[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2324 | forward | `forward DCC_OnAutoModerationRuleCreate(const guild_id[], const rule_id[], const name[], event_type, trigger_type, bool:enabled, const creator_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2325 | forward | `forward DCC_OnAutoModerationRuleUpdate(const guild_id[], const rule_id[], const name[], event_type, trigger_type, bool:enabled, const creator_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2326 | forward | `forward DCC_OnAutoModerationRuleDelete(const guild_id[], const rule_id[], const name[], event_type, trigger_type, bool:enabled, const creator_id[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2332 | forward | `forward DCC_OnAutoModerationActionExecution(const guild_id[], const rule_id[], rule_trigger_type, const user_id[], const channel_id[], const message_id[], const alert_system_message_id[], const content[], const matched_keyword[], const matched_content[], action_type);` | — | TERDAFTAR+FIXTURE | fixture | — |

## application (26 native, 6 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 1400 | native | `native bool:DCC_GetApplicationRoleConnection(const application_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1403 | native | `native bool:DCC_UpdateApplicationRoleConnection(const application_id[], const options_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 1404 | native | `native bool:DCC_DeleteApplicationRoleConnection(const application_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_member.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2221 | native | `native bool:DCC_FetchCurrentApplication(const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2231 | native | `native bool:DCC_ModifyCurrentApplication(const description[] = "", const icon[] = "", const cover_image[] = "", const interactions_endpoint_url[] = "", const role_connections_verification_url[] = "", const custom_install_url[] = "", const tags[] = "", const install_params_json[] = "", const integration_types_config_json[] = "", flags = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×12, return:bool |
| 2234 | native | `native bool:DCC_FetchApplicationActivityInstance(const instance_id[], const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2238 | native | `native bool:DCC_FetchApplicationSkus(const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2243 | native | `native bool:DCC_FetchApplicationEntitlements(const application_id[] = "", const user_id[] = "", const sku_ids[] = "", const before_id[] = "", const after_id[] = "", limit = 100, const guild_id[] = "", exclude_ended = -1, exclude_deleted = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×11, return:bool |
| 2244 | native | `native bool:DCC_FetchApplicationEntitlement(const entitlement_id[], const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2248 | native | `native bool:DCC_CreateTestEntitlement(const sku_id[], const owner_id[], owner_type, const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2250 | native | `native bool:DCC_DeleteTestEntitlement(const entitlement_id[], const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2252 | native | `native bool:DCC_ConsumeEntitlement(const entitlement_id[], const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2254 | native | `native bool:DCC_FetchSkuSubscriptions(const sku_id[], const before_id[] = "", const after_id[] = "", limit = 100, const user_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×6, return:bool |
| 2255 | native | `native bool:DCC_FetchSkuSubscription(const sku_id[], const subscription_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2349 | forward | `forward DCC_OnEntitlementCreate(const entitlement_id[], const sku_id[], const application_id[], const user_id[], const guild_id[], type, bool:deleted, bool:consumed, const starts_at[], const ends_at[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2350 | forward | `forward DCC_OnEntitlementUpdate(const entitlement_id[], const sku_id[], const application_id[], const user_id[], const guild_id[], type, bool:deleted, bool:consumed, const starts_at[], const ends_at[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2351 | forward | `forward DCC_OnEntitlementDelete(const entitlement_id[], const sku_id[], const application_id[], const user_id[], const guild_id[], type, bool:deleted, bool:consumed, const starts_at[], const ends_at[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2356 | forward | `forward DCC_OnSubscriptionCreate(const subscription_id[], const user_id[], const sku_ids[], const entitlement_ids[], status, const current_period_start[], const current_period_end[], const canceled_at[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2357 | forward | `forward DCC_OnSubscriptionUpdate(const subscription_id[], const user_id[], const sku_ids[], const entitlement_ids[], status, const current_period_start[], const current_period_end[], const canceled_at[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2358 | forward | `forward DCC_OnSubscriptionDelete(const subscription_id[], const user_id[], const sku_ids[], const entitlement_ids[], status, const current_period_start[], const current_period_end[], const canceled_at[]);` | — | TERDAFTAR+FIXTURE | fixture | — |
| 2382 | native | `native bool:DCC_FetchApplicationIdentitiesByExternalId(const provider_type[], const provider_issued_user_id[], const provider_id[] = "", const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_application.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 2386 | native | `native bool:DCC_FetchApplicationIdentityProfile(const user_id[], const provider_issued_user_id[], const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_application.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2402 | native | `native bool:DCC_UpdateApplicationIdentityProfile(const user_id[], const provider_issued_user_id[], const username[] = "", const data_json[] = "", const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_application.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 2406 | native | `native bool:DCC_FetchUserApplicationIdentities(const user_id[], const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_application.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2411 | native | `native bool:DCC_DeleteApplicationIdentity(const user_id[], const provider_type[], const provider_issued_user_id[], const provider_id[] = "", const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_application.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 2416 | native | `native bool:DCC_FetchApplicationRoleConnectionMetadata(const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_application.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2429 | native | `native bool:DCC_UpdateApplicationRoleConnectionMetadata(const metadata_json[], const application_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_application.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2434 | native | `native bool:DCC_FetchOAuth2CurrentApplication(const callback[] = "", const format[] = "", {Float, _}:...);` | natives_application.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2446 | native | `native bool:DCC_ModifyCurrentApplicationEventWebhooks(const event_webhooks_url[] = "", event_webhooks_status = -1, const event_webhooks_types[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_application.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 2653 | native | `native bool:DCC_GetApplicationIconCdnUrl(const application_id[], const icon_hash[], const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2654 | native | `native bool:DCC_GetApplicationCoverCdnUrl(const application_id[], const cover_hash[], const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |
| 2655 | native | `native bool:DCC_GetTeamIconCdnUrl(const team_id[], const icon_hash[], const format[] = "", size = 0, dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×3, return:bool |

## bot (12 native, 3 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 275 | native | `native DCC_BotPresenceStatus:DCC_GetBotPresenceStatus();` | natives.cpp | TERDAFTAR+FIXTURE | fixture | return:DCC_BotPresenceStatus |
| 277 | native | `native DCC_TriggerBotTypingIndicator(DCC_Channel:channel);` | natives.cpp | TERDAFTAR+FIXTURE | live-token | — |
| 278 | native | `native DCC_SetBotNickname(DCC_Guild:guild, const nickname[]);` | natives.cpp | TERDAFTAR+FIXTURE | live-token | — |
| 285 | native | `native DCC_SetBotPresenceStatus(DCC_BotPresenceStatus:status);` | natives.cpp | TERDAFTAR+FIXTURE | live-token | — |
| 286 | native | `native DCC_SetBotActivity(const name[]);` | natives.cpp | TERDAFTAR+FIXTURE | live-token | — |
| 2450 | native | `native bool:DCC_FetchGateway(const callback[] = "", const format[] = "", {Float, _}:...);` | natives_application.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2457 | native | `native bool:DCC_FetchGatewayBot(const callback[] = "", const format[] = "", {Float, _}:...);` | natives_application.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2746 | native | `native bool:DCC_SetBotActivityEx(type, const name[], const state_text[] = "", const url[] = "", const emoji_name[] = "", const emoji_id[] = "", start_ts = 0, end_ts = 0, status = -1);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | live-token | default×7, return:bool |
| 2751 | forward | `forward DCC_OnReady(const session_id[], const resume_gateway_url[], const application_id[]);` | — | TERDAFTAR+FIXTURE | live-token | — |
| 2753 | forward | `forward DCC_OnResumed();` | — | TERDAFTAR+FIXTURE | live-token | — |
| 2758 | forward | `forward DCC_OnRateLimited(opcode, Float:retry_after, const guild_id[]);` | — | TERDAFTAR+FIXTURE | live-token | Float |
| 2949 | native | `native bool:DCC_GetBotApplicationFlags(&flags);` | natives_interaction.cpp | TERDAFTAR+FIXTURE | fixture | ref×1, return:bool |
| 2976 | native | `native bool:DCC_SetBotPresenceJson(const presence_json[]);` | natives_member.cpp | TERDAFTAR+FIXTURE | live-token | return:bool |
| 2987 | native | `native bool:DCC_SetBotActivityFull(type, const name[], const state_text[] = "", const details[] = "", const url[] = "", const emoji_name[] = "", const emoji_id[] = "", start_ts = 0, end_ts = 0, const large_image[] = "", const large_text[] = "", const small_image[] = "", const small_text[] = "", const party_id[] = "", party_current = -1, party_max = -1, const secret_join[] = "", const secret_spectate[] = "", const secret_match[] = "", const button1_label[] = "", const button1_url[] = "", const button2_label[] = "", const button2_url[] = "", flags = 0, bool:instance = false, const application_id[] = "", status = -1);` | natives_member.cpp | TERDAFTAR+FIXTURE | live-token | default×25, return:bool |
| 3003 | native | `native bool:DCC_GetShardInfo(&shard_id, &shard_count);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×2, return:bool |

## misc (38 native, 0 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 294 | native | `native DCC_EscapeMarkdown(const src[], dest[], max_size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1 |
| 297 | native | `native DCC_Embed:DCC_CreateEmbed(const title[] = "", const description[] = "", const url[] = "", const timestamp[] = "", color = 0, const footer_text[] = "", const footer_icon_url[] = "", const thumbnail_url[] = "", const image_url[] = "");` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×9, return:DCC_Embed |
| 298 | native | `native DCC_DeleteEmbed(DCC_Embed:embed);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | — |
| 300 | native | `native DCC_AddEmbedField(DCC_Embed:embed, const name[], const value[], bool:inline = false);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×1 |
| 301 | native | `native DCC_SetEmbedTitle(DCC_Embed:embed, const title[]);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | — |
| 302 | native | `native DCC_SetEmbedDescription(DCC_Embed:embed, const description[]);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | — |
| 303 | native | `native DCC_SetEmbedUrl(DCC_Embed:embed, const url[]);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | — |
| 304 | native | `native DCC_SetEmbedTimestamp(DCC_Embed:embed, const timestamp[]);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | — |
| 305 | native | `native DCC_SetEmbedColor(DCC_Embed:embed, color);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | — |
| 306 | native | `native DCC_SetEmbedColour(DCC_Embed:embed, colour) = DCC_SetEmbedColor;` | natives.cpp (alias) | TERDAFTAR+FIXTURE | fixture | alias→DCC_SetEmbedColor |
| 307 | native | `native DCC_SetEmbedFooter(DCC_Embed:embed, const footer_text[], const footer_icon_url[] = "");` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×1 |
| 308 | native | `native DCC_SetEmbedThumbnail(DCC_Embed:embed, const thumbnail_url[]);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | — |
| 309 | native | `native DCC_SetEmbedImage(DCC_Embed:embed, const image_url[]);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | — |
| 1421 | native | `native bool:DCC_PermissionHas(const permissions[], permission_low, permission_high);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | return:bool |
| 1422 | native | `native bool:DCC_PermissionHasAny(const permissions[], permission_low, permission_high);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | return:bool |
| 1423 | native | `native bool:DCC_PermissionsToString(permission_low, permission_high, dest[], max_size = sizeof dest);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 1424 | native | `native bool:DCC_PermissionsFromString(const permissions[], &permission_low, &permission_high);` | natives_member.cpp | TERDAFTAR+FIXTURE | fixture | ref×2, return:bool |
| 2269 | native | `native bool:DCC_CreateLobby(const metadata_json[] = "", const members_json[] = "", idle_timeout_seconds = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 2272 | native | `native bool:DCC_CreateOrJoinLobby(const secret[], const lobby_metadata_json[] = "", const member_metadata_json[] = "", idle_timeout_seconds = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 2273 | native | `native bool:DCC_FetchLobby(const lobby_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2276 | native | `native bool:DCC_ModifyLobby(const lobby_id[], const metadata_json[] = "", const members_json[] = "", idle_timeout_seconds = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 2278 | native | `native bool:DCC_DeleteLobby(const lobby_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2283 | native | `native bool:DCC_LinkLobbyChannel(const lobby_id[], const channel_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2288 | native | `native bool:DCC_AddLobbyMember(const lobby_id[], const user_id[], const metadata_json[] = "", flags = -1, const additional_name[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 2290 | native | `native bool:DCC_RemoveLobbyMember(const lobby_id[], const user_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2293 | native | `native bool:DCC_LeaveLobby(const lobby_id[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2297 | native | `native bool:DCC_CreateLobbyInvite(const lobby_id[], const user_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2301 | native | `native bool:DCC_BulkUpdateLobbyMembers(const lobby_id[], const members_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2304 | native | `native bool:DCC_FetchLobbyMessages(const lobby_id[], limit = 50, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2307 | native | `native bool:DCC_SendLobbyMessage(const lobby_id[], const content[], const metadata_json[] = "", flags = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 2311 | native | `native bool:DCC_SetLobbyMessageModerationMetadata(const lobby_id[], const message_id[], const metadata_json[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2462 | native | `native bool:DCC_CreateOrJoinLobbyEx(const secret[], const bearer_token[], const lobby_metadata_json[] = "", const member_metadata_json[] = "", idle_timeout_seconds = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×5, return:bool |
| 2463 | native | `native bool:DCC_LinkLobbyChannelEx(const lobby_id[], const bearer_token[], const channel_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2464 | native | `native bool:DCC_LeaveLobbyEx(const lobby_id[], const bearer_token[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 2467 | native | `native bool:DCC_CreateLobbyInviteEx(const lobby_id[], const bearer_token[], const user_id[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2468 | native | `native bool:DCC_FetchLobbyMessagesEx(const lobby_id[], const bearer_token[], limit = 50, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 2469 | native | `native bool:DCC_SendLobbyMessageEx(const lobby_id[], const content[], const bearer_token[], const metadata_json[] = "", flags = -1, const callback[] = "", const format[] = "", {Float, _}:...);` | natives_automod.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 2660 | native | `native bool:DCC_GetAttachmentCdnUrl(const channel_id[], const attachment_id[], const filename[], const ex[] = "", const is[] = "", const hm[] = "", dest[], max_size = sizeof dest);` | natives_guild.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×4, return:bool |

## generic (10 native, 1 forward)

| Baris .inc | Jenis | Signature persis | Sumber C++ | Status port Rust | Cara uji | Catatan |
|---:|---|---|---|---|---|---|
| 384 | native | `native bool:DCC_SendRestRequest(const method[], const path[], const body[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×3, return:bool |
| 387 | native | `native bool:DCC_SendRestRequestEx(const method[], const path[], const body[], const audit_reason[], const callback[] = "", const format[] = "", {Float, _}:...);` | natives.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×2, return:bool |
| 395 | native | `native bool:DCC_UploadRestFile(const method[], const path[], const payload_json[], const file_path[], const filename[] = "", const content_type[] = "", const callback[] = "", const format[] = "", {Float, _}:...);` | natives.cpp | TERDAFTAR+FIXTURE | mock | varargs, default×4, return:bool |
| 409 | native | `native bool:DCC_JsonGetString(const json[], const path[], dest[], size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 410 | native | `native DCC_JsonGetInt(const json[], const path[], default_value = 0);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×1 |
| 411 | native | `native Float:DCC_JsonGetFloat(const json[], const path[], Float:default_value = 0.0);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | Float, default×1, return:Float |
| 412 | native | `native bool:DCC_JsonGetBool(const json[], const path[], bool:default_value = false);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×1, return:bool |
| 413 | native | `native bool:DCC_JsonHas(const json[], const path[]);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | return:bool |
| 414 | native | `native DCC_JsonArraySize(const json[], const path[] = "");` | natives.cpp | TERDAFTAR+FIXTURE | fixture | default×1 |
| 415 | native | `native bool:DCC_JsonGetRaw(const json[], const path[], dest[], size = sizeof dest);` | natives.cpp | TERDAFTAR+FIXTURE | fixture | string-out, default×1, return:bool |
| 426 | forward | `forward DCC_OnRawGatewayEvent(const event[], const payload[]);` | — | TERDAFTAR+FIXTURE | live-token | — |
