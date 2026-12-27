//! Native domain interaction (76) + automod (5) + application (26)
//! = 107 native `DCC_`, port 1:1 dari plugin C++ Farhan
//! (`natives.cpp` bagian command/component/modal,
//! `natives_interaction.cpp`, `natives_automod.cpp`,
//! `natives_application.cpp`, plus `Command.cpp`/`Component.cpp`/
//! `Modal.cpp`/`CommandInteraction.cpp`).
//!
//! Kontrak `crate::ctx` (slice natives-A): `reg(host, name, sig,
//! state, closure)`, builder `Vec<Value>` handle = indeks + 1
//! (tombstone `Null`), `rest_async`/`rest_async_opts` dengan
//! callback Pawn `(status, body, extra...)`, `callback_extra`
//! untuk variadic (format `s`/`a`/`r` ditolak ABI cell, lihat
//! doc `ctx`). Action row disimpan di `components` yang sama
//! sebagai `{"type":1,"components":[...],"_children":[handle]}`
//! supaya domain message membaca `builder_get(&inner.components,
//! row)` siap kirim; `_children` menjaga JSON row tetap live.
//! Command tersimpan di `commands` sebagai payload Discord +
//! field privat `_callback`/`_guild_handle`/`_guild_id`/
//! `_snowflake_id`. Opsi pending `DCC_AddCommandOption` hidup di
//! statis file ini (namespace id sendiri, dikonsumsi
//! `DCC_CreateCommand` berikutnya, persis C++). Embed dihapus
//! sesudah `DCC_SendInteractionEmbed` (C++).
//!
use crate::ctx::{
    builder_delete, builder_get, builder_get_mut, builder_push, callback_extra, lock, reg,
    rest_async_opts, snowflake_ok, write_str, Inner, Shared,
};
use crate::rest::{Method, RequestOptions, RestResponse};
use samp_plugin_sdk::{Host, NativeCall};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Jumlah native yang didaftarkan [`register`].
pub const NATIVE_COUNT: usize = 107;

/// Nama 107 native domain ini, urut registrasi.
pub const NATIVE_NAMES: &[&str] = &[
    // interaction: command builder + getter cache (natives.cpp)
    "DCC_CreateCommand",
    "DCC_DeleteCommand",
    "DCC_AddCommandOption",
    "DCC_GetInteractionOptionCount",
    "DCC_GetInteractionOption",
    "DCC_GetInteractionMentionCount",
    "DCC_GetInteractionMention",
    "DCC_GetInteractionContent",
    "DCC_GetInteractionChannel",
    "DCC_GetInteractionGuild",
    "DCC_SendInteractionEmbed",
    "DCC_SendInteractionMessage",
    "DCC_SendInteractionModal",
    "DCC_CreateButton",
    "DCC_CreateSelectMenu",
    "DCC_AddSelectMenuOption",
    "DCC_CreateTextInput",
    "DCC_CreateFileUpload",
    "DCC_CreateActionRow",
    "DCC_AddComponentToActionRow",
    "DCC_CreateModal",
    "DCC_AddModalInput",
    "DCC_AddModalComponent",
    "DCC_GetInteractionMenuValue",
    "DCC_GetInteractionMenuCount",
    "DCC_GetModalInputValue",
    "DCC_GetModalSelectCount",
    "DCC_GetModalSelectValue",
    "DCC_GetModalAttachmentCount",
    "DCC_GetModalAttachmentId",
    "DCC_GetModalAttachmentUrl",
    // interaction: application commands + permissions (REST)
    "DCC_FetchApplicationCommands",
    "DCC_CreateApplicationCommand",
    "DCC_FetchApplicationCommand",
    "DCC_EditApplicationCommand",
    "DCC_DeleteApplicationCommand",
    "DCC_BulkOverwriteApplicationCommands",
    "DCC_FetchGuildCommandPermissions",
    "DCC_FetchApplicationCommandPermissions",
    "DCC_EditApplicationCommandPermissions",
    "DCC_BulkEditGuildCommandPermissions",
    // interaction: response / original / followup (REST)
    "DCC_CreateInteractionResponse",
    "DCC_DeferInteractionResponse",
    "DCC_DeferInteractionUpdate",
    "DCC_UpdateInteractionMessage",
    "DCC_SendInteractionAutocomplete",
    "DCC_SendInteractionModalJson",
    "DCC_GetOriginalInteractionResponse",
    "DCC_EditOriginalInteractionResponse",
    "DCC_DeleteOriginalInteractionResponse",
    "DCC_CreateInteractionFollowup",
    "DCC_GetInteractionFollowup",
    "DCC_EditInteractionFollowup",
    "DCC_DeleteInteractionFollowup",
    // interaction: getter + Components V2 builder
    "DCC_GetInteractionType",
    "DCC_GetInteractionId",
    "DCC_GetInteractionFocusedOption",
    "DCC_BuildTextDisplayComponent",
    "DCC_BuildSeparatorComponent",
    "DCC_BuildThumbnailComponent",
    "DCC_BuildMediaGalleryComponent",
    "DCC_BuildFileComponent",
    "DCC_BuildSectionComponent",
    "DCC_BuildContainerComponent",
    "DCC_GetInteractionLocale",
    "DCC_GetInteractionResolved",
    "DCC_GetInteractionEntitlements",
    "DCC_GetInteractionAuthorizingOwners",
    "DCC_SetAutoDeferCommands",
    "DCC_GetAutoDeferCommands",
    "DCC_ModifyApplicationCommandPermissionsEx",
    "DCC_ModifyGuildApplicationCommandPermissionsEx",
    "DCC_BuildAutocompleteChoice",
    "DCC_BuildAutocompleteChoiceInt",
    "DCC_GetInteractionDataJson",
    "DCC_GetInteractionCommandJson",
    // automod
    "DCC_FetchAutoModRules",
    "DCC_FetchAutoModRule",
    "DCC_CreateAutoModRule",
    "DCC_ModifyAutoModRule",
    "DCC_DeleteAutoModRule",
    // application
    "DCC_GetApplicationRoleConnection",
    "DCC_UpdateApplicationRoleConnection",
    "DCC_DeleteApplicationRoleConnection",
    "DCC_FetchCurrentApplication",
    "DCC_ModifyCurrentApplication",
    "DCC_FetchApplicationActivityInstance",
    "DCC_FetchApplicationSkus",
    "DCC_FetchApplicationEntitlements",
    "DCC_FetchApplicationEntitlement",
    "DCC_CreateTestEntitlement",
    "DCC_DeleteTestEntitlement",
    "DCC_ConsumeEntitlement",
    "DCC_FetchSkuSubscriptions",
    "DCC_FetchSkuSubscription",
    "DCC_FetchApplicationIdentitiesByExternalId",
    "DCC_FetchApplicationIdentityProfile",
    "DCC_UpdateApplicationIdentityProfile",
    "DCC_FetchUserApplicationIdentities",
    "DCC_DeleteApplicationIdentity",
    "DCC_FetchApplicationRoleConnectionMetadata",
    "DCC_UpdateApplicationRoleConnectionMetadata",
    "DCC_FetchOAuth2CurrentApplication",
    "DCC_ModifyCurrentApplicationEventWebhooks",
    "DCC_GetApplicationIconCdnUrl",
    "DCC_GetApplicationCoverCdnUrl",
    "DCC_GetTeamIconCdnUrl",
];

const MAX_JSON_PAYLOAD: usize = 64 * 1024;
const EPHEMERAL: i64 = 64;

/// Auto-defer command (default nyala, seperti C++). Gateway
/// membaca ini lewat [`auto_defer_commands`] sebelum dispatch
/// `DCC_OnInteraction` untuk interaction type 2.
static AUTO_DEFER: AtomicBool = AtomicBool::new(true);

pub fn auto_defer_commands() -> bool {
    AUTO_DEFER.load(Ordering::Relaxed)
}

pub fn set_auto_defer_commands(on: bool) {
    AUTO_DEFER.store(on, Ordering::Relaxed);
}

type Hook = Box<dyn Fn(&mut Inner, &RestResponse) + Send + Sync>;

/// REST async: callback Pawn di `cb_idx` (format `cb_idx + 1`,
/// variadic sesudahnya), `None` = tanpa callback. `audit_reason`
/// dan `bearer` saling eksklusif di semua pemakai.
#[allow(clippy::too_many_arguments)]
fn rest(
    call: &mut NativeCall,
    state: &Shared,
    method: Method,
    path: String,
    body: Option<Value>,
    audit_reason: Option<String>,
    bearer: Option<String>,
    cb_idx: Option<usize>,
    hook: Option<Hook>,
) -> i32 {
    let (callback, format, extra) = match cb_idx {
        Some(idx) => {
            let callback = call.string(idx);
            let format = call.string(idx + 1);
            let Some(extra) = callback_extra(call, idx + 2, &format) else {
                return 0;
            };
            (callback, format, extra)
        }
        None => (String::new(), String::new(), Vec::new()),
    };
    let mut options = RequestOptions::default();
    if let Some(token) = bearer {
        options = options.bearer(token);
    } else if let Some(reason) = audit_reason {
        options = options.audit_reason(reason);
    }
    rest_async_opts(
        &call.host(),
        state,
        method,
        path,
        body,
        callback,
        format,
        extra,
        options,
        move |inner, response| {
            if let Some(hook) = &hook {
                hook(inner, response);
            }
        },
    )
}

fn has_control(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7f)
}

/// Teks 1..=max byte tanpa control char (ValidateText C++).
fn text_ok(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !has_control(s)
}

fn audit_ok(s: &str) -> bool {
    s.len() <= 512 && !has_control(s)
}

fn bearer_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 512
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
        })
}

fn https_url_ok(s: &str) -> bool {
    s.len() <= 2048
        && s.starts_with("https://")
        && s.len() > 8
        && !s
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || b == b'"' || b == b'\\')
}

fn image_data_uri_ok(s: &str) -> bool {
    // data:image/png;base64,... / jpeg / gif (ValidateImageDataUri).
    let Some(rest) = s.strip_prefix("data:image/") else {
        return false;
    };
    let Some((kind, data)) = rest.split_once(";base64,") else {
        return false;
    };
    matches!(kind, "png" | "jpeg" | "gif")
        && !data.is_empty()
        && data.len() <= 1024 * 1024
        && data
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

/// Parse payload JSON Pawn: shape "object"/"array", cap 64 KiB.
/// `allow_empty` -> `Some(Value::Null)` untuk string kosong.
fn parse_json(text: &str, shape: &str, allow_empty: bool) -> Option<Value> {
    if text.is_empty() {
        return if allow_empty { Some(Value::Null) } else { None };
    }
    if text.len() > MAX_JSON_PAYLOAD {
        return None;
    }
    let v: Value = serde_json::from_str(text).ok()?;
    let ok = if shape == "array" {
        v.is_array()
    } else {
        v.is_object()
    };
    ok.then_some(v)
}

/// CSV snowflake (spasi di-trim, entri kosong = error).
fn snowflake_csv(text: &str, min: usize, max: usize) -> Option<Vec<String>> {
    if text.is_empty() {
        return (min == 0).then(Vec::new);
    }
    let mut out = Vec::new();
    for part in text.split(',') {
        let part = part.trim();
        if !snowflake_ok(part) {
            return None;
        }
        out.push(part.to_string());
    }
    (out.len() >= min && out.len() <= max).then_some(out)
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Application id bot sendiri (READY), `None` bila belum tahu.
fn own_app_id(inner: &Inner) -> Option<String> {
    if snowflake_ok(&inner.application_id) {
        Some(inner.application_id.clone())
    } else if snowflake_ok(&inner.cache.application_id) {
        Some(inner.cache.application_id.clone())
    } else {
        None
    }
}

/// `given` kosong = application bot sendiri.
fn resolve_app_id(inner: &Inner, given: &str) -> Option<String> {
    if given.is_empty() {
        own_app_id(inner)
    } else if snowflake_ok(given) {
        Some(given.to_string())
    } else {
        None
    }
}

fn commands_path(app_id: &str, guild_id: &str, command_id: &str) -> String {
    let mut path = format!("/applications/{app_id}");
    if !guild_id.is_empty() {
        path += &format!("/guilds/{guild_id}");
    }
    path += "/commands";
    if !command_id.is_empty() {
        path += &format!("/{command_id}");
    }
    path
}

/// Validasi ringan objek application command (ValidateCommandObject).
fn command_object_ok(command: &Value) -> bool {
    let Some(obj) = command.as_object() else {
        return false;
    };
    if let Some(t) = obj.get("type") {
        match t.as_i64() {
            Some(1..=3) => {}
            _ => return false,
        }
    }
    if let Some(name) = obj.get("name") {
        match name.as_str() {
            Some(n) if text_ok(n, 32) => {}
            _ => return false,
        }
    }
    if let Some(desc) = obj.get("description") {
        match desc.as_str() {
            Some(d) if d.len() <= 100 => {}
            _ => return false,
        }
    }
    if let Some(options) = obj.get("options") {
        match options.as_array() {
            Some(a) if a.len() <= 25 => {}
            _ => return false,
        }
    }
    true
}

fn permission_entry_ok(entry: &Value) -> bool {
    let Some(obj) = entry.as_object() else {
        return false;
    };
    matches!(obj.get("id").and_then(Value::as_str), Some(id) if snowflake_ok(id))
        && matches!(obj.get("type").and_then(Value::as_i64), Some(1..=3))
        && obj.get("permission").is_some_and(Value::is_boolean)
}

fn permissions_array_ok(permissions: &Value) -> bool {
    match permissions.as_array() {
        Some(a) => a.len() <= 100 && a.iter().all(permission_entry_ok),
        None => false,
    }
}

/// Opsi command pending (`DCC_AddCommandOption` sebelum
/// `DCC_CreateCommand`), namespace id sendiri seperti
/// `g_PendingCommandOptions` C++: id -> opsi + `_parent`.
static PENDING_OPTIONS: Mutex<Option<HashMap<i32, Value>>> = Mutex::new(None);
static NEXT_OPTION_ID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);

fn pending_options() -> std::sync::MutexGuard<'static, Option<HashMap<i32, Value>>> {
    PENDING_OPTIONS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tulis string-out; `size` = sel ukuran dari Pawn (<= 0 gagal).
fn write_out(call: &mut NativeCall, idx: usize, size: i32, s: &str) -> i32 {
    if size <= 0 {
        return 0;
    }
    write_str(call, idx, s);
    1
}

/// Tulis JSON-out: gagal (tanpa truncasi) bila dest kekecilan.
fn write_json_out(call: &mut NativeCall, idx: usize, size: i32, v: &Value) -> i32 {
    let text = v.to_string();
    if size <= 0 || text.len() + 1 > size as usize {
        return 0;
    }
    write_str(call, idx, &text);
    1
}

fn write_ref(call: &mut NativeCall, idx: usize, value: i32) -> i32 {
    if call.write_ref(idx, value) {
        1
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// Command builder (Command.cpp DumpToJson)
// ---------------------------------------------------------------------------

/// Payload POST application command persis `Command::DumpToJson`:
/// `default_member_permissions: "0"` hanya untuk command guild
/// yang tidak allow_everyone; `options` hanya bila non-kosong.
pub fn build_command_payload(
    name: &str,
    description: &str,
    allow_everyone: bool,
    guild: bool,
    options: Vec<Value>,
) -> Value {
    let mut payload = Map::new();
    payload.insert("name".into(), json!(name));
    payload.insert("description".into(), json!(description));
    if guild && !allow_everyone {
        payload.insert("default_member_permissions".into(), json!("0"));
    }
    if !options.is_empty() {
        payload.insert("options".into(), Value::Array(options));
    }
    Value::Object(payload)
}

/// Satu opsi command (DumpOptionToJson): type/name/description/
/// required + options anak bila ada.
fn option_payload(
    kind: i32,
    name: &str,
    description: &str,
    required: bool,
    children: Vec<Value>,
) -> Value {
    let mut option = Map::new();
    option.insert("type".into(), json!(kind));
    option.insert("name".into(), json!(name));
    option.insert("description".into(), json!(description));
    option.insert("required".into(), json!(required));
    if !children.is_empty() {
        option.insert("options".into(), Value::Array(children));
    }
    Value::Object(option)
}

/// Bangun pohon opsi pending dari akar `parent == 0`, urut id
/// menaik seperti map C++.
fn pending_options_tree(commands: &HashMap<i32, Value>) -> Vec<Value> {
    fn build(commands: &HashMap<i32, Value>, parent: i64) -> Vec<Value> {
        let mut ids: Vec<i32> = commands
            .keys()
            .copied()
            .filter(|k| {
                commands[k]
                    .get("_parent")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    == parent
            })
            .collect();
        ids.sort_unstable();
        ids.iter()
            .map(|k| {
                let o = &commands[k];
                option_payload(
                    o.get("type").and_then(Value::as_i64).unwrap_or(0) as i32,
                    o.get("name").and_then(Value::as_str).unwrap_or(""),
                    o.get("description").and_then(Value::as_str).unwrap_or(""),
                    o.get("required").and_then(Value::as_bool).unwrap_or(false),
                    build(commands, *k as i64),
                )
            })
            .collect()
    }
    build(commands, 0)
}

fn clear_pending_options() {
    if let Some(map) = pending_options().as_mut() {
        map.clear();
    }
}

/// Ambil pohon opsi pending sekaligus mengosongkannya.
fn take_pending_options() -> Vec<Value> {
    let mut guard = pending_options();
    let map = guard.get_or_insert_with(HashMap::new);
    let tree = pending_options_tree(map);
    map.clear();
    tree
}

/// Payload command tersimpan tanpa field privat `_…`.
fn stored_command_payload(stored: &Value) -> Value {
    let mut payload = stored.clone();
    if let Some(obj) = payload.as_object_mut() {
        obj.retain(|k, _| !k.starts_with('_'));
    }
    payload
}

/// Command builder yang belum punya snowflake Discord (mis. dibuat
/// sebelum READY): `(handle, path POST, payload)` untuk integrator
/// daftarkan ulang sesudah application id diketahui.
pub fn unregistered_commands(inner: &Inner) -> Vec<(i32, String, Value)> {
    let Some(app_id) = own_app_id(inner) else {
        return Vec::new();
    };
    inner
        .commands
        .iter()
        .enumerate()
        .filter(|(_, v)| !v.is_null())
        .filter(|(_, v)| {
            v.get("_snowflake_id")
                .and_then(Value::as_str)
                .is_none_or(|s| s.is_empty())
        })
        .map(|(index, v)| {
            let guild_id = v.get("_guild_id").and_then(Value::as_str).unwrap_or("");
            (
                index as i32 + 1,
                commands_path(&app_id, guild_id, ""),
                stored_command_payload(v),
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Component / modal builder (Component.cpp / Modal.cpp ToJson)
// ---------------------------------------------------------------------------

fn emoji_json(inner: &Inner, emoji_handle: i32) -> Option<Value> {
    if emoji_handle == 0 {
        return None;
    }
    let emoji = inner.cache.emoji(emoji_handle)?;
    if emoji.id.is_empty() {
        Some(json!({ "name": emoji.name }))
    } else {
        Some(json!({ "id": emoji.id }))
    }
}

/// JSON satu component builder di `components` (field privat
/// `_…` dibuang).
pub fn component_json(inner: &Inner, handle: i32) -> Option<Value> {
    let stored = builder_get(&inner.components, handle)?;
    if stored.get("type").is_none() {
        return None;
    }
    let mut value = stored.clone();
    if let Some(obj) = value.as_object_mut() {
        obj.retain(|k, _| !k.starts_with('_'));
    }
    Some(value)
}

/// JSON satu action row di `components`, children di-resolve
/// dari handle saat ini (live, seperti C++).
pub fn action_row_json(inner: &Inner, row: i32) -> Option<Value> {
    let stored = builder_get(&inner.components, row)?;
    if stored.get("type").and_then(Value::as_i64) != Some(1) {
        return None;
    }
    let children = stored.get("_children")?.as_array()?;
    let components: Vec<Value> = children
        .iter()
        .filter_map(|h| h.as_i64())
        .filter_map(|h| component_json(inner, h as i32))
        .collect();
    Some(json!({ "type": 1, "components": components }))
}

/// JSON modal builder (Modal::ToJson): text input tanpa label
/// wrapper -> action row; selain itu Label (type 18).
pub fn modal_json(inner: &Inner, handle: i32) -> Option<Value> {
    let stored = builder_get(&inner.modals, handle)?;
    let mut components = Vec::new();
    for row in stored.get("_rows")?.as_array()? {
        let comp_handle = row.get("component")?.as_i64()? as i32;
        let Some(comp) = component_json(inner, comp_handle) else {
            continue;
        };
        let label = row.get("label").and_then(Value::as_str).unwrap_or("");
        let description = row.get("description").and_then(Value::as_str).unwrap_or("");
        let kind = comp.get("type").and_then(Value::as_i64).unwrap_or(0);
        if kind == 4 && label.is_empty() {
            components.push(json!({ "type": 1, "components": [comp] }));
        } else {
            let mut wrapper = Map::new();
            wrapper.insert("type".into(), json!(18));
            wrapper.insert(
                "label".into(),
                json!(if label.is_empty() { "Field" } else { label }),
            );
            if !description.is_empty() {
                wrapper.insert("description".into(), json!(description));
            }
            wrapper.insert("component".into(), comp);
            components.push(Value::Object(wrapper));
        }
    }
    Some(json!({
        "title": stored.get("title").and_then(Value::as_str).unwrap_or(""),
        "custom_id": stored.get("custom_id").and_then(Value::as_str).unwrap_or(""),
        "components": components,
    }))
}

fn modal_valid(inner: &Inner, handle: i32) -> bool {
    let Some(stored) = builder_get(&inner.modals, handle) else {
        return false;
    };
    let title = stored.get("title").and_then(Value::as_str).unwrap_or("");
    let custom_id = stored
        .get("custom_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let rows = stored
        .get("_rows")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    !title.is_empty()
        && title.len() <= 45
        && !custom_id.is_empty()
        && custom_id.len() <= 100
        && (1..=5).contains(&rows)
}

// ---------------------------------------------------------------------------
// Interaction response helpers (CommandInteraction.cpp)
// ---------------------------------------------------------------------------

struct InteractionRef {
    snowflake: String,
    token: String,
    app_id: String,
    responded: bool,
}

fn interaction_ref(inner: &Inner, handle: i32) -> Option<InteractionRef> {
    let interaction = inner.cache.interaction(handle)?;
    if interaction.id.is_empty() || interaction.token.is_empty() {
        return None;
    }
    let app_id = if snowflake_ok(&interaction.application_id) {
        interaction.application_id.clone()
    } else {
        own_app_id(inner).unwrap_or_default()
    };
    Some(InteractionRef {
        snowflake: interaction.id.clone(),
        token: interaction.token.clone(),
        app_id,
        responded: interaction.responded,
    })
}

fn mark_responded(state: &Shared, handle: i32) {
    if let Some(interaction) = lock(state).cache.interaction_mut(handle) {
        interaction.responded = true;
    }
}

/// Initial response `POST /interactions/{id}/{token}/callback`
/// (QueueInitialResponse): menolak bila sudah ada respons awal.
#[allow(clippy::too_many_arguments)]
fn queue_initial_response(
    call: &mut NativeCall,
    state: &Shared,
    handle: i32,
    response_type: i32,
    data: Value,
    with_response: bool,
    cb_idx: Option<usize>,
) -> i32 {
    let Some(interaction) = interaction_ref(&lock(state), handle) else {
        return 0;
    };
    if interaction.responded {
        return 0;
    }
    let mut payload = Map::new();
    payload.insert("type".into(), json!(response_type));
    if !data.is_null() {
        payload.insert("data".into(), data);
    }
    let mut path = format!(
        "/interactions/{}/{}/callback",
        interaction.snowflake, interaction.token
    );
    if with_response {
        path += "?with_response=true";
    }
    let rc = rest(
        call,
        state,
        Method::Post,
        path,
        Some(Value::Object(payload)),
        None,
        None,
        cb_idx,
        None,
    );
    if rc != 0 {
        mark_responded(state, handle);
    }
    rc
}

/// `DCC_SendInteractionMessage`/`Embed`: belum responded -> type 4
/// initial response; sudah (termasuk auto-defer) -> PATCH
/// `@original`. Tanpa callback Pawn, seperti C++.
fn send_interaction_data(
    call: &mut NativeCall,
    state: &Shared,
    handle: i32,
    mut data: Map<String, Value>,
    ephemeral: bool,
) -> i32 {
    let Some(interaction) = interaction_ref(&lock(state), handle) else {
        return 0;
    };
    if ephemeral {
        data.insert("flags".into(), json!(EPHEMERAL));
    }
    if !interaction.responded {
        let payload = json!({ "type": 4, "data": Value::Object(data) });
        let path = format!(
            "/interactions/{}/{}/callback",
            interaction.snowflake, interaction.token
        );
        let rc = rest(
            call,
            state,
            Method::Post,
            path,
            Some(payload),
            None,
            None,
            None,
            None,
        );
        if rc != 0 {
            mark_responded(state, handle);
        }
        rc
    } else {
        if !snowflake_ok(&interaction.app_id) {
            return 0;
        }
        let path = format!(
            "/webhooks/{}/{}/messages/@original",
            interaction.app_id, interaction.token
        );
        rest(
            call,
            state,
            Method::Patch,
            path,
            Some(Value::Object(data)),
            None,
            None,
            None,
            None,
        )
    }
}

/// `/webhooks/{app}/{token}/messages/{message_id}` (original /
/// followup), callback di `cb_idx`.
#[allow(clippy::too_many_arguments)]
fn interaction_message_rest(
    call: &mut NativeCall,
    state: &Shared,
    handle: i32,
    message_id: &str,
    method: Method,
    body: Option<Value>,
    cb_idx: usize,
) -> i32 {
    let Some(interaction) = interaction_ref(&lock(state), handle) else {
        return 0;
    };
    if !snowflake_ok(&interaction.app_id) {
        return 0;
    }
    let path = format!(
        "/webhooks/{}/{}/messages/{}",
        interaction.app_id, interaction.token, message_id
    );
    rest(
        call,
        state,
        method,
        path,
        body,
        None,
        None,
        Some(cb_idx),
        None,
    )
}

/// Cari component modal-submit by custom_id (rekursif action row /
/// label wrapper), meniru FindModalSubmissionComponent.
fn find_modal_component<'a>(raw: &'a Value, custom_id: &str) -> Option<&'a Value> {
    fn walk<'a>(node: &'a Value, custom_id: &str) -> Option<&'a Value> {
        if node.get("custom_id").and_then(Value::as_str) == Some(custom_id) {
            return Some(node);
        }
        if let Some(children) = node.get("components").and_then(Value::as_array) {
            for child in children {
                if let Some(hit) = walk(child, custom_id) {
                    return Some(hit);
                }
            }
        }
        if let Some(child) = node.get("component") {
            if child.is_object() {
                return walk(child, custom_id);
            }
        }
        None
    }
    let rows = raw.get("data")?.get("components")?.as_array()?;
    rows.iter().find_map(|row| walk(row, custom_id))
}

fn modal_values(state: &Shared, handle: i32, custom_id: &str) -> Option<Vec<String>> {
    let inner = lock(state);
    let interaction = inner.cache.interaction(handle)?;
    let hit = find_modal_component(&interaction.raw, custom_id)?;
    let values = hit.get("values")?.as_array()?;
    Some(
        values
            .iter()
            .map(|v| v.as_str().unwrap_or("").to_string())
            .collect(),
    )
}

// ---------------------------------------------------------------------------
// Registrasi 107 native. Signature token ABI: i cell, s string
// masuk, S string keluar, r reference, v variadic (callback
// format + argumen ekstra). Urutan argumen persis .inc.
// ---------------------------------------------------------------------------

pub fn register(host: &Host, state: &Shared) -> Result<(), String> {
    // ---- Command builder -------------------------------------------
    // native DCC_Command:DCC_CreateCommand(const command_name[],
    //   const description[], const callback[],
    //   bool:allow_everyone = true, DCC_Guild:guild = INVALID)
    reg(host, "DCC_CreateCommand", "sssii", state, |call, state| {
        let name = call.string(0);
        let description = call.string(1);
        let callback = call.string(2);
        let allow_everyone = call.cell(3) != 0;
        let guild_handle = call.cell(4);
        let (handle, path, payload) = {
            let mut inner = lock(state);
            let guild_id = if guild_handle == 0 {
                String::new()
            } else {
                match inner.cache.guild(guild_handle) {
                    Some(guild) => guild.id.clone(),
                    None => return 0,
                }
            };
            // Command sama (nama + guild) sudah ada: update callback
            // saja, opsi pending diabaikan (C++).
            let existing = inner
                .commands
                .iter()
                .enumerate()
                .find(|(_, v)| {
                    !v.is_null()
                        && v.get("name").and_then(Value::as_str) == Some(name.as_str())
                        && v.get("_guild_handle").and_then(Value::as_i64)
                            == Some(guild_handle as i64)
                })
                .map(|(index, _)| index as i32 + 1);
            if let Some(handle) = existing {
                clear_pending_options();
                if let Some(obj) =
                    builder_get_mut(&mut inner.commands, handle).and_then(Value::as_object_mut)
                {
                    obj.insert("_callback".into(), json!(callback));
                }
                return handle;
            }
            let mut options = take_pending_options();
            if options.is_empty() {
                options.push(option_payload(
                    3,
                    "arguments",
                    "just type",
                    false,
                    Vec::new(),
                ));
            }
            let payload = build_command_payload(
                &name,
                &description,
                allow_everyone,
                guild_handle != 0,
                options,
            );
            let mut stored = payload.clone();
            if let Some(obj) = stored.as_object_mut() {
                obj.insert("_callback".into(), json!(callback));
                obj.insert("_guild_handle".into(), json!(guild_handle));
                obj.insert("_guild_id".into(), json!(guild_id));
                obj.insert("_snowflake_id".into(), json!(""));
            }
            let handle = builder_push(&mut inner.commands, stored);
            let path = own_app_id(&inner).map(|app_id| commands_path(&app_id, &guild_id, ""));
            (handle, path, payload)
        };
        // HandleNewCreation: POST sekarang bila application id
        // sudah diketahui; snowflake hasil disimpan hook.
        if let Some(path) = path {
            let hook: Hook = Box::new(move |inner, response| {
                if response.status / 100 != 2 {
                    return;
                }
                let Ok(parsed) = serde_json::from_str::<Value>(&response.body) else {
                    return;
                };
                let Some(id) = parsed.get("id").and_then(Value::as_str) else {
                    return;
                };
                if !snowflake_ok(id) {
                    return;
                }
                if let Some(obj) =
                    builder_get_mut(&mut inner.commands, handle).and_then(Value::as_object_mut)
                {
                    obj.insert("_snowflake_id".into(), json!(id));
                }
            });
            rest(
                call,
                state,
                Method::Post,
                path,
                Some(payload),
                None,
                None,
                None,
                Some(hook),
            );
        }
        handle
    })?;

    // native DCC_DeleteCommand(DCC_Command:command)
    reg(host, "DCC_DeleteCommand", "i", state, |call, state| {
        let handle = call.cell(0);
        let delete_path = {
            let mut inner = lock(state);
            let Some(stored) = builder_get(&inner.commands, handle).cloned() else {
                return 0;
            };
            builder_delete(&mut inner.commands, handle);
            let snowflake = stored
                .get("_snowflake_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let guild_id = stored
                .get("_guild_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if snowflake_ok(&snowflake) {
                own_app_id(&inner).map(|app_id| commands_path(&app_id, &guild_id, &snowflake))
            } else {
                None
            }
        };
        if let Some(path) = delete_path {
            rest(
                call,
                state,
                Method::Delete,
                path,
                None,
                None,
                None,
                None,
                None,
            );
        }
        1
    })?;

    // native DCC_Option:DCC_AddCommandOption(const name[],
    //   const description[], DCC_CommandOptionType:type,
    //   bool:required = true, DCC_Option:parent_option = 0)
    // Opsi pending: dikonsumsi DCC_CreateCommand berikutnya.
    reg(
        host,
        "DCC_AddCommandOption",
        "ssiii",
        state,
        |call, state| {
            let name = call.string(0);
            let description = call.string(1);
            let kind = call.cell(2);
            let mut required = call.cell(3) != 0;
            let parent = call.cell(4);
            if name.is_empty() || description.is_empty() || !(1..=11).contains(&kind) {
                return 0;
            }
            if kind == 1 || kind == 2 {
                required = false;
            }
            let _ = state;
            let mut guard = pending_options();
            let map = guard.get_or_insert_with(HashMap::new);
            if parent != 0 {
                let Some(parent_type) = map
                    .get(&parent)
                    .and_then(|v| v.get("type"))
                    .and_then(Value::as_i64)
                else {
                    return 0;
                };
                if parent_type == 2 && kind != 1 {
                    return 0;
                }
                if parent_type == 1 && (kind == 1 || kind == 2) {
                    return 0;
                }
            }
            let id = NEXT_OPTION_ID.fetch_add(1, Ordering::Relaxed);
            if id <= 0 {
                return 0;
            }
            map.insert(
                id,
                json!({
                    "type": kind, "name": name, "description": description,
                    "required": required, "_parent": parent,
                }),
            );
            id
        },
    )?;

    // ---- Getter interaction dari cache ------------------------------
    reg(
        host,
        "DCC_GetInteractionOptionCount",
        "ir",
        state,
        |call, state| {
            let count = {
                let inner = lock(state);
                match inner.cache.interaction(call.cell(0)) {
                    Some(i) => i.options.len() as i32,
                    None => return 0,
                }
            };
            write_ref(call, 1, count)
        },
    )?;

    // (interaction, offset, path[], value[], &type, path_size, value_size)
    reg(
        host,
        "DCC_GetInteractionOption",
        "iiSSrii",
        state,
        |call, state| {
            let offset = call.cell(1);
            let option = {
                let inner = lock(state);
                let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
                    return 0;
                };
                if offset < 0 {
                    return 0;
                }
                match interaction.options.get(offset as usize) {
                    Some(o) => (o.full_name.clone(), o.value.clone(), o.kind),
                    None => return 0,
                }
            };
            if write_out(call, 2, call.cell(5), &option.0) == 0
                || write_out(call, 3, call.cell(6), &option.1) == 0
            {
                return 0;
            }
            write_ref(call, 4, option.2)
        },
    )?;

    reg(
        host,
        "DCC_GetInteractionMentionCount",
        "ir",
        state,
        |call, state| {
            let count = {
                let inner = lock(state);
                match inner.cache.interaction(call.cell(0)) {
                    Some(i) => i.mentions.len() as i32,
                    None => return 0,
                }
            };
            write_ref(call, 1, count)
        },
    )?;

    reg(
        host,
        "DCC_GetInteractionMention",
        "iir",
        state,
        |call, state| {
            let offset = call.cell(1);
            let user = {
                let inner = lock(state);
                let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
                    return 0;
                };
                if offset < 0 {
                    return 0;
                }
                match interaction.mentions.get(offset as usize) {
                    Some(u) => *u,
                    None => return 0,
                }
            };
            write_ref(call, 2, user)
        },
    )?;

    reg(
        host,
        "DCC_GetInteractionContent",
        "iSi",
        state,
        |call, state| {
            let content = {
                let inner = lock(state);
                let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
                    return 0;
                };
                interaction
                    .options
                    .iter()
                    .find(|o| !o.value.is_empty())
                    .map(|o| o.value.clone())
                    .or_else(|| interaction.options.first().map(|o| o.full_name.clone()))
                    .unwrap_or_default()
            };
            write_out(call, 1, call.cell(2), &content)
        },
    )?;

    reg(
        host,
        "DCC_GetInteractionChannel",
        "ir",
        state,
        |call, state| {
            let channel = {
                let inner = lock(state);
                match inner.cache.interaction(call.cell(0)) {
                    Some(i) => i.channel,
                    None => return 0,
                }
            };
            write_ref(call, 1, channel)
        },
    )?;

    reg(
        host,
        "DCC_GetInteractionGuild",
        "ir",
        state,
        |call, state| {
            let guild = {
                let inner = lock(state);
                match inner.cache.interaction(call.cell(0)) {
                    Some(i) => i.guild,
                    None => return 0,
                }
            };
            write_ref(call, 1, guild)
        },
    )?;

    // ---- Kirim respons builder --------------------------------------
    // native DCC_SendInteractionEmbed(interaction, embed,
    //   const message[] = "", bool:ephemeral = false)
    reg(
        host,
        "DCC_SendInteractionEmbed",
        "iisi",
        state,
        |call, state| {
            let handle = call.cell(0);
            let embed_handle = call.cell(1);
            let message = call.string(2);
            let ephemeral = call.cell(3) != 0;
            if message.len() > 2000 {
                return 0;
            }
            let embed = {
                let mut inner = lock(state);
                if inner.cache.interaction(handle).is_none() {
                    return 0;
                }
                let Some(embed) = builder_get(&inner.embeds, embed_handle).cloned() else {
                    return 0;
                };
                builder_delete(&mut inner.embeds, embed_handle);
                embed
            };
            let mut data = Map::new();
            if !message.is_empty() {
                data.insert("content".into(), json!(message));
            }
            data.insert("embeds".into(), json!([embed]));
            send_interaction_data(call, state, handle, data, ephemeral)
        },
    )?;

    // native DCC_SendInteractionMessage(interaction,
    //   const message[] = "", bool:ephemeral = false)
    reg(
        host,
        "DCC_SendInteractionMessage",
        "isi",
        state,
        |call, state| {
            let message = call.string(1);
            if message.len() > 2000 {
                return 0;
            }
            let mut data = Map::new();
            if !message.is_empty() {
                data.insert("content".into(), json!(message));
            }
            send_interaction_data(call, state, call.cell(0), data, call.cell(2) != 0)
        },
    )?;

    // native DCC_SendInteractionModal(interaction, modal)
    reg(
        host,
        "DCC_SendInteractionModal",
        "ii",
        state,
        |call, state| {
            let modal = {
                let inner = lock(state);
                if !modal_valid(&inner, call.cell(1)) {
                    return 0;
                }
                match modal_json(&inner, call.cell(1)) {
                    Some(m) => m,
                    None => return 0,
                }
            };
            queue_initial_response(call, state, call.cell(0), 9, modal, false, None)
        },
    )?;

    // ---- Component builder ------------------------------------------
    // native DCC_Component:DCC_CreateButton(const text[], style,
    //   const custom_id[], const url[] = "", bool:disabled = false,
    //   DCC_Emoji:emoji = 0)
    reg(host, "DCC_CreateButton", "sisisi", state, |call, state| {
        let text = call.string(0);
        let style = call.cell(1);
        let custom_id = call.string(2);
        let url = call.string(3);
        let disabled = call.cell(4) != 0;
        if !(1..=5).contains(&style) {
            return 0;
        }
        let mut inner = lock(state);
        let mut button = Map::new();
        button.insert("type".into(), json!(2));
        button.insert("style".into(), json!(style));
        if disabled {
            button.insert("disabled".into(), json!(true));
        }
        if !text.is_empty() {
            button.insert("label".into(), json!(text));
        }
        if style == 5 {
            button.insert("url".into(), json!(url));
        } else {
            button.insert("custom_id".into(), json!(custom_id));
        }
        if let Some(emoji) = emoji_json(&inner, call.cell(5)) {
            button.insert("emoji".into(), emoji);
        }
        builder_push(&mut inner.components, Value::Object(button))
    })?;

    // native DCC_Component:DCC_CreateSelectMenu(type,
    //   const custom_id[], const placeholder[] = "",
    //   min_values = 1, max_values = 1, bool:disabled = false)
    reg(
        host,
        "DCC_CreateSelectMenu",
        "issiii",
        state,
        |call, state| {
            let kind = call.cell(0);
            if !(3..=8).contains(&kind) {
                return 0;
            }
            let mut menu = Map::new();
            menu.insert("type".into(), json!(kind));
            menu.insert("custom_id".into(), json!(call.string(1)));
            if call.cell(5) != 0 {
                menu.insert("disabled".into(), json!(true));
            }
            let placeholder = call.string(2);
            if !placeholder.is_empty() {
                menu.insert("placeholder".into(), json!(placeholder));
            }
            if call.cell(3) >= 0 {
                menu.insert("min_values".into(), json!(call.cell(3)));
            }
            if call.cell(4) >= 0 {
                menu.insert("max_values".into(), json!(call.cell(4)));
            }
            if kind == 3 {
                menu.insert("options".into(), json!([]));
            }
            let mut inner = lock(state);
            builder_push(&mut inner.components, Value::Object(menu))
        },
    )?;

    // native bool:DCC_AddSelectMenuOption(menu, const label[],
    //   const value[], const description[] = "", emoji = 0,
    //   bool:is_default = false)
    reg(
        host,
        "DCC_AddSelectMenuOption",
        "isssii",
        state,
        |call, state| {
            let mut inner = lock(state);
            let emoji = emoji_json(&inner, call.cell(4));
            let Some(menu) =
                builder_get_mut(&mut inner.components, call.cell(0)).and_then(Value::as_object_mut)
            else {
                return 0;
            };
            if menu.get("type").and_then(Value::as_i64) != Some(3) {
                return 0;
            }
            let Some(options) = menu.get_mut("options").and_then(Value::as_array_mut) else {
                return 0;
            };
            if options.len() >= 25 {
                return 0;
            }
            let mut option = Map::new();
            option.insert("label".into(), json!(call.string(1)));
            option.insert("value".into(), json!(call.string(2)));
            option.insert("default".into(), json!(call.cell(5) != 0));
            let description = call.string(3);
            if !description.is_empty() {
                option.insert("description".into(), json!(description));
            }
            if let Some(emoji) = emoji {
                option.insert("emoji".into(), emoji);
            }
            options.push(Value::Object(option));
            1
        },
    )?;

    // native DCC_Component:DCC_CreateTextInput(const custom_id[],
    //   style, const label[], min_length = -1, max_length = -1,
    //   bool:required = true, const value[] = "",
    //   const placeholder[] = "")
    reg(
        host,
        "DCC_CreateTextInput",
        "sisiiiss",
        state,
        |call, state| {
            let style = call.cell(1);
            if style != 1 && style != 2 {
                return 0;
            }
            let mut input = Map::new();
            input.insert("type".into(), json!(4));
            input.insert("custom_id".into(), json!(call.string(0)));
            input.insert("style".into(), json!(style));
            input.insert("required".into(), json!(call.cell(5) != 0));
            let label = call.string(2);
            if !label.is_empty() {
                input.insert("label".into(), json!(label));
            }
            if call.cell(3) >= 0 {
                input.insert("min_length".into(), json!(call.cell(3)));
            }
            if call.cell(4) >= 0 {
                input.insert("max_length".into(), json!(call.cell(4)));
            }
            let value = call.string(6);
            if !value.is_empty() {
                input.insert("value".into(), json!(value));
            }
            let placeholder = call.string(7);
            if !placeholder.is_empty() {
                input.insert("placeholder".into(), json!(placeholder));
            }
            let mut inner = lock(state);
            builder_push(&mut inner.components, Value::Object(input))
        },
    )?;

    // native DCC_Component:DCC_CreateFileUpload(const custom_id[],
    //   min_values = 1, max_values = 1, bool:required = true)
    reg(
        host,
        "DCC_CreateFileUpload",
        "siii",
        state,
        |call, state| {
            let mut upload = Map::new();
            upload.insert("type".into(), json!(19));
            upload.insert("custom_id".into(), json!(call.string(0)));
            upload.insert("required".into(), json!(call.cell(3) != 0));
            if call.cell(1) >= 0 {
                upload.insert("min_values".into(), json!(call.cell(1)));
            }
            if call.cell(2) >= 0 {
                upload.insert("max_values".into(), json!(call.cell(2)));
            }
            let mut inner = lock(state);
            builder_push(&mut inner.components, Value::Object(upload))
        },
    )?;

    reg(host, "DCC_CreateActionRow", "", state, |_call, state| {
        builder_push(
            &mut lock(state).components,
            json!({ "type": 1, "components": [], "_children": [] }),
        )
    })?;

    reg(
        host,
        "DCC_AddComponentToActionRow",
        "ii",
        state,
        |call, state| {
            let mut inner = lock(state);
            let kind = builder_get(&inner.components, call.cell(1))
                .and_then(|v| v.get("type"))
                .and_then(Value::as_i64);
            if !matches!(kind, Some(2..=8)) {
                return 0;
            }
            // Row harus action row; children + JSON siap kirim diperbarui
            // bersama supaya builder_get(row) selalu live.
            let is_row = builder_get(&inner.components, call.cell(0))
                .is_some_and(|v| v.get("type").and_then(Value::as_i64) == Some(1));
            if !is_row {
                return 0;
            }
            let mut children: Vec<i32> = builder_get(&inner.components, call.cell(0))
                .and_then(|v| v.get("_children"))
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|h| h.as_i64())
                        .map(|h| h as i32)
                        .collect()
                })
                .unwrap_or_default();
            children.push(call.cell(1));
            let components: Vec<Value> = children
                .iter()
                .filter_map(|h| component_json(&inner, *h))
                .collect();
            let Some(row) =
                builder_get_mut(&mut inner.components, call.cell(0)).and_then(Value::as_object_mut)
            else {
                return 0;
            };
            row.insert("_children".into(), json!(children));
            row.insert("components".into(), Value::Array(components));
            1
        },
    )?;

    // ---- Modal builder ----------------------------------------------
    reg(host, "DCC_CreateModal", "ss", state, |call, state| {
        builder_push(
            &mut lock(state).modals,
            json!({
                "title": call.string(0),
                "custom_id": call.string(1),
                "_rows": [],
            }),
        )
    })?;

    // native bool:DCC_AddModalInput(modal, const custom_id[], style,
    //   const label[], min_length = -1, max_length = -1,
    //   bool:required = true, const value[] = "",
    //   const placeholder[] = "")
    reg(
        host,
        "DCC_AddModalInput",
        "isisiiiss",
        state,
        |call, state| {
            let style = call.cell(2);
            if style != 1 && style != 2 {
                return 0;
            }
            let mut inner = lock(state);
            let rows = builder_get(&inner.modals, call.cell(0))
                .and_then(|v| v.get("_rows"))
                .and_then(Value::as_array)
                .map_or(usize::MAX, Vec::len);
            if rows >= 5 {
                return 0;
            }
            let mut input = Map::new();
            input.insert("type".into(), json!(4));
            input.insert("custom_id".into(), json!(call.string(1)));
            input.insert("style".into(), json!(style));
            input.insert("required".into(), json!(call.cell(6) != 0));
            let label = call.string(3);
            if !label.is_empty() {
                input.insert("label".into(), json!(label));
            }
            if call.cell(4) >= 0 {
                input.insert("min_length".into(), json!(call.cell(4)));
            }
            if call.cell(5) >= 0 {
                input.insert("max_length".into(), json!(call.cell(5)));
            }
            let value = call.string(7);
            if !value.is_empty() {
                input.insert("value".into(), json!(value));
            }
            let placeholder = call.string(8);
            if !placeholder.is_empty() {
                input.insert("placeholder".into(), json!(placeholder));
            }
            let comp_id = builder_push(&mut inner.components, Value::Object(input));
            let Some(rows) = builder_get_mut(&mut inner.modals, call.cell(0))
                .and_then(|v| v.get_mut("_rows"))
                .and_then(Value::as_array_mut)
            else {
                return 0;
            };
            rows.push(json!({ "component": comp_id, "label": "", "description": "" }));
            1
        },
    )?;

    // native bool:DCC_AddModalComponent(modal, component,
    //   const label[] = "", const description[] = "")
    reg(
        host,
        "DCC_AddModalComponent",
        "iiss",
        state,
        |call, state| {
            let mut inner = lock(state);
            let kind = builder_get(&inner.components, call.cell(1))
                .and_then(|v| v.get("type"))
                .and_then(Value::as_i64);
            if !matches!(kind, Some(3..=8) | Some(19)) {
                return 0;
            }
            let Some(rows) = builder_get_mut(&mut inner.modals, call.cell(0))
                .and_then(|v| v.get_mut("_rows"))
                .and_then(Value::as_array_mut)
            else {
                return 0;
            };
            if rows.len() >= 5 {
                return 0;
            }
            rows.push(json!({
                "component": call.cell(1),
                "label": call.string(2),
                "description": call.string(3),
            }));
            1
        },
    )?;

    // ---- Getter menu / modal submit ---------------------------------
    reg(
        host,
        "DCC_GetInteractionMenuValue",
        "iiSi",
        state,
        |call, state| {
            let offset = call.cell(1);
            let value = {
                let inner = lock(state);
                let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
                    return 0;
                };
                let Some(values) = interaction
                    .raw
                    .get("data")
                    .and_then(|d| d.get("values"))
                    .and_then(Value::as_array)
                else {
                    return 0;
                };
                if offset < 0 {
                    return 0;
                }
                match values.get(offset as usize).and_then(Value::as_str) {
                    Some(v) => v.to_string(),
                    None => return 0,
                }
            };
            write_out(call, 2, call.cell(3), &value)
        },
    )?;

    reg(
        host,
        "DCC_GetInteractionMenuCount",
        "ir",
        state,
        |call, state| {
            let count = {
                let inner = lock(state);
                let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
                    return 0;
                };
                match interaction
                    .raw
                    .get("data")
                    .and_then(|d| d.get("values"))
                    .and_then(Value::as_array)
                {
                    Some(values) => values.len() as i32,
                    None => return 0,
                }
            };
            write_ref(call, 1, count)
        },
    )?;

    reg(
        host,
        "DCC_GetModalInputValue",
        "isSi",
        state,
        |call, state| {
            let value = {
                let inner = lock(state);
                let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
                    return 0;
                };
                let Some(hit) = find_modal_component(&interaction.raw, &call.string(1)) else {
                    return 0;
                };
                match hit.get("value").and_then(Value::as_str) {
                    Some(v) => v.to_string(),
                    None => return 0,
                }
            };
            write_out(call, 2, call.cell(3), &value)
        },
    )?;

    reg(
        host,
        "DCC_GetModalSelectCount",
        "isr",
        state,
        |call, state| match modal_values(state, call.cell(0), &call.string(1)) {
            Some(values) => write_ref(call, 2, values.len() as i32),
            None => 0,
        },
    )?;

    reg(
        host,
        "DCC_GetModalSelectValue",
        "isiSi",
        state,
        |call, state| {
            let offset = call.cell(2);
            if offset < 0 {
                return 0;
            }
            match modal_values(state, call.cell(0), &call.string(1))
                .and_then(|values| values.get(offset as usize).cloned())
            {
                Some(value) => write_out(call, 3, call.cell(4), &value),
                _ => 0,
            }
        },
    )?;

    reg(
        host,
        "DCC_GetModalAttachmentCount",
        "isr",
        state,
        |call, state| match modal_values(state, call.cell(0), &call.string(1)) {
            Some(values) => write_ref(call, 2, values.len() as i32),
            None => 0,
        },
    )?;

    // (interaction, custom_id, offset, dest, max_size)
    reg(
        host,
        "DCC_GetModalAttachmentId",
        "isiSi",
        state,
        |call, state| match modal_attachment(
            state,
            call.cell(0),
            &call.string(1),
            call.cell(2),
            "id",
        ) {
            Some(value) => write_out(call, 3, call.cell(4), &value),
            None => 0,
        },
    )?;

    reg(
        host,
        "DCC_GetModalAttachmentUrl",
        "isiSi",
        state,
        |call, state| match modal_attachment(
            state,
            call.cell(0),
            &call.string(1),
            call.cell(2),
            "url",
        ) {
            Some(value) => write_out(call, 3, call.cell(4), &value),
            None => 0,
        },
    )?;

    // ---- Application commands REST ----------------------------------
    // Semua: guild_id "" = global. Callback (status, body, extra...).
    reg(
        host,
        "DCC_FetchApplicationCommands",
        "sissv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            if !guild_id.is_empty() && !snowflake_ok(&guild_id) {
                return 0;
            }
            let Some(app_id) = own_app_id(&lock(state)) else {
                return 0;
            };
            let mut path = commands_path(&app_id, &guild_id, "");
            if call.cell(1) != 0 {
                path += "?with_localizations=true";
            }
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_CreateApplicationCommand",
        "ssssv",
        state,
        |call, state| {
            let guild_id = call.string(1);
            let Some(command) = parse_json(&call.string(0), "object", false) else {
                return 0;
            };
            if !command_object_ok(&command) || command.get("name").is_none() {
                return 0;
            }
            if !guild_id.is_empty() && !snowflake_ok(&guild_id) {
                return 0;
            }
            let Some(app_id) = own_app_id(&lock(state)) else {
                return 0;
            };
            let path = commands_path(&app_id, &guild_id, "");
            rest(
                call,
                state,
                Method::Post,
                path,
                Some(command),
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchApplicationCommand",
        "ssssv",
        state,
        |call, state| {
            let command_id = call.string(0);
            let guild_id = call.string(1);
            if !snowflake_ok(&command_id) || (!guild_id.is_empty() && !snowflake_ok(&guild_id)) {
                return 0;
            }
            let Some(app_id) = own_app_id(&lock(state)) else {
                return 0;
            };
            let path = commands_path(&app_id, &guild_id, &command_id);
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_EditApplicationCommand",
        "sssssv",
        state,
        |call, state| {
            let command_id = call.string(0);
            let guild_id = call.string(2);
            let Some(command) = parse_json(&call.string(1), "object", false) else {
                return 0;
            };
            if !snowflake_ok(&command_id)
                || !command_object_ok(&command)
                || command.as_object().is_none_or(Map::is_empty)
                || (!guild_id.is_empty() && !snowflake_ok(&guild_id))
            {
                return 0;
            }
            let Some(app_id) = own_app_id(&lock(state)) else {
                return 0;
            };
            let path = commands_path(&app_id, &guild_id, &command_id);
            rest(
                call,
                state,
                Method::Patch,
                path,
                Some(command),
                None,
                None,
                Some(3),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_DeleteApplicationCommand",
        "ssssv",
        state,
        |call, state| {
            let command_id = call.string(0);
            let guild_id = call.string(1);
            if !snowflake_ok(&command_id) || (!guild_id.is_empty() && !snowflake_ok(&guild_id)) {
                return 0;
            }
            let Some(app_id) = own_app_id(&lock(state)) else {
                return 0;
            };
            let path = commands_path(&app_id, &guild_id, &command_id);
            rest(
                call,
                state,
                Method::Delete,
                path,
                None,
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_BulkOverwriteApplicationCommands",
        "ssssv",
        state,
        |call, state| {
            let guild_id = call.string(1);
            let Some(commands) = parse_json(&call.string(0), "array", false) else {
                return 0;
            };
            let Some(list) = commands.as_array() else {
                return 0;
            };
            if list.len() > 130
                || !list
                    .iter()
                    .all(|c| command_object_ok(c) && c.get("name").is_some())
                || (!guild_id.is_empty() && !snowflake_ok(&guild_id))
            {
                return 0;
            }
            let Some(app_id) = own_app_id(&lock(state)) else {
                return 0;
            };
            let path = commands_path(&app_id, &guild_id, "");
            rest(
                call,
                state,
                Method::Put,
                path,
                Some(commands),
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchGuildCommandPermissions",
        "sssv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            let Some(app_id) = own_app_id(&lock(state)) else {
                return 0;
            };
            let path = commands_path(&app_id, &guild_id, "") + "/permissions";
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(1),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchApplicationCommandPermissions",
        "ssssv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            let command_id = call.string(1);
            if !snowflake_ok(&guild_id) || !snowflake_ok(&command_id) {
                return 0;
            }
            let Some(app_id) = own_app_id(&lock(state)) else {
                return 0;
            };
            let path = commands_path(&app_id, &guild_id, &command_id) + "/permissions";
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_EditApplicationCommandPermissions",
        "sssssv",
        state,
        |call, state| edit_command_permissions(call, state, None, 3),
    )?;

    reg(
        host,
        "DCC_BulkEditGuildCommandPermissions",
        "ssssv",
        state,
        |call, state| bulk_edit_command_permissions(call, state, None, 2),
    )?;

    // ---- Interaction response REST ----------------------------------
    // native bool:DCC_CreateInteractionResponse(interaction,
    //   response_type, const data_json[] = "",
    //   bool:with_response = false, callback, format, ...)
    reg(
        host,
        "DCC_CreateInteractionResponse",
        "iisissv",
        state,
        |call, state| {
            let response_type = call.cell(1);
            if !matches!(response_type, 1 | 4 | 5 | 6 | 7 | 8 | 9 | 12) {
                return 0;
            }
            let Some(data) = parse_json(&call.string(2), "object", true) else {
                return 0;
            };
            queue_initial_response(
                call,
                state,
                call.cell(0),
                response_type,
                data,
                call.cell(3) != 0,
                Some(4),
            )
        },
    )?;

    reg(
        host,
        "DCC_DeferInteractionResponse",
        "iissv",
        state,
        |call, state| {
            let data = if call.cell(1) != 0 {
                json!({ "flags": EPHEMERAL })
            } else {
                Value::Null
            };
            queue_initial_response(call, state, call.cell(0), 5, data, false, Some(2))
        },
    )?;

    reg(
        host,
        "DCC_DeferInteractionUpdate",
        "issv",
        state,
        |call, state| {
            queue_initial_response(call, state, call.cell(0), 6, Value::Null, false, Some(1))
        },
    )?;

    reg(
        host,
        "DCC_UpdateInteractionMessage",
        "isssv",
        state,
        |call, state| {
            let Some(data) = parse_json(&call.string(1), "object", false) else {
                return 0;
            };
            queue_initial_response(call, state, call.cell(0), 7, data, false, Some(2))
        },
    )?;

    reg(
        host,
        "DCC_SendInteractionAutocomplete",
        "isssv",
        state,
        |call, state| {
            let Some(choices) = parse_json(&call.string(1), "array", false) else {
                return 0;
            };
            let Some(list) = choices.as_array() else {
                return 0;
            };
            let valid = list.len() <= 25
                && list.iter().all(|choice| {
                    let name = choice.get("name").and_then(Value::as_str);
                    let value = choice.get("value");
                    matches!(name, Some(n) if text_ok(n, 100))
                        && matches!(value, Some(v) if v.is_number()
                        || v.as_str().is_some_and(|s| s.len() <= 100))
                });
            if !valid {
                return 0;
            }
            queue_initial_response(
                call,
                state,
                call.cell(0),
                8,
                json!({ "choices": choices }),
                false,
                Some(2),
            )
        },
    )?;

    reg(
        host,
        "DCC_SendInteractionModalJson",
        "isssv",
        state,
        |call, state| {
            let Some(modal) = parse_json(&call.string(1), "object", false) else {
                return 0;
            };
            let title = modal.get("title").and_then(Value::as_str);
            let custom_id = modal.get("custom_id").and_then(Value::as_str);
            let components = modal.get("components").and_then(Value::as_array);
            if !matches!(title, Some(t) if text_ok(t, 45))
                || !matches!(custom_id, Some(c) if text_ok(c, 100))
                || !matches!(components, Some(c) if (1..=5).contains(&c.len()))
            {
                return 0;
            }
            queue_initial_response(call, state, call.cell(0), 9, modal, false, Some(2))
        },
    )?;

    reg(
        host,
        "DCC_GetOriginalInteractionResponse",
        "issv",
        state,
        |call, state| {
            interaction_message_rest(call, state, call.cell(0), "@original", Method::Get, None, 1)
        },
    )?;

    reg(
        host,
        "DCC_EditOriginalInteractionResponse",
        "isssv",
        state,
        |call, state| {
            let Some(data) = parse_json(&call.string(1), "object", false) else {
                return 0;
            };
            if data.as_object().is_none_or(Map::is_empty) {
                return 0;
            }
            interaction_message_rest(
                call,
                state,
                call.cell(0),
                "@original",
                Method::Patch,
                Some(data),
                2,
            )
        },
    )?;

    reg(
        host,
        "DCC_DeleteOriginalInteractionResponse",
        "issv",
        state,
        |call, state| {
            interaction_message_rest(
                call,
                state,
                call.cell(0),
                "@original",
                Method::Delete,
                None,
                1,
            )
        },
    )?;

    // native bool:DCC_CreateInteractionFollowup(interaction,
    //   const data_json[], bool:wait = false, callback, format, ...)
    reg(
        host,
        "DCC_CreateInteractionFollowup",
        "isissv",
        state,
        |call, state| {
            let Some(data) = parse_json(&call.string(1), "object", false) else {
                return 0;
            };
            if data.as_object().is_none_or(Map::is_empty) {
                return 0;
            }
            let Some(interaction) = interaction_ref(&lock(state), call.cell(0)) else {
                return 0;
            };
            if !snowflake_ok(&interaction.app_id) {
                return 0;
            }
            let mut path = format!("/webhooks/{}/{}", interaction.app_id, interaction.token);
            if call.cell(2) != 0 {
                path += "?wait=true";
            }
            rest(
                call,
                state,
                Method::Post,
                path,
                Some(data),
                None,
                None,
                Some(3),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_GetInteractionFollowup",
        "isssv",
        state,
        |call, state| {
            let message_id = call.string(1);
            if !snowflake_ok(&message_id) {
                return 0;
            }
            interaction_message_rest(call, state, call.cell(0), &message_id, Method::Get, None, 2)
        },
    )?;

    reg(
        host,
        "DCC_EditInteractionFollowup",
        "issssv",
        state,
        |call, state| {
            let message_id = call.string(1);
            let Some(data) = parse_json(&call.string(2), "object", false) else {
                return 0;
            };
            if !snowflake_ok(&message_id) || data.as_object().is_none_or(Map::is_empty) {
                return 0;
            }
            interaction_message_rest(
                call,
                state,
                call.cell(0),
                &message_id,
                Method::Patch,
                Some(data),
                3,
            )
        },
    )?;

    reg(
        host,
        "DCC_DeleteInteractionFollowup",
        "isssv",
        state,
        |call, state| {
            let message_id = call.string(1);
            if !snowflake_ok(&message_id) {
                return 0;
            }
            interaction_message_rest(
                call,
                state,
                call.cell(0),
                &message_id,
                Method::Delete,
                None,
                2,
            )
        },
    )?;

    // ---- Getter interaction lanjutan --------------------------------
    reg(
        host,
        "DCC_GetInteractionType",
        "ir",
        state,
        |call, state| {
            let kind = {
                let inner = lock(state);
                match inner.cache.interaction(call.cell(0)) {
                    Some(i) => i.kind,
                    None => return 0,
                }
            };
            write_ref(call, 1, kind)
        },
    )?;

    reg(host, "DCC_GetInteractionId", "iSi", state, |call, state| {
        let id = {
            let inner = lock(state);
            match inner.cache.interaction(call.cell(0)) {
                Some(i) => i.id.clone(),
                None => return 0,
            }
        };
        write_out(call, 1, call.cell(2), &id)
    })?;

    // (interaction, path[], value[], &type, path_size, value_size)
    reg(
        host,
        "DCC_GetInteractionFocusedOption",
        "iSSrii",
        state,
        |call, state| {
            let option = {
                let inner = lock(state);
                let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
                    return 0;
                };
                match interaction.options.iter().find(|o| o.focused) {
                    Some(o) => (o.full_name.clone(), o.value.clone(), o.kind),
                    None => return 0,
                }
            };
            if write_out(call, 1, call.cell(4), &option.0) == 0
                || write_out(call, 2, call.cell(5), &option.1) == 0
            {
                return 0;
            }
            write_ref(call, 3, option.2)
        },
    )?;

    // ---- Components V2 builder (JSON ke dest, tanpa truncasi) -------
    reg(
        host,
        "DCC_BuildTextDisplayComponent",
        "sSi",
        state,
        |call, state| {
            let _ = state;
            let content = call.string(0);
            if content.is_empty()
                || content.len() > 4000
                || content
                    .bytes()
                    .any(|b| (b < 0x20 && b != b'\n' && b != b'\t') || b == 0x7f)
            {
                return 0;
            }
            write_json_out(
                call,
                1,
                call.cell(2),
                &json!({ "type": 10, "content": content }),
            )
        },
    )?;

    // (bool:divider = true, spacing = 1, dest[], max_size)
    reg(
        host,
        "DCC_BuildSeparatorComponent",
        "iiSi",
        state,
        |call, state| {
            let _ = state;
            let spacing = call.cell(1);
            if spacing != 1 && spacing != 2 {
                return 0;
            }
            write_json_out(
                call,
                2,
                call.cell(3),
                &json!({ "type": 14, "divider": call.cell(0) != 0, "spacing": spacing }),
            )
        },
    )?;

    // (const url[], const description[] = "", bool:spoiler, dest, size)
    reg(
        host,
        "DCC_BuildThumbnailComponent",
        "ssiSi",
        state,
        |call, state| {
            let _ = state;
            let url = call.string(0);
            let description = call.string(1);
            if !media_url_ok(&url) || description.len() > 1024 || has_control(&description) {
                return 0;
            }
            let mut component = Map::new();
            component.insert("type".into(), json!(11));
            component.insert("media".into(), json!({ "url": url }));
            if !description.is_empty() {
                component.insert("description".into(), json!(description));
            }
            if call.cell(2) != 0 {
                component.insert("spoiler".into(), json!(true));
            }
            write_json_out(call, 3, call.cell(4), &Value::Object(component))
        },
    )?;

    reg(
        host,
        "DCC_BuildMediaGalleryComponent",
        "sSi",
        state,
        |call, state| {
            let _ = state;
            let Some(items) = v2_parse_array(&call.string(0), 10) else {
                return 0;
            };
            let valid = items.iter().all(|item| {
                let url = item
                    .get("media")
                    .and_then(|m| m.get("url"))
                    .and_then(Value::as_str);
                let description = item.get("description");
                let spoiler = item.get("spoiler");
                item.is_object()
                    && matches!(url, Some(u) if media_url_ok(u))
                    && description.is_none_or(|d| d.as_str().is_some_and(|s| s.len() <= 1024))
                    && spoiler.is_none_or(Value::is_boolean)
            });
            if !valid {
                return 0;
            }
            write_json_out(
                call,
                1,
                call.cell(2),
                &json!({ "type": 12, "items": items }),
            )
        },
    )?;

    reg(
        host,
        "DCC_BuildFileComponent",
        "siSi",
        state,
        |call, state| {
            let _ = state;
            let url = call.string(0);
            if !url.starts_with("attachment://") || url.len() <= 13 || !media_url_ok(&url) {
                return 0;
            }
            let mut component = Map::new();
            component.insert("type".into(), json!(13));
            component.insert("file".into(), json!({ "url": url }));
            if call.cell(1) != 0 {
                component.insert("spoiler".into(), json!(true));
            }
            write_json_out(call, 2, call.cell(3), &Value::Object(component))
        },
    )?;

    reg(
        host,
        "DCC_BuildSectionComponent",
        "ssSi",
        state,
        |call, state| {
            let _ = state;
            let Some(components) = v2_parse_array(&call.string(0), 3) else {
                return 0;
            };
            if !components
                .iter()
                .all(|c| c.get("type").and_then(Value::as_i64) == Some(10))
            {
                return 0;
            }
            let accessory_text = call.string(1);
            if accessory_text.is_empty() || accessory_text.len() > 16 * 1024 {
                return 0;
            }
            let Ok(accessory) = serde_json::from_str::<Value>(&accessory_text) else {
                return 0;
            };
            if !matches!(
                accessory.get("type").and_then(Value::as_i64),
                Some(11) | Some(2)
            ) {
                return 0;
            }
            write_json_out(
                call,
                2,
                call.cell(3),
                &json!({ "type": 9, "components": components, "accessory": accessory }),
            )
        },
    )?;

    // (const components_json[], accent_color = -1, bool:spoiler,
    //  dest[], max_size)
    reg(
        host,
        "DCC_BuildContainerComponent",
        "siiSi",
        state,
        |call, state| {
            let _ = state;
            let Some(components) = v2_parse_array(&call.string(0), 40) else {
                return 0;
            };
            let valid = components.iter().all(|c| {
            matches!(c.get("type").and_then(Value::as_i64), Some(1..=19) if c.get("type").and_then(Value::as_i64) != Some(17))
        });
            let accent = call.cell(1);
            if !valid || !(-1..=0xFF_FFFF).contains(&accent) {
                return 0;
            }
            let mut component = Map::new();
            component.insert("type".into(), json!(17));
            component.insert("components".into(), Value::Array(components));
            if accent >= 0 {
                component.insert("accent_color".into(), json!(accent));
            }
            if call.cell(2) != 0 {
                component.insert("spoiler".into(), json!(true));
            }
            write_json_out(call, 3, call.cell(4), &Value::Object(component))
        },
    )?;

    // ---- Locale / resolved / entitlements / owners ------------------
    // (interaction, locale[], guild_locale[], locale_size,
    //  guild_locale_size)
    reg(
        host,
        "DCC_GetInteractionLocale",
        "iSSii",
        state,
        |call, state| {
            let (locale, guild_locale) = {
                let inner = lock(state);
                let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
                    return 0;
                };
                (
                    interaction
                        .raw
                        .get("locale")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    interaction
                        .raw
                        .get("guild_locale")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                )
            };
            if write_out(call, 1, call.cell(3), &locale) == 0 {
                return 0;
            }
            write_out(call, 2, call.cell(4), &guild_locale)
        },
    )?;

    // (interaction, const kind[], const id[], dest[], max_size)
    reg(
        host,
        "DCC_GetInteractionResolved",
        "issSi",
        state,
        |call, state| {
            let kind = call.string(1);
            let id = call.string(2);
            let map_key = match kind.as_str() {
                "user" => "users",
                "member" => "members",
                "role" => "roles",
                "channel" => "channels",
                "message" => "messages",
                "attachment" => "attachments",
                _ => return 0,
            };
            if !snowflake_ok(&id) {
                return 0;
            }
            let entry = {
                let inner = lock(state);
                let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
                    return 0;
                };
                match interaction
                    .raw
                    .get("data")
                    .and_then(|d| d.get("resolved"))
                    .and_then(|r| r.get(map_key))
                    .and_then(|m| m.get(&id))
                {
                    Some(e) if e.is_object() => e.clone(),
                    _ => return 0,
                }
            };
            write_json_out(call, 3, call.cell(4), &entry)
        },
    )?;

    reg(
        host,
        "DCC_GetInteractionEntitlements",
        "iSi",
        state,
        |call, state| {
            let entitlements = {
                let inner = lock(state);
                let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
                    return 0;
                };
                interaction
                    .raw
                    .get("entitlements")
                    .filter(|v| v.is_array())
                    .cloned()
                    .unwrap_or_else(|| json!([]))
            };
            write_json_out(call, 1, call.cell(2), &entitlements)
        },
    )?;

    reg(
        host,
        "DCC_GetInteractionAuthorizingOwners",
        "iSi",
        state,
        |call, state| {
            let owners = {
                let inner = lock(state);
                let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
                    return 0;
                };
                interaction
                    .raw
                    .get("authorizing_integration_owners")
                    .filter(|v| v.is_object())
                    .cloned()
                    .unwrap_or_else(|| json!({}))
            };
            write_json_out(call, 1, call.cell(2), &owners)
        },
    )?;

    // Return = setting sebelumnya (C++).
    reg(
        host,
        "DCC_SetAutoDeferCommands",
        "i",
        state,
        |call, state| {
            let _ = state;
            let previous = AUTO_DEFER.swap(call.cell(0) != 0, Ordering::Relaxed);
            previous as i32
        },
    )?;

    reg(
        host,
        "DCC_GetAutoDeferCommands",
        "",
        state,
        |_call, state| {
            let _ = state;
            auto_defer_commands() as i32
        },
    )?;

    // ---- Permission Ex (bearer OAuth2 user) -------------------------
    // (guild_id, command_id, permissions_json, bearer_token,
    //  callback, format, ...)
    reg(
        host,
        "DCC_ModifyApplicationCommandPermissionsEx",
        "ssssssv",
        state,
        |call, state| {
            let bearer = call.string(3);
            if !bearer_ok(&bearer) {
                return 0;
            }
            edit_command_permissions(call, state, Some(bearer), 4)
        },
    )?;

    // (guild_id, permissions_json, bearer_token, callback, format, ...)
    reg(
        host,
        "DCC_ModifyGuildApplicationCommandPermissionsEx",
        "sssssv",
        state,
        |call, state| {
            let bearer = call.string(2);
            if !bearer_ok(&bearer) {
                return 0;
            }
            bulk_edit_command_permissions(call, state, Some(bearer), 3)
        },
    )?;

    // ---- Autocomplete choice builder --------------------------------
    reg(
        host,
        "DCC_BuildAutocompleteChoice",
        "ssSi",
        state,
        |call, state| {
            let _ = state;
            let name = call.string(0);
            let value = call.string(1);
            if !text_ok(&name, 100) || value.len() > 100 || has_control(&value) {
                return 0;
            }
            write_json_out(
                call,
                2,
                call.cell(3),
                &json!({ "name": name, "value": value }),
            )
        },
    )?;

    reg(
        host,
        "DCC_BuildAutocompleteChoiceInt",
        "siSi",
        state,
        |call, state| {
            let _ = state;
            let name = call.string(0);
            if !text_ok(&name, 100) {
                return 0;
            }
            write_json_out(
                call,
                2,
                call.cell(3),
                &json!({ "name": name, "value": call.cell(1) }),
            )
        },
    )?;

    reg(
        host,
        "DCC_GetInteractionDataJson",
        "iSi",
        state,
        |call, state| interaction_data_json(call, state, false),
    )?;

    reg(
        host,
        "DCC_GetInteractionCommandJson",
        "iSi",
        state,
        |call, state| interaction_data_json(call, state, true),
    )?;

    // ---- Automod ------------------------------------------------------
    reg(
        host,
        "DCC_FetchAutoModRules",
        "sssv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            if !snowflake_ok(&guild_id) {
                return 0;
            }
            let path = format!("/guilds/{guild_id}/auto-moderation/rules");
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(1),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchAutoModRule",
        "ssssv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            let rule_id = call.string(1);
            if !snowflake_ok(&guild_id) || !snowflake_ok(&rule_id) {
                return 0;
            }
            let path = format!("/guilds/{guild_id}/auto-moderation/rules/{rule_id}");
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    // native bool:DCC_CreateAutoModRule(guild_id, name, event_type,
    //   trigger_type, trigger_metadata_json, actions_json,
    //   bool:enabled = false, exempt_roles = "", exempt_channels = "",
    //   audit_reason = "", callback, format, ...)
    reg(
        host,
        "DCC_CreateAutoModRule",
        "ssiississsssv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            let name = call.string(1);
            let event_type = call.cell(2);
            let trigger_type = call.cell(3);
            let audit_reason = call.string(9);
            if !snowflake_ok(&guild_id)
                || !text_ok(&name, 100)
                || !(1..=2).contains(&event_type)
                || !audit_ok(&audit_reason)
            {
                return 0;
            }
            if !matches!(trigger_type, 1 | 3 | 4 | 5 | 6)
                || (trigger_type == 6) != (event_type == 2)
            {
                return 0;
            }
            let Some(exempt_roles) = snowflake_csv(&call.string(7), 0, 20) else {
                return 0;
            };
            let Some(exempt_channels) = snowflake_csv(&call.string(8), 0, 50) else {
                return 0;
            };
            let Some(trigger_metadata) = parse_trigger_metadata(&call.string(4), trigger_type)
            else {
                return 0;
            };
            let Some(actions) = parse_automod_actions(&call.string(5), trigger_type) else {
                return 0;
            };
            let mut payload = Map::new();
            payload.insert("name".into(), json!(name));
            payload.insert("event_type".into(), json!(event_type));
            payload.insert("trigger_type".into(), json!(trigger_type));
            payload.insert("actions".into(), actions);
            payload.insert("enabled".into(), json!(call.cell(6) != 0));
            if trigger_metadata.as_object().is_some_and(|o| !o.is_empty()) {
                payload.insert("trigger_metadata".into(), trigger_metadata);
            }
            if !exempt_roles.is_empty() {
                payload.insert("exempt_roles".into(), json!(exempt_roles));
            }
            if !exempt_channels.is_empty() {
                payload.insert("exempt_channels".into(), json!(exempt_channels));
            }
            let path = format!("/guilds/{guild_id}/auto-moderation/rules");
            rest(
                call,
                state,
                Method::Post,
                path,
                Some(Value::Object(payload)),
                (!audit_reason.is_empty()).then_some(audit_reason),
                None,
                Some(10),
                None,
            )
        },
    )?;

    // native bool:DCC_ModifyAutoModRule(guild_id, rule_id,
    //   name = "", event_type = -1, trigger_metadata_json = "",
    //   actions_json = "", enabled = -1, exempt_roles = "",
    //   exempt_channels = "", audit_reason = "", callback, format, ...)
    // exempt "-" = kosongkan daftar.
    reg(
        host,
        "DCC_ModifyAutoModRule",
        "sssississsssv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            let rule_id = call.string(1);
            let name = call.string(2);
            let event_type = call.cell(3);
            let enabled = call.cell(6);
            let audit_reason = call.string(9);
            if !snowflake_ok(&guild_id)
                || !snowflake_ok(&rule_id)
                || !(event_type == -1 || (1..=2).contains(&event_type))
                || !(enabled == -1 || (0..=1).contains(&enabled))
                || !audit_ok(&audit_reason)
                || (!name.is_empty() && !text_ok(&name, 100))
            {
                return 0;
            }
            let mut payload = Map::new();
            if !name.is_empty() {
                payload.insert("name".into(), json!(name));
            }
            if event_type != -1 {
                payload.insert("event_type".into(), json!(event_type));
            }
            let metadata_text = call.string(4);
            if !metadata_text.is_empty() {
                let Some(metadata) = parse_trigger_metadata(&metadata_text, -1) else {
                    return 0;
                };
                payload.insert("trigger_metadata".into(), metadata);
            }
            let actions_text = call.string(5);
            if !actions_text.is_empty() {
                let Some(actions) = parse_automod_actions(&actions_text, -1) else {
                    return 0;
                };
                payload.insert("actions".into(), actions);
            }
            if enabled != -1 {
                payload.insert("enabled".into(), json!(enabled != 0));
            }
            for (csv, max, field) in [
                (call.string(7), 20, "exempt_roles"),
                (call.string(8), 50, "exempt_channels"),
            ] {
                if csv.is_empty() {
                    continue;
                }
                if csv == "-" {
                    payload.insert(field.into(), json!([]));
                    continue;
                }
                let Some(ids) = snowflake_csv(&csv, 1, max) else {
                    return 0;
                };
                payload.insert(field.into(), json!(ids));
            }
            if payload.is_empty() {
                return 0;
            }
            let path = format!("/guilds/{guild_id}/auto-moderation/rules/{rule_id}");
            rest(
                call,
                state,
                Method::Patch,
                path,
                Some(Value::Object(payload)),
                (!audit_reason.is_empty()).then_some(audit_reason),
                None,
                Some(10),
                None,
            )
        },
    )?;

    // native bool:DCC_DeleteAutoModRule(guild_id, rule_id,
    //   audit_reason = "", callback, format, ...)
    reg(
        host,
        "DCC_DeleteAutoModRule",
        "sssssv",
        state,
        |call, state| {
            let guild_id = call.string(0);
            let rule_id = call.string(1);
            let audit_reason = call.string(2);
            if !snowflake_ok(&guild_id) || !snowflake_ok(&rule_id) || !audit_ok(&audit_reason) {
                return 0;
            }
            let path = format!("/guilds/{guild_id}/auto-moderation/rules/{rule_id}");
            rest(
                call,
                state,
                Method::Delete,
                path,
                None,
                (!audit_reason.is_empty()).then_some(audit_reason),
                None,
                Some(3),
                None,
            )
        },
    )?;

    // ---- Application: role connection user --------------------------
    reg(
        host,
        "DCC_GetApplicationRoleConnection",
        "sssv",
        state,
        |call, state| {
            let application_id = call.string(0);
            if !snowflake_ok(&application_id) {
                return 0;
            }
            let path = format!("/users/@me/applications/{application_id}/role-connection");
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(1),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_UpdateApplicationRoleConnection",
        "ssssv",
        state,
        |call, state| {
            let application_id = call.string(0);
            if !snowflake_ok(&application_id) {
                return 0;
            }
            let Some(options) = parse_json(&call.string(1), "object", false) else {
                return 0;
            };
            let valid = options.as_object().is_some_and(|obj| {
                obj.iter().all(|(key, value)| match key.as_str() {
                    "platform_name" => value.as_str().is_some_and(|s| s.len() <= 50),
                    "platform_username" => value.as_str().is_some_and(|s| s.len() <= 100),
                    "metadata" => value.is_object(),
                    _ => false,
                })
            });
            if !valid {
                return 0;
            }
            let path = format!("/users/@me/applications/{application_id}/role-connection");
            rest(
                call,
                state,
                Method::Put,
                path,
                Some(options),
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_DeleteApplicationRoleConnection",
        "sssv",
        state,
        |call, state| {
            let application_id = call.string(0);
            if !snowflake_ok(&application_id) {
                return 0;
            }
            let path = format!("/users/@me/applications/{application_id}/role-connection");
            rest(
                call,
                state,
                Method::Delete,
                path,
                None,
                None,
                None,
                Some(1),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchCurrentApplication",
        "ssv",
        state,
        |call, state| {
            rest(
                call,
                state,
                Method::Get,
                "/applications/@me".into(),
                None,
                None,
                None,
                Some(0),
                None,
            )
        },
    )?;

    // native bool:DCC_ModifyCurrentApplication(description = "",
    //   icon = "", cover_image = "", interactions_endpoint_url = "",
    //   role_connections_verification_url = "",
    //   custom_install_url = "", tags = "", install_params_json = "",
    //   integration_types_config_json = "", flags = -1,
    //   callback, format, ...)  "-" = hapus/null, tags pisah '|'.
    reg(
        host,
        "DCC_ModifyCurrentApplication",
        "sssssssssissv",
        state,
        |call, state| {
            let description = call.string(0);
            let icon = call.string(1);
            let cover_image = call.string(2);
            let flags = call.cell(9);
            if flags < -1
                || (!description.is_empty() && description != "-" && !text_ok(&description, 400))
                || (!icon.is_empty() && icon != "-" && !image_data_uri_ok(&icon))
                || (!cover_image.is_empty()
                    && cover_image != "-"
                    && !image_data_uri_ok(&cover_image))
            {
                return 0;
            }
            let mut payload = Map::new();
            if description == "-" {
                payload.insert("description".into(), json!(""));
            } else if !description.is_empty() {
                payload.insert("description".into(), json!(description));
            }
            for (value, field) in [(&icon, "icon"), (&cover_image, "cover_image")] {
                if value == "-" {
                    payload.insert(field.into(), Value::Null);
                } else if !value.is_empty() {
                    payload.insert(field.into(), json!(value));
                }
            }
            for (idx, field) in [
                (3, "interactions_endpoint_url"),
                (4, "role_connections_verification_url"),
                (5, "custom_install_url"),
            ] {
                let url = call.string(idx);
                if url == "-" {
                    payload.insert(field.into(), Value::Null);
                } else if !url.is_empty() {
                    if !https_url_ok(&url) {
                        return 0;
                    }
                    payload.insert(field.into(), json!(url));
                }
            }
            let tags_text = call.string(6);
            if tags_text == "-" {
                payload.insert("tags".into(), json!([]));
            } else if !tags_text.is_empty() {
                let tags: Vec<&str> = tags_text.split('|').collect();
                if tags.len() > 5 || !tags.iter().all(|t| text_ok(t, 20)) {
                    return 0;
                }
                payload.insert("tags".into(), json!(tags));
            }
            let install_params_text = call.string(7);
            if install_params_text == "null" {
                payload.insert("install_params".into(), Value::Null);
            } else if !install_params_text.is_empty() {
                let Some(params) = parse_json(&install_params_text, "object", false) else {
                    return 0;
                };
                if !install_params_ok(&params) {
                    return 0;
                }
                payload.insert("install_params".into(), params);
            }
            let config_text = call.string(8);
            if !config_text.is_empty() {
                let Some(config) = parse_json(&config_text, "object", false) else {
                    return 0;
                };
                let valid = config.as_object().is_some_and(|obj| {
                    obj.iter().all(|(key, value)| {
                        (key == "0" || key == "1")
                            && value.as_object().is_some_and(|inner| {
                                inner.iter().all(|(k, v)| {
                                    k == "oauth2_install_params" && install_params_ok(v)
                                })
                            })
                    })
                });
                if !valid {
                    return 0;
                }
                payload.insert("integration_types_config".into(), config);
            }
            if flags != -1 {
                payload.insert("flags".into(), json!(flags));
            }
            if payload.is_empty() {
                return 0;
            }
            rest(
                call,
                state,
                Method::Patch,
                "/applications/@me".into(),
                Some(Value::Object(payload)),
                None,
                None,
                Some(10),
                None,
            )
        },
    )?;

    // ---- Application: activity / SKU / entitlement / subscription ---
    // application_id "" = application bot sendiri.
    reg(
        host,
        "DCC_FetchApplicationActivityInstance",
        "ssssv",
        state,
        |call, state| {
            let instance_id = call.string(0);
            let instance_ok = !instance_id.is_empty()
                && instance_id.len() <= 128
                && instance_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            if !instance_ok {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(1)) else {
                return 0;
            };
            let path = format!("/applications/{app_id}/activity-instances/{instance_id}");
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchApplicationSkus",
        "sssv",
        state,
        |call, state| {
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(0)) else {
                return 0;
            };
            let path = format!("/applications/{app_id}/skus");
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(1),
                None,
            )
        },
    )?;

    // native bool:DCC_FetchApplicationEntitlements(
    //   application_id = "", user_id = "", sku_ids = "",
    //   before_id = "", after_id = "", limit = 100, guild_id = "",
    //   exclude_ended = -1, exclude_deleted = -1,
    //   callback, format, ...)
    reg(
        host,
        "DCC_FetchApplicationEntitlements",
        "sssssisiissv",
        state,
        |call, state| {
            let user_id = call.string(1);
            let before_id = call.string(3);
            let after_id = call.string(4);
            let limit = call.cell(5);
            let guild_id = call.string(6);
            let exclude_ended = call.cell(7);
            let exclude_deleted = call.cell(8);
            let Some(sku_ids) = snowflake_csv(&call.string(2), 0, 100) else {
                return 0;
            };
            let optional_ok = |s: &str| s.is_empty() || snowflake_ok(s);
            if !optional_ok(&user_id)
                || !optional_ok(&before_id)
                || !optional_ok(&after_id)
                || !optional_ok(&guild_id)
                || !(1..=100).contains(&limit)
                || !(exclude_ended == -1 || (0..=1).contains(&exclude_ended))
                || !(exclude_deleted == -1 || (0..=1).contains(&exclude_deleted))
            {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(0)) else {
                return 0;
            };
            let mut path = format!("/applications/{app_id}/entitlements?limit={limit}");
            if !user_id.is_empty() {
                path += &format!("&user_id={user_id}");
            }
            if !sku_ids.is_empty() {
                path += &format!("&sku_ids={}", sku_ids.join(","));
            }
            if !before_id.is_empty() {
                path += &format!("&before={before_id}");
            }
            if !after_id.is_empty() {
                path += &format!("&after={after_id}");
            }
            if !guild_id.is_empty() {
                path += &format!("&guild_id={guild_id}");
            }
            if exclude_ended != -1 {
                path += if exclude_ended != 0 {
                    "&exclude_ended=true"
                } else {
                    "&exclude_ended=false"
                };
            }
            if exclude_deleted != -1 {
                path += if exclude_deleted != 0 {
                    "&exclude_deleted=true"
                } else {
                    "&exclude_deleted=false"
                };
            }
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(9),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchApplicationEntitlement",
        "ssssv",
        state,
        |call, state| {
            let entitlement_id = call.string(0);
            if !snowflake_ok(&entitlement_id) {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(1)) else {
                return 0;
            };
            let path = format!("/applications/{app_id}/entitlements/{entitlement_id}");
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    // native bool:DCC_CreateTestEntitlement(sku_id, owner_id,
    //   owner_type, application_id = "", callback, format, ...)
    reg(
        host,
        "DCC_CreateTestEntitlement",
        "ssisssv",
        state,
        |call, state| {
            let sku_id = call.string(0);
            let owner_id = call.string(1);
            let owner_type = call.cell(2);
            if !snowflake_ok(&sku_id) || !snowflake_ok(&owner_id) || !(1..=2).contains(&owner_type)
            {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(3)) else {
                return 0;
            };
            let path = format!("/applications/{app_id}/entitlements");
            let payload = json!({
                "sku_id": sku_id, "owner_id": owner_id, "owner_type": owner_type,
            });
            rest(
                call,
                state,
                Method::Post,
                path,
                Some(payload),
                None,
                None,
                Some(4),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_DeleteTestEntitlement",
        "ssssv",
        state,
        |call, state| {
            let entitlement_id = call.string(0);
            if !snowflake_ok(&entitlement_id) {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(1)) else {
                return 0;
            };
            let path = format!("/applications/{app_id}/entitlements/{entitlement_id}");
            rest(
                call,
                state,
                Method::Delete,
                path,
                None,
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_ConsumeEntitlement",
        "ssssv",
        state,
        |call, state| {
            let entitlement_id = call.string(0);
            if !snowflake_ok(&entitlement_id) {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(1)) else {
                return 0;
            };
            let path = format!("/applications/{app_id}/entitlements/{entitlement_id}/consume");
            rest(
                call,
                state,
                Method::Post,
                path,
                None,
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    // native bool:DCC_FetchSkuSubscriptions(sku_id, before_id = "",
    //   after_id = "", limit = 100, user_id = "", callback, format, ...)
    reg(
        host,
        "DCC_FetchSkuSubscriptions",
        "sssisssv",
        state,
        |call, state| {
            let sku_id = call.string(0);
            let before_id = call.string(1);
            let after_id = call.string(2);
            let limit = call.cell(3);
            let user_id = call.string(4);
            let optional_ok = |s: &str| s.is_empty() || snowflake_ok(s);
            if !snowflake_ok(&sku_id)
                || !optional_ok(&before_id)
                || !optional_ok(&after_id)
                || !optional_ok(&user_id)
                || !(1..=100).contains(&limit)
            {
                return 0;
            }
            let mut path = format!("/skus/{sku_id}/subscriptions?limit={limit}");
            if !before_id.is_empty() {
                path += &format!("&before={before_id}");
            }
            if !after_id.is_empty() {
                path += &format!("&after={after_id}");
            }
            if !user_id.is_empty() {
                path += &format!("&user_id={user_id}");
            }
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(5),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchSkuSubscription",
        "ssssv",
        state,
        |call, state| {
            let sku_id = call.string(0);
            let subscription_id = call.string(1);
            if !snowflake_ok(&sku_id) || !snowflake_ok(&subscription_id) {
                return 0;
            }
            let path = format!("/skus/{sku_id}/subscriptions/{subscription_id}");
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    // ---- Application: identity ---------------------------------------
    // native bool:DCC_FetchApplicationIdentitiesByExternalId(
    //   provider_type, provider_issued_user_id, provider_id = "",
    //   application_id = "", callback, format, ...)
    reg(
        host,
        "DCC_FetchApplicationIdentitiesByExternalId",
        "ssssssv",
        state,
        |call, state| {
            let provider_type = call.string(0);
            let external_id = call.string(1);
            let provider_id = call.string(2);
            if !provider_type_ok(&provider_type)
                || !external_id_ok(&external_id, false)
                || !external_id_ok(&provider_id, true)
            {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(3)) else {
                return 0;
            };
            let mut path = format!(
                "/applications/{app_id}/application-identities/{}/{}",
                url_encode(&provider_type),
                url_encode(&external_id)
            );
            if !provider_id.is_empty() {
                path += &format!("?provider_id={}", url_encode(&provider_id));
            }
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(4),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchApplicationIdentityProfile",
        "sssssv",
        state,
        |call, state| {
            let user_id = call.string(0);
            let external_id = call.string(1);
            if !snowflake_ok(&user_id) || !external_id_ok(&external_id, false) {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(2)) else {
                return 0;
            };
            let path = format!(
                "/applications/{app_id}/users/{user_id}/identities/{}/profile",
                url_encode(&external_id)
            );
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(3),
                None,
            )
        },
    )?;

    // native bool:DCC_UpdateApplicationIdentityProfile(user_id,
    //   provider_issued_user_id, username = "", data_json = "",
    //   application_id = "", callback, format, ...)
    // username "-" / data_json "null" = hapus.
    reg(
        host,
        "DCC_UpdateApplicationIdentityProfile",
        "sssssssv",
        state,
        |call, state| {
            let user_id = call.string(0);
            let external_id = call.string(1);
            let username = call.string(2);
            let data_text = call.string(3);
            if !snowflake_ok(&user_id)
                || !external_id_ok(&external_id, false)
                || (!username.is_empty() && username != "-" && !text_ok(&username, 1024))
            {
                return 0;
            }
            let mut payload = Map::new();
            if username == "-" {
                payload.insert("username".into(), Value::Null);
            } else if !username.is_empty() {
                payload.insert("username".into(), json!(username));
            }
            if data_text == "null" {
                payload.insert("data".into(), Value::Null);
            } else if !data_text.is_empty() {
                let Some(data) = parse_json(&data_text, "object", false) else {
                    return 0;
                };
                if data.to_string().len() > 10 * 1024 {
                    return 0;
                }
                payload.insert("data".into(), data);
            }
            if payload.is_empty() {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(4)) else {
                return 0;
            };
            let path = format!(
                "/applications/{app_id}/users/{user_id}/identities/{}/profile",
                url_encode(&external_id)
            );
            rest(
                call,
                state,
                Method::Patch,
                path,
                Some(Value::Object(payload)),
                None,
                None,
                Some(5),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchUserApplicationIdentities",
        "ssssv",
        state,
        |call, state| {
            let user_id = call.string(0);
            if !snowflake_ok(&user_id) {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(1)) else {
                return 0;
            };
            let path = format!("/users/{user_id}/application-identities/{app_id}");
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    // native bool:DCC_DeleteApplicationIdentity(user_id,
    //   provider_type, provider_issued_user_id, provider_id = "",
    //   application_id = "", callback, format, ...)
    reg(
        host,
        "DCC_DeleteApplicationIdentity",
        "sssssssv",
        state,
        |call, state| {
            let user_id = call.string(0);
            let provider_type = call.string(1);
            let external_id = call.string(2);
            let provider_id = call.string(3);
            if !snowflake_ok(&user_id)
                || !provider_type_ok(&provider_type)
                || !external_id_ok(&external_id, false)
                || !external_id_ok(&provider_id, true)
            {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(4)) else {
                return 0;
            };
            let path = format!(
                "/users/{user_id}/application-identities/{app_id}/{}/{}/delete",
                url_encode(&provider_type),
                url_encode(&external_id)
            );
            let mut payload = Map::new();
            if !provider_id.is_empty() {
                payload.insert("provider_id".into(), json!(provider_id));
            }
            rest(
                call,
                state,
                Method::Post,
                path,
                Some(Value::Object(payload)),
                None,
                None,
                Some(5),
                None,
            )
        },
    )?;

    // ---- Application: role-connection metadata / oauth2 / webhook ---
    reg(
        host,
        "DCC_FetchApplicationRoleConnectionMetadata",
        "sssv",
        state,
        |call, state| {
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(0)) else {
                return 0;
            };
            let path = format!("/applications/{app_id}/role-connections/metadata");
            rest(
                call,
                state,
                Method::Get,
                path,
                None,
                None,
                None,
                Some(1),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_UpdateApplicationRoleConnectionMetadata",
        "ssssv",
        state,
        |call, state| {
            let Some(metadata) = parse_json(&call.string(0), "array", false) else {
                return 0;
            };
            let Some(records) = metadata.as_array() else {
                return 0;
            };
            let mut seen_keys: Vec<String> = Vec::new();
            let mut valid = records.len() <= 5;
            for record in records {
                if !metadata_record_ok(record) {
                    valid = false;
                    break;
                }
                let key = record
                    .get("key")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if seen_keys.contains(&key) {
                    valid = false;
                    break;
                }
                seen_keys.push(key);
            }
            if !valid {
                return 0;
            }
            let Some(app_id) = resolve_app_id(&lock(state), &call.string(1)) else {
                return 0;
            };
            let path = format!("/applications/{app_id}/role-connections/metadata");
            rest(
                call,
                state,
                Method::Put,
                path,
                Some(metadata),
                None,
                None,
                Some(2),
                None,
            )
        },
    )?;

    reg(
        host,
        "DCC_FetchOAuth2CurrentApplication",
        "ssv",
        state,
        |call, state| {
            rest(
                call,
                state,
                Method::Get,
                "/oauth2/applications/@me".into(),
                None,
                None,
                None,
                Some(0),
                None,
            )
        },
    )?;

    // native bool:DCC_ModifyCurrentApplicationEventWebhooks(
    //   event_webhooks_url = "", event_webhooks_status = -1,
    //   event_webhooks_types = "", callback, format, ...)
    // url "-" = null, types "-" = [], selain itu CSV nama event.
    reg(
        host,
        "DCC_ModifyCurrentApplicationEventWebhooks",
        "sisssv",
        state,
        |call, state| {
            let url = call.string(0);
            let status = call.cell(1);
            let types_text = call.string(2);
            if (!url.is_empty() && url != "-" && !https_url_ok(&url))
                || !matches!(status, -1 | 1 | 2)
            {
                return 0;
            }
            let mut payload = Map::new();
            if url == "-" {
                payload.insert("event_webhooks_url".into(), Value::Null);
            } else if !url.is_empty() {
                payload.insert("event_webhooks_url".into(), json!(url));
            }
            if status != -1 {
                payload.insert("event_webhooks_status".into(), json!(status));
            }
            if types_text == "-" {
                payload.insert("event_webhooks_types".into(), json!([]));
            } else if !types_text.is_empty() {
                let mut types: Vec<String> = Vec::new();
                for entry in types_text.split(',') {
                    let entry = entry.trim();
                    let ok = !entry.is_empty()
                        && entry.len() <= 64
                        && entry
                            .bytes()
                            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
                    if !ok {
                        return 0;
                    }
                    if !types.iter().any(|t| t == entry) {
                        types.push(entry.to_string());
                    }
                }
                if types.is_empty() || types.len() > 32 {
                    return 0;
                }
                payload.insert("event_webhooks_types".into(), json!(types));
            }
            if payload.is_empty() {
                return 0;
            }
            rest(
                call,
                state,
                Method::Patch,
                "/applications/@me".into(),
                Some(Value::Object(payload)),
                None,
                None,
                Some(3),
                None,
            )
        },
    )?;

    // ---- CDN URL builder ----------------------------------------------
    // (const id[], const hash[], const format[] = "", size = 0,
    //  dest[], max_size = sizeof dest)
    reg(
        host,
        "DCC_GetApplicationIconCdnUrl",
        "sssiSi",
        state,
        |call, state| {
            let _ = state;
            cdn_url_native(call, "app-icons")
        },
    )?;

    reg(
        host,
        "DCC_GetApplicationCoverCdnUrl",
        "sssiSi",
        state,
        |call, state| {
            let _ = state;
            cdn_url_native(call, "app-icons")
        },
    )?;

    reg(
        host,
        "DCC_GetTeamIconCdnUrl",
        "sssiSi",
        state,
        |call, state| {
            let _ = state;
            cdn_url_native(call, "team-icons")
        },
    )?;

    Ok(())
}

// ---------------------------------------------------------------------------
// Helper bersama register()
// ---------------------------------------------------------------------------

/// PUT permissions satu command; argumen: guild 0, command 1,
/// permissions_json 2, callback di `cb_idx`.
fn edit_command_permissions(
    call: &mut NativeCall,
    state: &Shared,
    bearer: Option<String>,
    cb_idx: usize,
) -> i32 {
    let guild_id = call.string(0);
    let command_id = call.string(1);
    let Some(permissions) = parse_json(&call.string(2), "array", false) else {
        return 0;
    };
    if !snowflake_ok(&guild_id) || !snowflake_ok(&command_id) || !permissions_array_ok(&permissions)
    {
        return 0;
    }
    let Some(app_id) = own_app_id(&lock(state)) else {
        return 0;
    };
    let path = commands_path(&app_id, &guild_id, &command_id) + "/permissions";
    rest(
        call,
        state,
        Method::Put,
        path,
        Some(json!({ "permissions": permissions })),
        None,
        bearer,
        Some(cb_idx),
        None,
    )
}

/// PUT permissions banyak command; argumen: guild 0,
/// permissions_json 1 (array {id, permissions[]}), callback `cb_idx`.
fn bulk_edit_command_permissions(
    call: &mut NativeCall,
    state: &Shared,
    bearer: Option<String>,
    cb_idx: usize,
) -> i32 {
    let guild_id = call.string(0);
    let Some(entries) = parse_json(&call.string(1), "array", false) else {
        return 0;
    };
    let Some(list) = entries.as_array() else {
        return 0;
    };
    let valid =
        snowflake_ok(&guild_id) && (1..=100).contains(&list.len()) && list.iter().all(|entry| {
            entry.is_object()
                && matches!(entry.get("id").and_then(Value::as_str), Some(id) if snowflake_ok(id))
                && entry.get("permissions").is_some_and(permissions_array_ok)
        });
    if !valid {
        return 0;
    }
    let Some(app_id) = own_app_id(&lock(state)) else {
        return 0;
    };
    let path = commands_path(&app_id, &guild_id, "") + "/permissions";
    rest(
        call,
        state,
        Method::Put,
        path,
        Some(entries),
        None,
        bearer,
        Some(cb_idx),
        None,
    )
}

/// `DCC_GetInteractionDataJson` / `CommandJson`: objek `data`
/// mentah (tanpa token), cap 64 KiB, tanpa truncasi.
fn interaction_data_json(call: &mut NativeCall, state: &Shared, command_only: bool) -> i32 {
    let data = {
        let inner = lock(state);
        let Some(interaction) = inner.cache.interaction(call.cell(0)) else {
            return 0;
        };
        if command_only && interaction.kind != 2 && interaction.kind != 4 {
            return 0;
        }
        match interaction.raw.get("data") {
            Some(d) if d.is_object() => d.clone(),
            _ => return 0,
        }
    };
    if data.to_string().len() > MAX_JSON_PAYLOAD {
        return 0;
    }
    write_json_out(call, 1, call.cell(2), &data)
}

fn media_url_ok(url: &str) -> bool {
    !url.is_empty()
        && url.len() <= 2048
        && !url
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || b == b'"' || b == b'\\')
        && (url.starts_with("https://")
            || url.starts_with("http://")
            || url.starts_with("attachment://"))
}

fn v2_parse_array(text: &str, max_items: usize) -> Option<Vec<Value>> {
    if text.is_empty() || text.len() > MAX_JSON_PAYLOAD {
        return None;
    }
    let parsed: Value = serde_json::from_str(text).ok()?;
    let items = parsed.as_array()?;
    if items.is_empty() || items.len() > max_items {
        return None;
    }
    Some(items.clone())
}

/// Attachment modal file-upload: values[offset] = id, objeknya di
/// `data.resolved.attachments[id]`.
fn modal_attachment(
    state: &Shared,
    handle: i32,
    custom_id: &str,
    offset: i32,
    field: &str,
) -> Option<String> {
    if offset < 0 {
        return None;
    }
    let inner = lock(state);
    let interaction = inner.cache.interaction(handle)?;
    let hit = find_modal_component(&interaction.raw, custom_id)?;
    let id = hit
        .get("values")?
        .as_array()?
        .get(offset as usize)?
        .as_str()?;
    interaction
        .raw
        .get("data")?
        .get("resolved")?
        .get("attachments")?
        .get(id)?
        .get(field)?
        .as_str()
        .map(str::to_string)
}

/// trigger_metadata automod (ParseTriggerMetadata). Kosong hanya
/// untuk SPAM (3) / modify tak dikenal (-1).
fn parse_trigger_metadata(text: &str, trigger_type: i32) -> Option<Value> {
    if text.is_empty() {
        return (trigger_type == 3 || trigger_type == -1).then(|| json!({}));
    }
    let parsed = parse_json(text, "object", false)?;
    let keyword_like = trigger_type == 1 || trigger_type == 6;
    for (key, value) in parsed.as_object()? {
        let ok = match key.as_str() {
            "keyword_filter" | "regex_patterns" | "allow_list" => {
                let allowed = trigger_type == -1
                    || keyword_like
                    || (key == "allow_list" && trigger_type == 4);
                let max_count = match key.as_str() {
                    "regex_patterns" => 10,
                    "keyword_filter" => 1000,
                    _ if trigger_type == 4 || trigger_type == -1 => 1000,
                    _ => 100,
                };
                let max_chars = if key == "regex_patterns" { 260 } else { 60 };
                allowed
                    && value.as_array().is_some_and(|a| {
                        a.len() <= max_count
                            && a.iter().all(|s| {
                                s.as_str()
                                    .is_some_and(|s| !s.is_empty() && s.len() <= max_chars)
                            })
                    })
            }
            "presets" => {
                (trigger_type == -1 || trigger_type == 4)
                    && value.as_array().is_some_and(|a| {
                        (1..=3).contains(&a.len())
                            && a.iter().all(|v| matches!(v.as_i64(), Some(1..=3)))
                    })
            }
            "mention_total_limit" => {
                (trigger_type == -1 || trigger_type == 5) && matches!(value.as_i64(), Some(1..=50))
            }
            "mention_raid_protection_enabled" => {
                (trigger_type == -1 || trigger_type == 5) && value.is_boolean()
            }
            _ => false,
        };
        if !ok {
            return None;
        }
    }
    Some(parsed)
}

/// actions automod (ParseAutoModActions): 1-4 objek, type 1-4
/// unik, metadata per type.
fn parse_automod_actions(text: &str, trigger_type: i32) -> Option<Value> {
    let parsed = parse_json(text, "array", false)?;
    let actions = parsed.as_array()?;
    if actions.is_empty() || actions.len() > 4 {
        return None;
    }
    let mut seen = [false; 5];
    for action in actions {
        let obj = action.as_object()?;
        if !obj.keys().all(|k| k == "type" || k == "metadata") {
            return None;
        }
        let kind = obj.get("type")?.as_i64()?;
        if !(1..=4).contains(&kind) || seen[kind as usize] {
            return None;
        }
        seen[kind as usize] = true;
        if trigger_type != -1 {
            let member_profile = trigger_type == 6;
            if (kind == 3 && trigger_type != 1 && trigger_type != 5)
                || (kind == 4 && !member_profile)
                || (kind == 1 && member_profile)
            {
                return None;
            }
        }
        let metadata = match obj.get("metadata") {
            None | Some(Value::Null) => Map::new(),
            Some(v) => v.as_object()?.clone(),
        };
        for (key, value) in &metadata {
            let ok = match (kind, key.as_str()) {
                (1, "custom_message") => {
                    value.is_null()
                        || value
                            .as_str()
                            .is_some_and(|s| s.len() <= 150 && !has_control(s))
                }
                (2, "channel_id") => value.as_str().is_some_and(snowflake_ok),
                (3, "duration_seconds") => {
                    matches!(value.as_i64(), Some(1..=2_419_200))
                }
                _ => false,
            };
            if !ok {
                return None;
            }
        }
        if kind == 2 && !metadata.contains_key("channel_id") {
            return None;
        }
        if kind == 3 && !metadata.contains_key("duration_seconds") {
            return None;
        }
    }
    Some(parsed)
}

/// install_params {scopes[], permissions} (ValidateInstallParams).
fn install_params_ok(value: &Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    obj.iter().all(|(key, v)| match key.as_str() {
        "scopes" => v.as_array().is_some_and(|a| {
            a.len() <= 32
                && a.iter().all(|s| {
                    s.as_str()
                        .is_some_and(|s| text_ok(s, 64) && !s.contains(' '))
                })
        }),
        "permissions" => v
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())),
        _ => false,
    })
}

fn provider_type_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn external_id_ok(s: &str, optional: bool) -> bool {
    if optional && s.is_empty() {
        return true;
    }
    !s.is_empty() && s.len() <= 256 && !has_control(s)
}

/// Satu record role-connection metadata (type 1-8, key [a-z0-9_]).
fn metadata_record_ok(record: &Value) -> bool {
    let Some(obj) = record.as_object() else {
        return false;
    };
    if !obj.keys().all(|k| {
        matches!(
            k.as_str(),
            "type"
                | "key"
                | "name"
                | "description"
                | "name_localizations"
                | "description_localizations"
        )
    }) {
        return false;
    }
    if !matches!(obj.get("type").and_then(Value::as_i64), Some(1..=8)) {
        return false;
    }
    let key_ok = obj.get("key").and_then(Value::as_str).is_some_and(|k| {
        !k.is_empty()
            && k.len() <= 50
            && k.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    });
    let name_ok = obj
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|n| text_ok(n, 100));
    let description_ok = obj
        .get("description")
        .and_then(Value::as_str)
        .is_some_and(|d| text_ok(d, 200));
    let localizations_ok = ["name_localizations", "description_localizations"]
        .iter()
        .all(|field| match obj.get(*field) {
            None | Some(Value::Null) => true,
            Some(v) => v.as_object().is_some_and(|loc| {
                loc.values()
                    .all(|s| s.as_str().is_some_and(|s| s.len() <= 200))
            }),
        });
    key_ok && name_ok && description_ok && localizations_ok
}

/// CDN: https://cdn.discordapp.com/{prefix}/{id}/{hash}.{ext}
/// ext default gif bila hash `a_…`, selain itu png; size 0 atau
/// pangkat dua 16..=4096; webp animasi + `animated=true`.
fn cdn_url_native(call: &mut NativeCall, prefix: &str) -> i32 {
    let id = call.string(0);
    let hash = call.string(1);
    let format = call.string(2);
    let size = call.cell(3);
    let hash_ok = !hash.is_empty()
        && hash.len() <= 128
        && hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let size_ok = size == 0 || ((16..=4096).contains(&size) && (size & (size - 1)) == 0);
    if !snowflake_ok(&id) || !hash_ok || !size_ok {
        return 0;
    }
    let animated = hash.starts_with("a_");
    let ext = if format.is_empty() {
        if animated {
            "gif"
        } else {
            "png"
        }
    } else if matches!(format.as_str(), "png" | "jpg" | "webp" | "gif") {
        format.as_str()
    } else {
        return 0;
    };
    let mut url = format!("https://cdn.discordapp.com/{prefix}/{id}/{hash}.{ext}");
    let mut query = false;
    if size != 0 {
        url += &format!("?size={size}");
        query = true;
    }
    if ext == "webp" && animated {
        url += if query {
            "&animated=true"
        } else {
            "?animated=true"
        };
    }
    write_out(call, 4, call.cell(5), &url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn native_count_107_unique() {
        assert_eq!(NATIVE_NAMES.len(), NATIVE_COUNT);
        assert_eq!(NATIVE_COUNT, 107);
        let unique: HashSet<&&str> = NATIVE_NAMES.iter().collect();
        assert_eq!(unique.len(), 107);
        assert!(NATIVE_NAMES.iter().all(|n| n.starts_with("DCC_")));
    }

    #[test]
    fn command_payload_guild_restricted() {
        let options = vec![option_payload(3, "target", "siapa", true, Vec::new())];
        let payload = build_command_payload("kick", "tendang", false, true, options);
        assert_eq!(payload["name"], "kick");
        assert_eq!(payload["description"], "tendang");
        assert_eq!(payload["default_member_permissions"], "0");
        assert_eq!(payload["options"][0]["type"], 3);
        assert_eq!(payload["options"][0]["required"], true);
    }

    #[test]
    fn command_payload_global_allow_everyone_no_permissions() {
        let payload = build_command_payload("ping", "pong", true, false, Vec::new());
        assert!(payload.get("default_member_permissions").is_none());
        assert!(payload.get("options").is_none());
        // Guild + allow_everyone juga tanpa default_member_permissions.
        let payload = build_command_payload("ping", "pong", true, true, Vec::new());
        assert!(payload.get("default_member_permissions").is_none());
    }

    #[test]
    fn pending_options_tree_nested() {
        let mut commands: HashMap<i32, Value> = HashMap::new();
        commands.insert(
            1,
            json!({ "type": 2, "name": "grup", "description": "g",
                    "required": false, "_parent": 0 }),
        );
        commands.insert(
            2,
            json!({ "type": 1, "name": "sub", "description": "s",
                    "required": false, "_parent": 1 }),
        );
        commands.insert(
            3,
            json!({ "type": 3, "name": "teks", "description": "t",
                    "required": true, "_parent": 2 }),
        );
        commands.insert(
            4,
            json!({ "type": 4, "name": "angka", "description": "a",
                    "required": false, "_parent": 0 }),
        );
        let tree = pending_options_tree(&commands);
        assert_eq!(tree.len(), 2);
        assert_eq!(tree[0]["name"], "grup");
        assert_eq!(tree[0]["options"][0]["name"], "sub");
        assert_eq!(tree[0]["options"][0]["options"][0]["name"], "teks");
        assert_eq!(tree[0]["options"][0]["options"][0]["required"], true);
        assert_eq!(tree[1]["name"], "angka");
    }

    #[test]
    fn commands_path_scopes() {
        assert_eq!(commands_path("111", "", ""), "/applications/111/commands");
        assert_eq!(
            commands_path("111", "222", "333"),
            "/applications/111/guilds/222/commands/333"
        );
    }

    #[test]
    fn automod_validation() {
        assert!(parse_trigger_metadata("", 3).is_some());
        assert!(parse_trigger_metadata("", 1).is_none());
        assert!(parse_trigger_metadata(r#"{"keyword_filter":["spam"]}"#, 1).is_some());
        assert!(parse_trigger_metadata(r#"{"presets":[1]}"#, 1).is_none());
        assert!(parse_automod_actions(r#"[{"type":1}]"#, 1).is_some());
        assert!(parse_automod_actions(r#"[{"type":1},{"type":1}]"#, 1).is_none());
        assert!(parse_automod_actions(r#"[{"type":2}]"#, 1).is_none());
        assert!(parse_automod_actions(
            r#"[{"type":2,"metadata":{"channel_id":"123456789012345678"}}]"#,
            1
        )
        .is_some());
    }
}
