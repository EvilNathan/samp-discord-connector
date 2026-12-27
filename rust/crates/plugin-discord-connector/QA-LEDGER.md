# QA Ledger — Discord connector (lama) Rust

Clean-room: dari `pawn/discord-connector.inc` versi lama
maddinat0r/samp-discord-connector (122 native termasuk 2 alias
Colour, 17 forward) + README repo asli (MIT). Source C++ tidak
dibaca. Ini BEDA dari samp-discord-api Farhan (crate plugin-discord,
574 native/83 forward).

Temuan: API lama adalah subset persis plugin-discord — 122/122 nama
native dan 17/17 forward ada di .inc plugin-discord (terbukti test
`subset_persis_plugin_discord`). Hanya 2 signature diperluas di
versi Farhan dengan parameter opsional di akhir
(`DCC_SendInteractionMessage/Embed` + `ephemeral=false`), .pwn lama
tetap kompatibel. Crate ini wrapper tipis di atas
`plugin_discord::DiscordPlugin` (gateway/REST/cache sama).

Verifikasi: `cargo test -p plugin-discord-connector --offline` —
3 test lulus (daftar 122/17 persis .inc, subset plugin-discord,
identitas wrapper). QA mock gateway/REST: crate plugin-discord
(105 test). Static feature `plugin-discord-connector` lulus
`cargo check -p samp-server`.

## BELUM / batas

- Token bot live BELUM TERBUKTI (gerbang Farhan), sama seperti
  plugin-discord.
- Feature `plugin-discord` + `plugin-discord-connector` bersamaan
  mendaftarkan native DCC_ dua kali — pilih salah satu.
- Cdylib crate ini memakai simbol init plugin-discord (nama plugin
  yang dilaporkan host "samp-discord-api"); jalur static melaporkan
  "discord-connector".
- Konfigurasi sama seperti asli: `discord_bot_token` server.cfg
  atau env `DCC_BOT_TOKEN`.
