//! Konteks bersama plugin-discord (slice P2 natives-A): state `Inner`,
//! registrasi native, dan pengiriman REST async + callback Pawn.
//!
//! # Semantik callback REST (bukti C++ samp-discord-api)
//!
//! `src/natives.cpp` (blok `DCC_SendRestRequest`): callback Pawn dipanggil
//! di main thread sebagai `public Callback(status, const body[], <format
//! arguments...>)` — `(status, body)` **di-depan** argumen format pemanggil
//! (`DeliverRestCallback` membangun format `"is" + user_format`).
//! Format char yang dikenal `Callback::Prepare` (`src/Callback.hpp`):
//! `d`/`i` cell, `f` float, `b` bool (cell), `s` string, `a` array yang
//! **wajib** diikuti `d`/`i` ukuran, `r` reference. Khusus REST, `r`
//! ditolak (`PrepareRestCallback`: pointer cell AMX tidak aman dipegang
//! melewati request async), format maks 64 char, jumlah argumen variadic
//! harus persis sama dengan panjang format, callback kosong =
//! fire-and-forget, body dipotong di NUL pertama dan maks 64 KiB.
//!
//! # Batas ABI variadic (penting)
//!
//! Token signature `v` di samp-plugin-abi/host menyerahkan tiap argumen
//! sisa sebagai `ARG_CELL` mentah. Untuk format `s`/`a` cell itu adalah
//! *alamat* string/array di memori script, yang tidak bisa di-dereference
//! plugin lewat SDK; host kini menyerahkan snapshot string/array
//! variadic, jadi [`callback_extra`] menerima `d`/`i`/`b`/`f`/`s`/`a`
//! (`a` diikuti ukuran). Format `r` tetap ditolak seperti C++ REST.
//!
//! # Konvensi builder lokal
//!
//! `embeds`/`components`/`modals`/`commands` di [`Inner`] adalah
//! `Vec<serde_json::Value>` objek JSON siap kirim. Handle Pawn = indeks
//! + 1 (monotonik, tidak dipakai ulang), entri terhapus = `Value::Null`
//! (tombstone), handle 0/tidak ada/tombstone = invalid. Slice lain yang
//! mengirim embed/component/modal/command membaca konvensi ini lewat
//! [`builder_get`].
//!
//! # Presence
//!
//! `presence_status` = string wire Discord (`online`/`idle`/`dnd`/
//! `invisible`/`offline`, bawaan `online` seperti `ThisBot`), `activity`
//! = array `activities` gateway (objek activity hasil `BuildActivityJson`
//! Bot.cpp), bawaan `[]`. Slice gateway/integrator yang mengirim op 3 /
//! identify presence membaca dua field ini; native bot di slice ini hanya
//! memvalidasi + menyimpan (tidak ada handle gateway di `Inner`).

use std::sync::{Arc, Mutex, MutexGuard};

use samp_plugin_sdk::{ForwardTarget, Host, NativeCall, Value};
use serde_json::json;

use crate::rest::{Method, MultipartPart, RequestOptions, RestResponse};

/// State bersama plugin. Lihat doc modul untuk konvensi field builder
/// dan presence.
pub struct Inner {
    pub cache: crate::cache::Cache,
    pub rest: Option<crate::rest::RestClient>,
    pub token: String,
    pub intents: u64,
    pub ready: bool,
    pub bot_id: String,
    pub application_id: String,
    pub gateway_url: String,
    pub presence_status: String,
    pub activity: serde_json::Value,
    pub embeds: Vec<serde_json::Value>,
    pub components: Vec<serde_json::Value>,
    pub modals: Vec<serde_json::Value>,
    pub commands: Vec<serde_json::Value>,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            // Cache::new(), bukan Cache::default(): batas cache C++
            // (50rb user / 10rb message) hanya terpasang di new().
            cache: crate::cache::Cache::new(),
            rest: None,
            token: String::new(),
            intents: 0,
            ready: false,
            bot_id: String::new(),
            application_id: String::new(),
            gateway_url: String::new(),
            presence_status: "online".to_string(),
            activity: json!([]),
            embeds: Vec::new(),
            components: Vec::new(),
            modals: Vec::new(),
            commands: Vec::new(),
        }
    }
}

pub type Shared = Arc<Mutex<Inner>>;

/// Kunci `Inner`, memulihkan mutex yang poisoned (panic di satu native
/// tidak boleh mematikan semua native berikutnya; SDK sudah menangkap
/// panic native dan mengembalikan 0).
pub fn lock(state: &Shared) -> MutexGuard<'_, Inner> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Daftarkan satu native yang menerima state bersama.
pub fn reg(
    host: &Host,
    name: &str,
    sig: &str,
    state: &Shared,
    f: impl Fn(&mut NativeCall, &Shared) -> i32 + Send + Sync + 'static,
) -> Result<(), String> {
    let state = Arc::clone(state);
    host.register_native(name, sig, move |call| f(call, &state))
        .map_err(|e| format!("register {name} gagal: {e}"))
}

/// Tulis string ke argumen keluar `S` indeks `idx`; 1 bila tertulis.
pub fn write_str(call: &mut NativeCall, idx: usize, s: &str) -> i32 {
    call.write_string(idx, s) as i32
}

/// Snowflake Discord valid: desimal non-nol yang muat u64
/// (`utils::IsValidSnowflake` C++).
pub fn snowflake_ok(s: &str) -> bool {
    crate::cache::is_valid_snowflake(s)
}

// ---------------------------------------------------------------------------
// Builder lokal (embed/component/modal/command)
// ---------------------------------------------------------------------------

/// Simpan objek builder, kembalikan handle Pawn (indeks + 1).
pub fn builder_push(list: &mut Vec<serde_json::Value>, value: serde_json::Value) -> i32 {
    list.push(value);
    list.len() as i32
}

/// Objek builder untuk `handle`; `None` bila handle invalid/terhapus.
pub fn builder_get(list: &[serde_json::Value], handle: i32) -> Option<&serde_json::Value> {
    if handle < 1 {
        return None;
    }
    list.get((handle - 1) as usize).filter(|v| !v.is_null())
}

/// Objek builder mutabel untuk `handle`; `None` bila invalid/terhapus.
pub fn builder_get_mut(
    list: &mut [serde_json::Value],
    handle: i32,
) -> Option<&mut serde_json::Value> {
    if handle < 1 {
        return None;
    }
    list.get_mut((handle - 1) as usize).filter(|v| !v.is_null())
}

/// Hapus builder (tombstone `Null`, handle tidak dipakai ulang).
/// `true` bila entri memang ada.
pub fn builder_delete(list: &mut [serde_json::Value], handle: i32) -> bool {
    match builder_get_mut(list, handle) {
        Some(slot) => {
            *slot = serde_json::Value::Null;
            true
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------
// Callback format
// ---------------------------------------------------------------------------

/// Panjang format callback maksimum (`kRestMaxFormatLength` C++).
pub const MAX_CALLBACK_FORMAT: usize = 64;
/// Body callback maksimum (`kRestMaxResponseBody` C++).
pub const MAX_CALLBACK_BODY: usize = 64 * 1024;

/// Ambil argumen variadic callback mulai indeks `start` menurut `format`.
///
/// Mengembalikan `None` (native harus mengembalikan 0, seperti
/// `PrepareRestCallback` gagal di C++) bila: format > 64 char, jumlah
/// argumen sisa != panjang format, atau format berisi char selain
/// `d`/`i`/`b`/`f` — termasuk `s`/`a` yang tidak bisa di-dereference
/// lewat ABI variadic cell (lihat doc modul) dan `r` yang memang
/// ditolak C++ untuk REST.
pub fn callback_extra(call: &NativeCall, start: usize, format: &str) -> Option<Vec<Value>> {
    if format.len() > MAX_CALLBACK_FORMAT {
        return None;
    }
    if call.arg_count().saturating_sub(start) != format.len() {
        return None;
    }
    let mut extra = Vec::with_capacity(format.len());
    let chars: Vec<char> = format.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let cell = call.cell(start + i);
        match chars[i] {
            'd' | 'i' | 'b' => extra.push(Value::Cell(cell)),
            'f' => extra.push(Value::Float(f32::from_bits(cell as u32))),
            's' => extra.push(Value::Str(call.string(start + i))),
            'a' => {
                let size = *chars.get(i + 1)?;
                if size != 'd' && size != 'i' {
                    return None;
                }
                let n = call.cell(start + i + 1).max(0) as usize;
                let mut arr = call.array(start + i);
                arr.truncate(n);
                extra.push(Value::Array(arr));
                extra.push(Value::Cell(n as i32));
                i += 1;
            }
            _ => return None,
        }
        i += 1;
    }
    Some(extra)
}

/// Format valid untuk [`rest_async`] bila extra disediakan pemanggil
/// Rust: `d`/`i`/`b`/`f`/`s`/`a`, maks 64, tanpa `r`, dan jumlah extra
/// persis panjang format.
fn format_ok(format: &str, extra_len: usize) -> bool {
    format.len() <= MAX_CALLBACK_FORMAT
        && format.len() == extra_len
        && format
            .chars()
            .all(|c| matches!(c, 'd' | 'i' | 'b' | 'f' | 's' | 'a'))
}

/// Bangun (signature, args) callback `(status, body, extra...)` dari
/// format pemanggil. Extra dikoersi mengikuti char format-nya.
fn callback_args(status: i32, body: &str, format: &str, extra: &[Value]) -> (String, Vec<Value>) {
    // C++: body dipotong di NUL pertama, lalu maks 64 KiB.
    let mut body = body.split('\0').next().unwrap_or("");
    if body.len() > MAX_CALLBACK_BODY {
        let mut end = MAX_CALLBACK_BODY;
        while !body.is_char_boundary(end) {
            end -= 1;
        }
        body = &body[..end];
    }
    let mut sig = String::from("is");
    let mut args = vec![Value::Cell(status), Value::Str(body.to_string())];
    for (ch, value) in format.chars().zip(extra.iter()) {
        match ch {
            'f' => {
                sig.push('f');
                args.push(Value::Float(match value {
                    Value::Float(f) => *f,
                    Value::Cell(c) => f32::from_bits(*c as u32),
                    _ => 0.0,
                }));
            }
            's' => {
                sig.push('s');
                args.push(Value::Str(match value {
                    Value::Str(s) => s.clone(),
                    Value::Cell(c) => c.to_string(),
                    Value::Float(f) => f.to_string(),
                    Value::Array(_) => String::new(),
                }));
            }
            'a' => {
                sig.push('a');
                args.push(match value {
                    Value::Array(a) => Value::Array(a.clone()),
                    _ => Value::Array(Vec::new()),
                });
            }
            // 'd' | 'i' | 'b'
            _ => {
                sig.push('i');
                args.push(Value::Cell(match value {
                    Value::Cell(c) => *c,
                    Value::Float(f) => f.to_bits() as i32,
                    Value::Str(s) => s.parse().unwrap_or(0),
                    Value::Array(a) => a.len() as i32,
                }));
            }
        }
    }
    (sig, args)
}

/// Panggil callback Pawn `(status, body, extra...)` sekarang juga.
/// Hanya dari main thread. Callback kosong = tanpa callback.
pub fn deliver_callback(
    host: &Host,
    callback: &str,
    format: &str,
    extra: &[Value],
    status: i32,
    body: &str,
) {
    if callback.is_empty() {
        return;
    }
    let (sig, args) = callback_args(status, body, format, extra);
    // Callback tidak terdaftar di script mana pun = Err dari host;
    // C++ mencatatnya sampled, di sini cukup diabaikan.
    let _ = host.call_forward(ForwardTarget::All, callback, &sig, &args);
}

// ---------------------------------------------------------------------------
// REST async
// ---------------------------------------------------------------------------

/// Request REST async ber-auth bot + callback Pawn `(status, body,
/// extra...)` di main thread. Mengembalikan 1 bila request diantrekan,
/// 0 bila `rest` belum ada, token kosong, atau format/extra tidak valid.
///
/// `on_done` berjalan di main thread (di dalam kunci `Inner`) sebelum
/// callback Pawn dipanggil, termasuk untuk kegagalan lokal/jaringan
/// (status 0, body kosong — semantik status 0 C++).
#[allow(clippy::too_many_arguments)]
pub fn rest_async(
    host: &Host,
    state: &Shared,
    method: Method,
    path: String,
    body: Option<serde_json::Value>,
    callback: String,
    format: String,
    extra: Vec<Value>,
    on_done: impl Fn(&mut Inner, &RestResponse) + Send + 'static,
) -> i32 {
    rest_async_opts(
        host,
        state,
        method,
        path,
        body,
        callback,
        format,
        extra,
        RequestOptions::default(),
        on_done,
    )
}

/// Seperti [`rest_async`] dengan [`RequestOptions`] eksplisit: audit
/// reason (`DCC_SendRestRequestEx`), bearer OAuth2 (lobby `*Ex`), atau
/// tanpa auth (`GET /gateway`). Token bot kosong hanya menolak auth
/// bot; bearer/skip-auth tetap jalan selama `rest` ada.
#[allow(clippy::too_many_arguments)]
pub fn rest_async_opts(
    host: &Host,
    state: &Shared,
    method: Method,
    path: String,
    body: Option<serde_json::Value>,
    callback: String,
    format: String,
    extra: Vec<Value>,
    options: RequestOptions,
    on_done: impl Fn(&mut Inner, &RestResponse) + Send + 'static,
) -> i32 {
    if !format_ok(&format, extra.len()) {
        return 0;
    }
    let rest = {
        let inner = lock(state);
        if inner.rest.is_none() {
            return 0;
        }
        if matches!(options.auth, crate::rest::Auth::Bot) && inner.token.is_empty() {
            return 0;
        }
        inner.rest.clone().expect("rest checked above")
    };
    let host = *host;
    let state = Arc::clone(state);
    host.spawn_async(move || {
        let response = rest
            .request_with_options(method, &path, body.as_ref(), &options)
            .unwrap_or_else(|_| RestResponse {
                status: 0,
                reason: String::new(),
                headers: Vec::new(),
                body: String::new(),
            });
        host.post_main_thread(move || {
            {
                let mut inner = lock(&state);
                on_done(&mut inner, &response);
            }
            deliver_callback(
                &host,
                &callback,
                &format,
                &extra,
                i32::from(response.status),
                &response.body,
            );
        });
    });
    1
}

/// Varian multipart [`rest_async_opts`] (`DCC_UploadRestFile`):
/// `payload_json` mentah opsional + part file.
#[allow(clippy::too_many_arguments)]
pub fn rest_multipart_async(
    host: &Host,
    state: &Shared,
    method: Method,
    path: String,
    payload_json: Option<String>,
    parts: Vec<MultipartPart>,
    callback: String,
    format: String,
    extra: Vec<Value>,
    options: RequestOptions,
    on_done: impl Fn(&mut Inner, &RestResponse) + Send + 'static,
) -> i32 {
    if !format_ok(&format, extra.len()) {
        return 0;
    }
    let rest = {
        let inner = lock(state);
        if inner.rest.is_none() {
            return 0;
        }
        if matches!(options.auth, crate::rest::Auth::Bot) && inner.token.is_empty() {
            return 0;
        }
        inner.rest.clone().expect("rest checked above")
    };
    let host = *host;
    let state = Arc::clone(state);
    host.spawn_async(move || {
        let response = rest
            .request_multipart_raw(method, &path, payload_json.as_deref(), &parts, &options)
            .unwrap_or_else(|_| RestResponse {
                status: 0,
                reason: String::new(),
                headers: Vec::new(),
                body: String::new(),
            });
        host.post_main_thread(move || {
            {
                let mut inner = lock(&state);
                on_done(&mut inner, &response);
            }
            deliver_callback(
                &host,
                &callback,
                &format,
                &extra,
                i32::from(response.status),
                &response.body,
            );
        });
    });
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inner_default_presence_dan_cache() {
        let inner = Inner::default();
        assert_eq!(inner.presence_status, "online");
        assert_eq!(inner.activity, json!([]));
        assert!(inner.rest.is_none() && inner.token.is_empty() && !inner.ready);
        assert_eq!(inner.cache.max_cached_users, crate::cache::MAX_CACHED_USERS);
    }

    #[test]
    fn snowflake_dan_builder() {
        assert!(snowflake_ok("123456789012345678"));
        assert!(!snowflake_ok("0"));
        assert!(!snowflake_ok(""));
        assert!(!snowflake_ok("12a3"));
        let mut list = Vec::new();
        assert_eq!(builder_push(&mut list, json!({"a": 1})), 1);
        assert_eq!(builder_push(&mut list, json!({"b": 2})), 2);
        assert!(builder_delete(&mut list, 1));
        assert!(!builder_delete(&mut list, 1));
        assert!(builder_get(&list, 1).is_none());
        assert_eq!(builder_get(&list, 2), Some(&json!({"b": 2})));
        // Handle terhapus tidak dipakai ulang.
        assert_eq!(builder_push(&mut list, json!({"c": 3})), 3);
    }

    #[test]
    fn callback_args_status_body_di_depan() {
        let (sig, args) = callback_args(
            200,
            "{\"ok\":true}",
            "ifs",
            &[Value::Cell(7), Value::Float(1.5), Value::Str("halo".into())],
        );
        assert_eq!(sig, "isifs");
        assert_eq!(
            args,
            vec![
                Value::Cell(200),
                Value::Str("{\"ok\":true}".into()),
                Value::Cell(7),
                Value::Float(1.5),
                Value::Str("halo".into()),
            ]
        );
        // d/b -> i, body dipotong di NUL.
        let (sig, args) = callback_args(0, "ab\0cd", "db", &[Value::Cell(1), Value::Cell(0)]);
        assert_eq!(sig, "isii");
        assert_eq!(args[1], Value::Str("ab".into()));
        assert!(format_ok("difbsa", 6));
        assert!(!format_ok("ir", 2));
        assert!(!format_ok("ii", 1));
        assert!(!format_ok(&"i".repeat(65), 65));
    }
}
