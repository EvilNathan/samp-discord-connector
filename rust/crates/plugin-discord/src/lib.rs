//! samp-discord-api ditulis ulang Rust (Fase 8 P2) di ABI plugin v1.
//! API Pawn persis plugin C++ Farhan: 574 native `DCC_` + 83 forward.
//! Gamemode lama jalan tanpa ubah `.pwn`/`.inc`.

pub mod cache;
pub mod ctx;
pub mod events;
pub mod gateway;
pub mod natives_bot;
pub mod natives_channel;
pub mod natives_guild;
pub mod natives_interaction;
pub mod natives_social;
pub mod rest;
pub mod transport;

use ctx::{Inner, Shared};
use samp_plugin_sdk::{Host, Plugin};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct DiscordPlugin {
    state: Option<Shared>,
}

impl Plugin for DiscordPlugin {
    fn name(&self) -> &'static str {
        "samp-discord-api"
    }

    fn version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    fn on_load(&mut self, host: &Host) -> Result<(), String> {
        let token = std::env::var("DCC_BOT_TOKEN")
            .ok()
            .filter(|t| !t.is_empty())
            .or_else(|| host.config_get("discord_bot_token"))
            .unwrap_or_default();
        let intents: u64 = std::env::var("DCC_BOT_INTENTS")
            .ok()
            .and_then(|v| v.parse().ok())
            .or_else(|| host.config_get("discord_bot_intents").and_then(|v| v.parse().ok()))
            .unwrap_or(53_608_447);
        let compress = host.config_get("discord_gateway_compress").as_deref() == Some("1");
        let raw = host.config_get("discord_raw_gateway_events").as_deref() == Some("1");
        let expose_voice = host.config_get("discord_expose_voice_token").as_deref() == Some("1");
        if host.config_get("discord_auto_defer_commands").as_deref() == Some("0") {
            natives_interaction::set_auto_defer_commands(false);
        }
        let mut inner = Inner::default();
        inner.token = token.clone();
        inner.intents = intents;
        inner.rest = Some(rest::RestClient::new(token.clone()));
        let state: Shared = Arc::new(Mutex::new(inner));
        natives_bot::register(host, &state)?;
        natives_channel::register(host, &state)?;
        natives_guild::register(host, &state);
        natives_social::register(host, &state)?;
        natives_interaction::register(host, &state)?;
        if token.is_empty() {
            host.log_warn("[discord] discord_bot_token kosong: native terdaftar, gateway tidak jalan");
        } else {
            transport::start(host.clone(), state.clone(), token, intents, compress, raw, expose_voice);
        }
        host.log_info("[discord] samp-discord-api Rust siap (574 native DCC_)");
        self.state = Some(state);
        Ok(())
    }
}

samp_plugin_sdk::export_plugin!(DiscordPlugin);
