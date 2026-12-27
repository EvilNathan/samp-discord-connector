# Discord connector — Rust rewrite

Discord bot connector plugin for SA-MP/open.mp (the original
maddinat0r API: 122 natives, 17 forwards), provided in Rust for the
samp-server-rust plugin ABI. The legacy API is an exact subset of
the samp-discord-api Rust crate (`plugin-discord`), so this crate is
a thin wrapper over it with the legacy include file in
`pawn/discord-connector.inc`. Existing Pawn scripts keep working.

Configure `discord_bot_token` in server.cfg or the `DCC_BOT_TOKEN`
environment variable. QA status and known limits: `QA-LEDGER.md`
(mock gateway/REST tested in plugin-discord; live bot token not yet
verified). Do not enable both `plugin-discord` and
`plugin-discord-connector` static features at once.

## Credits

Original samp-discord-connector by
[maddinat0r](https://github.com/maddinat0r/samp-discord-connector).
Licence: MIT (same as the original).
