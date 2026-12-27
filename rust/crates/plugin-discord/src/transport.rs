//! Transport gateway Discord nyata (Fase 8 P2, slice transport):
//! WebSocket client manual di atas TCP + rustls (handshake HTTP
//! Upgrade, frame mask/unmask, fragmentasi, ping/pong, close),
//! menjalankan state machine murni [`crate::gateway::Gateway`] dan
//! menyerahkan dispatch ke [`crate::events::dispatch_event`] di
//! main thread lewat `post_main_thread`.
//!
//! # Kontrak untuk integrator / slice natives
//!
//! - [`start`] sekali sesudah token/intents/config diketahui; loop
//!   reconnect berjalan di `spawn_async` host (bukan thread sendiri).
//!   URL gateway diambil dari `Inner.gateway_url` (kosong =
//!   `wss://gateway.discord.gg/?v=10&encoding=json`); skema `ws://`
//!   berarti tanpa TLS (mock lokal), selain itu TLS dengan verifikasi
//!   sertifikat + hostname (identify membawa token bot).
//! - Payload keluar dari native (presence op 3, voice op 4, request
//!   members op 8, soundboard op 31, channel info op 43) lewat
//!   [`send_gateway_payload`]: payload JSON utuh `{"op":N,"d":{...}}`,
//!   maks 4096 byte. Presence disimpan state machine untuk replay
//!   sesudah READY/RESUMED + presence awal identify; payload normal
//!   hanya dikirim saat Ready (selain itu dibuang, seperti antrean
//!   tulis C++). Presence di `Inner.presence_status`/`activity` juga
//!   dipantau loop: perubahan dari native presence terkirim sebagai
//!   op 3 tanpa native perlu tahu transport.
//! - Antrean tulis persis WebSocket.cpp C++: kontrol (identify/
//!   resume/heartbeat) melompati antrean dan bebas token-bucket,
//!   presence yang masih antre diganti nilai terbaru, sisanya kena
//!   token-bucket 120 kapasitas refill 2/dtk, antrean maks 256
//!   (yang tertua presence/normal dibuang).
//! - [`stop_gateway`] menghentikan loop (close 1000); close code
//!   fatal Discord (4004/4010-4014) juga menghentikan loop tanpa
//!   reconnect. [`start`] lagi sesudah berhenti membuat sesi baru
//!   (resume tidak dipertahankan lintas stop).
//!
//! Kompresi zlib-stream (`compress=true`, parameter URL
//! `compress=zlib-stream`) di-inflate [`FlateInflater`] dengan
//! konteks bersama per koneksi; konteks dibuang tiap koneksi baru
//! (aksi `ResetInflater` state machine).

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use samp_plugin_sdk::Host;
use serde_json::{json, Value as Json};

use crate::ctx::{lock, Shared};
use crate::gateway::{
    Gateway, GatewayAction, GatewayConfig, GatewayTarget, Inflater, Intents,
    MAX_READ_MESSAGE_BYTES, MAX_SEND_PAYLOAD_BYTES,
};

/// URL gateway bawaan bila `Inner.gateway_url` kosong.
pub const DEFAULT_GATEWAY_URL: &str = "wss://gateway.discord.gg/?v=10&encoding=json";

const TOKEN_BUCKET_CAPACITY: f64 = 120.0;
const TOKEN_BUCKET_REFILL_PER_SEC: f64 = 2.0;
const MAX_QUEUED_WRITES: usize = 256;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_millis(50);
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

// ---------------------------------------------------------------------------
// Antrean kirim eksternal (statis: Inner tidak punya field sender)
// ---------------------------------------------------------------------------

/// Satu payload gateway keluar yang diantrekan slice lain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewaySend {
    pub kind: crate::gateway::WriteKind,
    /// JSON teks utuh `{"op":N,"d":...}`.
    pub payload: String,
}

fn sender_slot() -> &'static Mutex<Option<Sender<GatewaySend>>> {
    static SLOT: OnceLock<Mutex<Option<Sender<GatewaySend>>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Sender antrean gateway yang sedang berjalan, bila ada. Slice
/// natives umumnya memakai [`send_gateway_payload`] yang memvalidasi
/// bentuk payload; sender mentah ini untuk pemanggil yang sudah
/// memegang teks JSON + kelas tulisnya.
pub fn gateway_sender() -> Option<Sender<GatewaySend>> {
    sender_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn is_running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

/// Minta loop transport berhenti (close 1000, tanpa reconnect).
/// Aman dipanggil walau tidak berjalan.
pub fn stop_gateway() {
    STOP_REQUESTED.store(true, Ordering::Relaxed);
}

/// Antrekan satu payload gateway keluar dari payload JSON utuh
/// (`{"op":N,"d":{...}}`). Mengembalikan `false` bila transport
/// tidak berjalan, payload bukan objek ber-`op` numerik, atau
/// melebihi batas 4096 byte Discord. Kelas tulis diturunkan dari
/// opcode: 3 = presence (disimpan untuk replay), 1/2/6 = kontrol,
/// selain itu normal (op 4/8/31/43 dll, hanya terkirim saat Ready).
///
/// `state` diterima untuk simetri dengan slice ctx dan pemeriksaan
/// masa depan; pengiriman sesungguhnya lewat channel statis karena
/// `Inner` tidak punya field sender.
pub fn send_gateway_payload(_state: &Shared, payload: Json) -> bool {
    let Some(opcode) = payload.get("op").and_then(Json::as_u64) else {
        return false;
    };
    if !payload.is_object() {
        return false;
    }
    let text = payload.to_string();
    if text.len() > MAX_SEND_PAYLOAD_BYTES {
        return false;
    }
    let kind = match opcode {
        1 | 2 | 6 => crate::gateway::WriteKind::Control,
        3 => crate::gateway::WriteKind::Presence,
        _ => crate::gateway::WriteKind::Normal,
    };
    match gateway_sender() {
        Some(sender) => sender
            .send(GatewaySend {
                kind,
                payload: text,
            })
            .is_ok(),
        None => false,
    }
}

// ---------------------------------------------------------------------------
// RNG kecil (mask frame, kunci handshake, jitter): xorshift64*
// ---------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        let seed = nanos ^ (u64::from(std::process::id()) << 32) ^ 0xA076_1D64_78BD_642F;
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn fill(&mut self, out: &mut [u8]) {
        for chunk in out.chunks_mut(8) {
            let bytes = self.next_u64().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
    }

    fn jitter(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

// ---------------------------------------------------------------------------
// SHA-1 (verifikasi Sec-WebSocket-Accept) + base64 dari crate base64
// ---------------------------------------------------------------------------

fn sha1(input: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = input.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for block in padded.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let tmp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, value) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&value.to_be_bytes());
    }
    out
}

fn websocket_accept(key: &str) -> String {
    use base64::Engine;
    let mut material = key.as_bytes().to_vec();
    material.extend_from_slice(WS_GUID.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(sha1(&material))
}

// ---------------------------------------------------------------------------
// Frame WebSocket (RFC 6455)
// ---------------------------------------------------------------------------

pub(crate) mod frame {
    pub const OP_CONTINUATION: u8 = 0x0;
    pub const OP_TEXT: u8 = 0x1;
    pub const OP_BINARY: u8 = 0x2;
    pub const OP_CLOSE: u8 = 0x8;
    pub const OP_PING: u8 = 0x9;
    pub const OP_PONG: u8 = 0xA;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Frame {
        pub fin: bool,
        pub opcode: u8,
        pub payload: Vec<u8>,
    }

    /// Encode satu frame client (selalu ter-mask, FIN=1).
    pub fn encode(opcode: u8, payload: &[u8], mask_key: [u8; 4]) -> Vec<u8> {
        encode_fin(true, opcode, payload, Some(mask_key))
    }

    pub fn encode_fin(fin: bool, opcode: u8, payload: &[u8], mask_key: Option<[u8; 4]>) -> Vec<u8> {
        let mut out = Vec::with_capacity(payload.len() + 14);
        out.push((if fin { 0x80 } else { 0 }) | (opcode & 0x0F));
        let mask_bit = if mask_key.is_some() { 0x80 } else { 0 };
        if payload.len() < 126 {
            out.push(mask_bit | payload.len() as u8);
        } else if payload.len() <= u16::MAX as usize {
            out.push(mask_bit | 126);
            out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        } else {
            out.push(mask_bit | 127);
            out.extend_from_slice(&(payload.len() as u64).to_be_bytes());
        }
        match mask_key {
            Some(key) => {
                out.extend_from_slice(&key);
                out.extend(
                    payload
                        .iter()
                        .enumerate()
                        .map(|(i, byte)| byte ^ key[i % 4]),
                );
            }
            None => out.extend_from_slice(payload),
        }
        out
    }

    /// Decoder inkremental: beri makan byte socket, ambil frame utuh.
    #[derive(Default)]
    pub struct Decoder {
        buffer: Vec<u8>,
    }

    impl Decoder {
        pub fn push(&mut self, bytes: &[u8]) {
            self.buffer.extend_from_slice(bytes);
        }

        pub fn buffered_len(&self) -> usize {
            self.buffer.len()
        }

        /// `Ok(None)` = frame belum utuh. `Err` = pelanggaran
        /// protokol / frame melebihi cap pesan.
        pub fn next_frame(&mut self) -> Result<Option<Frame>, String> {
            if self.buffer.len() < 2 {
                return Ok(None);
            }
            let b0 = self.buffer[0];
            let b1 = self.buffer[1];
            if b0 & 0x70 != 0 {
                return Err("RSV bits set without negotiated extension".into());
            }
            let fin = b0 & 0x80 != 0;
            let opcode = b0 & 0x0F;
            let masked = b1 & 0x80 != 0;
            let mut offset = 2usize;
            let payload_len: u64 = match b1 & 0x7F {
                126 => {
                    if self.buffer.len() < offset + 2 {
                        return Ok(None);
                    }
                    let len = u16::from_be_bytes([self.buffer[offset], self.buffer[offset + 1]]);
                    offset += 2;
                    u64::from(len)
                }
                127 => {
                    if self.buffer.len() < offset + 8 {
                        return Ok(None);
                    }
                    let mut bytes = [0u8; 8];
                    bytes.copy_from_slice(&self.buffer[offset..offset + 8]);
                    offset += 8;
                    u64::from_be_bytes(bytes)
                }
                len => u64::from(len),
            };
            if payload_len > super::MAX_READ_MESSAGE_BYTES as u64 {
                return Err(format!(
                    "frame payload {payload_len} exceeds cap {}",
                    super::MAX_READ_MESSAGE_BYTES
                ));
            }
            if opcode >= 0x8 && (!fin || payload_len > 125) {
                return Err("fragmented or oversized control frame".into());
            }
            let mask_key = if masked {
                if self.buffer.len() < offset + 4 {
                    return Ok(None);
                }
                let key = [
                    self.buffer[offset],
                    self.buffer[offset + 1],
                    self.buffer[offset + 2],
                    self.buffer[offset + 3],
                ];
                offset += 4;
                Some(key)
            } else {
                None
            };
            let payload_len = payload_len as usize;
            if self.buffer.len() < offset + payload_len {
                return Ok(None);
            }
            let mut payload: Vec<u8> = self
                .buffer
                .drain(..offset + payload_len)
                .skip(offset)
                .collect();
            if let Some(key) = mask_key {
                for (i, byte) in payload.iter_mut().enumerate() {
                    *byte ^= key[i % 4];
                }
            }
            Ok(Some(Frame {
                fin,
                opcode,
                payload,
            }))
        }
    }

    /// Perakit pesan terfragmentasi (text/binary + continuation).
    #[derive(Default)]
    pub struct Assembler {
        kind: Option<u8>,
        data: Vec<u8>,
    }

    impl Assembler {
        pub fn reset(&mut self) {
            self.kind = None;
            self.data.clear();
        }

        /// Beri makan frame data; `Ok(Some((opcode, pesan)))` bila
        /// pesan utuh. Frame kontrol ditangani pemanggil.
        pub fn feed(&mut self, frame: Frame) -> Result<Option<(u8, Vec<u8>)>, String> {
            match frame.opcode {
                OP_TEXT | OP_BINARY => {
                    if self.kind.is_some() {
                        return Err("new data frame during fragmented message".into());
                    }
                    if frame.fin {
                        Ok(Some((frame.opcode, frame.payload)))
                    } else {
                        self.kind = Some(frame.opcode);
                        self.data = frame.payload;
                        Ok(None)
                    }
                }
                OP_CONTINUATION => {
                    let Some(kind) = self.kind else {
                        return Err("continuation without fragmented message".into());
                    };
                    self.data.extend_from_slice(&frame.payload);
                    if self.data.len() > super::MAX_READ_MESSAGE_BYTES {
                        self.reset();
                        return Err("fragmented message exceeds cap".into());
                    }
                    if frame.fin {
                        let data = std::mem::take(&mut self.data);
                        self.kind = None;
                        Ok(Some((kind, data)))
                    } else {
                        Ok(None)
                    }
                }
                _ => Err(format!("unexpected data opcode {}", frame.opcode)),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Inflater zlib-stream (flate2, konteks bersama per koneksi)
// ---------------------------------------------------------------------------

/// [`Inflater`] di atas `flate2::Decompress` (header zlib). Konteks
/// tidak direset antar pesan — dictionary bersama zlib-stream
/// Discord; [`Inflater::reset`] membuangnya untuk koneksi baru.
pub struct FlateInflater {
    inner: flate2::Decompress,
}

impl Default for FlateInflater {
    fn default() -> Self {
        Self::new()
    }
}

impl FlateInflater {
    pub fn new() -> Self {
        Self {
            inner: flate2::Decompress::new(true),
        }
    }
}

impl Inflater for FlateInflater {
    fn inflate(&mut self, chunk: &[u8], out: &mut Vec<u8>, cap: usize) -> Result<(), String> {
        let mut consumed = 0usize;
        loop {
            if out.len() > cap {
                return Err(format!("inflated message exceeds cap {cap}"));
            }
            // decompress_vec hanya memakai spare capacity output.
            if out.capacity() - out.len() < 64 * 1024 {
                out.reserve(64 * 1024);
            }
            let before_in = self.inner.total_in();
            let before_out = self.inner.total_out();
            let status = self
                .inner
                .decompress_vec(&chunk[consumed..], out, flate2::FlushDecompress::None)
                .map_err(|err| format!("zlib inflate failed: {err}"))?;
            consumed += (self.inner.total_in() - before_in) as usize;
            let produced = self.inner.total_out() - before_out;
            if status == flate2::Status::StreamEnd {
                // zlib-stream Discord tidak pernah berakhir; bila
                // berakhir, konteks berikutnya mulai segar.
                self.reset();
                return Ok(());
            }
            let consumed_delta = (self.inner.total_in() - before_in) as usize;
            if produced == 0 && consumed_delta == 0 {
                // Butuh input berikutnya (atau output sudah terkuras).
                return Ok(());
            }
            if consumed >= chunk.len() && produced == 0 {
                return Ok(());
            }
        }
    }

    fn reset(&mut self) {
        self.inner = flate2::Decompress::new(true);
    }
}

// ---------------------------------------------------------------------------
// Koneksi: TCP (+ TLS rustls) dan handshake HTTP Upgrade
// ---------------------------------------------------------------------------

enum Stream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(stream) => stream.read(buf),
            Stream::Tls(stream) => stream.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(stream) => stream.write(buf),
            Stream::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Plain(stream) => stream.flush(),
            Stream::Tls(stream) => stream.flush(),
        }
    }
}

fn is_timeout(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

/// Buka koneksi ke target + handshake WebSocket. Mengembalikan
/// stream dan byte sisa sesudah header respons (frame yang sudah
/// tiba bersama respons 101).
fn connect(
    target: &GatewayTarget,
    use_tls: bool,
    rng: &mut Rng,
) -> Result<(Stream, Vec<u8>), String> {
    let address = (target.host.as_str(), target.port)
        .to_socket_addrs()
        .map_err(|err| format!("resolve {}:{} failed: {err}", target.host, target.port))?
        .next()
        .ok_or_else(|| {
            format!(
                "resolve {}:{} returned no address",
                target.host, target.port
            )
        })?;
    let tcp = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)
        .map_err(|err| format!("connect {address} failed: {err}"))?;
    tcp.set_nodelay(true).ok();
    tcp.set_read_timeout(Some(READ_TIMEOUT)).ok();
    tcp.set_write_timeout(Some(CONNECT_TIMEOUT)).ok();

    let mut stream = if use_tls {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let config = rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let server_name = rustls::pki_types::ServerName::try_from(target.host.clone())
            .map_err(|err| format!("invalid TLS server name {}: {err}", target.host))?;
        let conn = rustls::ClientConnection::new(Arc::new(config), server_name)
            .map_err(|err| format!("TLS setup failed: {err}"))?;
        Stream::Tls(Box::new(rustls::StreamOwned::new(conn, tcp)))
    } else {
        Stream::Plain(tcp)
    };

    use base64::Engine;
    let mut key_bytes = [0u8; 16];
    rng.fill(&mut key_bytes);
    let key = base64::engine::general_purpose::STANDARD.encode(key_bytes);
    let host_header = if (use_tls && target.port == 443) || (!use_tls && target.port == 80) {
        target.host.clone()
    } else {
        format!("{}:{}", target.host, target.port)
    };
    let request = format!(
        "GET {path} HTTP/1.1\r\n\
         Host: {host_header}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: {key}\r\n\
         Sec-WebSocket-Version: 13\r\n\
         User-Agent: samp-discord (samp-server-rust)\r\n\
         \r\n",
        path = target.path,
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|err| format!("websocket handshake write failed: {err}"))?;
    stream
        .flush()
        .map_err(|err| format!("websocket handshake flush failed: {err}"))?;

    let expected_accept = websocket_accept(&key);
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let mut received: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = find_header_end(&received) {
            let head = String::from_utf8_lossy(&received[..end]).into_owned();
            validate_handshake(&head, &expected_accept)?;
            let leftover = received[end + 4..].to_vec();
            return Ok((stream, leftover));
        }
        if received.len() > 16 * 1024 {
            return Err("websocket handshake response too large".into());
        }
        if Instant::now() >= deadline {
            return Err("websocket handshake timed out".into());
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err("websocket handshake: connection closed".into()),
            Ok(n) => received.extend_from_slice(&chunk[..n]),
            Err(err) if is_timeout(&err) => continue,
            Err(err) => return Err(format!("websocket handshake read failed: {err}")),
        }
    }
}

fn find_header_end(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|window| window == b"\r\n\r\n")
}

fn validate_handshake(head: &str, expected_accept: &str) -> Result<(), String> {
    let mut lines = head.lines();
    let status = lines.next().unwrap_or("");
    let code: u32 = status
        .split_whitespace()
        .nth(1)
        .and_then(|part| part.parse().ok())
        .unwrap_or(0);
    if code != 101 {
        return Err(format!("websocket upgrade rejected: {status}"));
    }
    let mut accept_ok = false;
    let mut upgrade_ok = false;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let value = value.trim();
            match name.trim().to_ascii_lowercase().as_str() {
                "sec-websocket-accept" => accept_ok = value == expected_accept,
                "upgrade" => upgrade_ok = value.eq_ignore_ascii_case("websocket"),
                _ => {}
            }
        }
    }
    if !upgrade_ok {
        return Err("websocket upgrade response lacks Upgrade: websocket".into());
    }
    if !accept_ok {
        return Err("websocket upgrade response has wrong Sec-WebSocket-Accept".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// start(): bangun state machine, jalankan loop di spawn_async host
// ---------------------------------------------------------------------------

/// Mulai transport gateway. `token`/`intents`/`compress` dari config
/// plugin; URL dari `Inner.gateway_url` (kosong = bawaan Discord).
/// `raw`/`expose_voice` diteruskan ke dispatch tiap event.
/// Panggilan kedua selagi loop berjalan diabaikan (log peringatan).
pub fn start(
    host: Host,
    state: Shared,
    token: String,
    intents: u64,
    compress: bool,
    raw: bool,
    expose_voice: bool,
) {
    if RUNNING.swap(true, Ordering::Relaxed) {
        host.log_warn("discord gateway transport already running; start ignored");
        return;
    }
    STOP_REQUESTED.store(false, Ordering::Relaxed);
    let (sender, receiver) = channel::<GatewaySend>();
    *sender_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(sender);

    let gateway_url = {
        let inner = lock(&state);
        if inner.gateway_url.trim().is_empty() {
            DEFAULT_GATEWAY_URL.to_string()
        } else {
            inner.gateway_url.clone()
        }
    };
    let use_tls = !gateway_url.trim_start().starts_with("ws://");

    let mut config = GatewayConfig::new(token);
    config.intents = Intents::from_bits(intents.min(u64::from(u32::MAX)) as u32);
    config.compress = compress;
    config.gateway_url = gateway_url;

    host.spawn_async(move || {
        let mut runner = Runner::new(host, state, config, use_tls, raw, expose_voice, receiver);
        runner.run();
        *sender_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
        RUNNING.store(false, Ordering::Relaxed);
    });
}

struct QueuedWrite {
    kind: crate::gateway::WriteKind,
    payload: String,
}

struct Runner {
    host: Host,
    state: Shared,
    gateway: Gateway,
    use_tls: bool,
    raw: bool,
    expose_voice: bool,
    receiver: Receiver<GatewaySend>,
    stream: Option<Stream>,
    decoder: frame::Decoder,
    assembler: frame::Assembler,
    inflater: FlateInflater,
    queue: VecDeque<QueuedWrite>,
    tokens: f64,
    last_refill: Instant,
    started: Instant,
    rng: Rng,
    heartbeat_at: Option<Instant>,
    /// Presence terakhir yang terlihat di Inner (status, activities JSON).
    seen_presence: (String, String),
}

impl Runner {
    fn new(
        host: Host,
        state: Shared,
        config: GatewayConfig,
        use_tls: bool,
        raw: bool,
        expose_voice: bool,
        receiver: Receiver<GatewaySend>,
    ) -> Self {
        let mut gateway = Gateway::new(config);
        // Presence awal dari Inner masuk state machine sebelum
        // identify pertama (identify membawanya, READY me-replay).
        let (status, activities) = {
            let inner = lock(&state);
            (inner.presence_status.clone(), inner.activity.clone())
        };
        let seen_presence = (status.clone(), activities.to_string());
        let _ = gateway.update_presence_json(presence_object(&status, activities));
        Self {
            host,
            state,
            gateway,
            use_tls,
            raw,
            expose_voice,
            receiver,
            stream: None,
            decoder: frame::Decoder::default(),
            assembler: frame::Assembler::default(),
            inflater: FlateInflater::new(),
            queue: VecDeque::new(),
            tokens: TOKEN_BUCKET_CAPACITY,
            last_refill: Instant::now(),
            started: Instant::now(),
            rng: Rng::new(),
            heartbeat_at: None,
            seen_presence,
        }
    }

    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }

    fn run(&mut self) {
        let actions = self.gateway.begin_connect();
        self.handle_actions(actions);
        while !STOP_REQUESTED.load(Ordering::Relaxed) && !self.gateway.fatal_stop() {
            self.poll_external();
            self.poll_presence();
            self.read_socket();
            self.timers();
            self.pump_writes();
            if self.stream.is_none() {
                // Menunggu reconnect: jangan busy-loop; tick di
                // timers() yang menembakkan reconnect saat jatuh tempo.
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        if STOP_REQUESTED.load(Ordering::Relaxed) {
            let actions = self
                .gateway
                .disconnect(false, self.now_ms(), self.rng.jitter());
            self.handle_actions(actions);
        } else {
            self.host
                .log_warn("discord gateway stopped (fatal close code); not reconnecting");
            let actions = self.gateway.stop();
            self.handle_actions(actions);
        }
        self.stream = None;
        self.queue.clear();
    }

    // -- aksi state machine -------------------------------------------------

    fn handle_actions(&mut self, actions: Vec<GatewayAction>) {
        for action in actions {
            match action {
                GatewayAction::Connect { target } => self.connect_to(&target),
                GatewayAction::Send { kind, payload } => self.enqueue(kind, payload),
                GatewayAction::ScheduleHeartbeat { delay_ms } => {
                    self.heartbeat_at = Some(Instant::now() + Duration::from_millis(delay_ms));
                }
                GatewayAction::ScheduleReconnect { .. } => {
                    // Jatuh tempo dipegang state machine; tick() menembak.
                }
                GatewayAction::Close { code } => {
                    if code != 0 {
                        self.write_frame(frame::OP_CLOSE, &code.to_be_bytes());
                    }
                    self.stream = None;
                    self.decoder = frame::Decoder::default();
                    self.assembler.reset();
                    self.queue.clear();
                    self.heartbeat_at = None;
                }
                GatewayAction::ResetInflater => self.inflater.reset(),
                GatewayAction::Dispatch(event) => {
                    let host = self.host;
                    let state = self.state.clone();
                    let (raw, expose) = (self.raw, self.expose_voice);
                    self.host.post_main_thread(move || {
                        crate::events::dispatch_event(&host, &state, event, raw, expose);
                    });
                }
                GatewayAction::Warning(message) => {
                    self.host.log_warn(&format!("discord gateway: {message}"));
                }
            }
        }
    }

    fn connect_to(&mut self, target: &GatewayTarget) {
        self.queue.clear();
        self.decoder = frame::Decoder::default();
        self.assembler.reset();
        self.inflater.reset();
        self.tokens = TOKEN_BUCKET_CAPACITY;
        self.last_refill = Instant::now();
        match connect(target, self.use_tls, &mut self.rng) {
            Ok((stream, leftover)) => {
                self.stream = Some(stream);
                if !leftover.is_empty() {
                    self.decoder.push(&leftover);
                }
                let actions = self.gateway.on_socket_open(self.now_ms());
                self.handle_actions(actions);
                self.drain_frames();
            }
            Err(err) => {
                self.host
                    .log_warn(&format!("discord gateway connect failed: {err}"));
                let actions = self
                    .gateway
                    .on_close(None, self.now_ms(), self.rng.jitter());
                self.handle_actions(actions);
            }
        }
    }

    fn connection_lost(&mut self, code: Option<u16>) {
        self.stream = None;
        self.decoder = frame::Decoder::default();
        self.assembler.reset();
        self.queue.clear();
        self.heartbeat_at = None;
        let actions = self
            .gateway
            .on_close(code, self.now_ms(), self.rng.jitter());
        self.handle_actions(actions);
    }

    // -- antrean tulis -------------------------------------------------------

    fn enqueue(&mut self, kind: crate::gateway::WriteKind, payload: String) {
        use crate::gateway::WriteKind;
        if kind != WriteKind::Control && !self.gateway.is_ready() {
            return;
        }
        if kind == WriteKind::Control && self.stream.is_none() {
            return;
        }
        if kind == WriteKind::Presence {
            if let Some(existing) = self
                .queue
                .iter_mut()
                .find(|entry| entry.kind == WriteKind::Presence)
            {
                existing.payload = payload;
                return;
            }
        }
        if self.queue.len() >= MAX_QUEUED_WRITES && kind != WriteKind::Control {
            let drop_at = self
                .queue
                .iter()
                .position(|entry| entry.kind == WriteKind::Presence)
                .or_else(|| {
                    self.queue
                        .iter()
                        .position(|entry| entry.kind == WriteKind::Normal)
                });
            match drop_at {
                Some(index) => {
                    self.queue.remove(index);
                    self.host
                        .log_warn("discord gateway write queue full; dropped oldest payload");
                }
                None => return,
            }
        }
        self.queue.push_back(QueuedWrite { kind, payload });
    }

    fn pump_writes(&mut self) {
        use crate::gateway::WriteKind;
        loop {
            if self.stream.is_none() || self.queue.is_empty() {
                return;
            }
            // Kontrol melompati antrean, bebas token-bucket.
            let index = match self
                .queue
                .iter()
                .position(|entry| entry.kind == WriteKind::Control)
            {
                Some(index) => index,
                None => {
                    self.refill_tokens();
                    if self.tokens < 1.0 {
                        return;
                    }
                    self.tokens -= 1.0;
                    0
                }
            };
            let entry = self.queue.remove(index).expect("index valid");
            if !self.write_frame(frame::OP_TEXT, entry.payload.as_bytes()) {
                self.connection_lost(None);
                return;
            }
        }
    }

    fn refill_tokens(&mut self) {
        let elapsed = self.last_refill.elapsed().as_secs_f64();
        if elapsed > 0.0 {
            self.tokens =
                (self.tokens + elapsed * TOKEN_BUCKET_REFILL_PER_SEC).min(TOKEN_BUCKET_CAPACITY);
            self.last_refill = Instant::now();
        }
    }

    fn write_frame(&mut self, opcode: u8, payload: &[u8]) -> bool {
        let Some(stream) = self.stream.as_mut() else {
            return false;
        };
        let mut mask_key = [0u8; 4];
        self.rng.fill(&mut mask_key);
        let bytes = frame::encode(opcode, payload, mask_key);
        stream.write_all(&bytes).is_ok() && stream.flush().is_ok()
    }

    // -- input eksternal + presence Inner ------------------------------------

    fn poll_external(&mut self) {
        while let Ok(send) = self.receiver.try_recv() {
            use crate::gateway::WriteKind;
            if send.kind == WriteKind::Presence {
                // Simpan ke state machine: terkirim sekarang bila
                // Ready, selain itu replay sesudah READY/RESUMED.
                match serde_json::from_str::<Json>(&send.payload) {
                    Ok(payload) => {
                        let presence = payload.get("d").cloned().unwrap_or(Json::Null);
                        match self.gateway.update_presence_json(presence) {
                            Ok(actions) => self.handle_actions(actions),
                            Err(err) => self
                                .host
                                .log_warn(&format!("discord gateway presence rejected: {err:?}")),
                        }
                    }
                    Err(_) => {}
                }
            } else {
                self.enqueue(send.kind, send.payload);
            }
        }
    }

    fn poll_presence(&mut self) {
        let (status, activities) = {
            let inner = lock(&self.state);
            (inner.presence_status.clone(), inner.activity.clone())
        };
        let seen = (status.clone(), activities.to_string());
        if seen != self.seen_presence {
            self.seen_presence = seen;
            if let Ok(actions) = self
                .gateway
                .update_presence_json(presence_object(&status, activities))
            {
                self.handle_actions(actions);
            }
        }
    }

    // -- baca socket + timer --------------------------------------------------

    fn read_socket(&mut self) {
        let Some(stream) = self.stream.as_mut() else {
            return;
        };
        let mut chunk = [0u8; 16 * 1024];
        match stream.read(&mut chunk) {
            Ok(0) => self.connection_lost(None),
            Ok(n) => {
                self.decoder.push(&chunk[..n]);
                self.drain_frames();
            }
            Err(err) if is_timeout(&err) => {}
            Err(_) => self.connection_lost(None),
        }
    }

    fn drain_frames(&mut self) {
        loop {
            if self.stream.is_none() {
                return;
            }
            match self.decoder.next_frame() {
                Ok(Some(frame)) => {
                    if !self.handle_frame(frame) {
                        return;
                    }
                }
                Ok(None) => return,
                Err(err) => {
                    self.host
                        .log_warn(&format!("discord gateway protocol error: {err}"));
                    self.write_frame(frame::OP_CLOSE, &1002u16.to_be_bytes());
                    self.connection_lost(Some(1002));
                    return;
                }
            }
        }
    }

    /// `false` = koneksi berakhir saat menangani frame ini.
    fn handle_frame(&mut self, frame: frame::Frame) -> bool {
        match frame.opcode {
            frame::OP_PING => self.write_frame(frame::OP_PONG, &frame.payload),
            frame::OP_PONG => true,
            frame::OP_CLOSE => {
                let code = if frame.payload.len() >= 2 {
                    Some(u16::from_be_bytes([frame.payload[0], frame.payload[1]]))
                } else {
                    None
                };
                // Balas close lalu serahkan keputusan reconnect ke
                // state machine (kode fatal menghentikan loop).
                let reply = code.unwrap_or(1000).to_be_bytes();
                self.write_frame(frame::OP_CLOSE, &reply);
                self.connection_lost(code);
                false
            }
            frame::OP_TEXT | frame::OP_BINARY | frame::OP_CONTINUATION => {
                match self.assembler.feed(frame) {
                    Ok(Some((kind, message))) => {
                        let now_ms = self.now_ms();
                        let jitter = self.rng.jitter();
                        let actions = if kind == frame::OP_TEXT {
                            match String::from_utf8(message) {
                                Ok(text) => self.gateway.on_text(&text, now_ms, jitter),
                                Err(_) => {
                                    self.host
                                        .log_warn("discord gateway: invalid UTF-8 text frame");
                                    return true;
                                }
                            }
                        } else {
                            self.gateway
                                .on_binary(&message, &mut self.inflater, now_ms, jitter)
                        };
                        self.handle_actions(actions);
                        true
                    }
                    Ok(None) => true,
                    Err(err) => {
                        self.host
                            .log_warn(&format!("discord gateway protocol error: {err}"));
                        self.write_frame(frame::OP_CLOSE, &1002u16.to_be_bytes());
                        self.connection_lost(Some(1002));
                        false
                    }
                }
            }
            _ => {
                self.host.log_warn("discord gateway: unknown frame opcode");
                self.write_frame(frame::OP_CLOSE, &1002u16.to_be_bytes());
                self.connection_lost(Some(1002));
                false
            }
        }
    }

    fn timers(&mut self) {
        if let Some(at) = self.heartbeat_at {
            if Instant::now() >= at {
                self.heartbeat_at = None;
                let actions = self
                    .gateway
                    .on_heartbeat_timer(self.now_ms(), self.rng.jitter());
                self.handle_actions(actions);
            }
        }
        let actions = self.gateway.tick(self.now_ms(), self.rng.jitter());
        if !actions.is_empty() {
            self.handle_actions(actions);
        }
    }
}

fn presence_object(status: &str, activities: Json) -> Json {
    let status = match status {
        "online" | "idle" | "dnd" | "invisible" | "offline" => status,
        _ => "online",
    };
    json!({
        "since": null,
        "activities": if activities.is_array() { activities } else { json!([]) },
        "status": status,
        "afk": false,
    })
}

#[cfg(test)]
mod tests {
    use super::frame::{
        Assembler, Decoder, OP_BINARY, OP_CLOSE, OP_CONTINUATION, OP_PING, OP_PONG, OP_TEXT,
    };
    use super::*;
    use crate::ctx::Inner;
    use crate::events::test_support::{serial, FakeHost};
    use std::net::TcpListener;

    #[test]
    fn accept_key_vektor_rfc6455() {
        assert_eq!(
            websocket_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn frame_roundtrip_semua_kelas_panjang_dan_mask() {
        for len in [0usize, 1, 125, 126, 1000, 65535, 65536] {
            let payload: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let wire = frame::encode(OP_TEXT, &payload, [0x11, 0x22, 0x33, 0x44]);
            assert_eq!(wire[1] & 0x80, 0x80, "client frame wajib mask");
            let mut decoder = Decoder::default();
            // Beri makan sepotong-sepotong: frame hanya utuh di akhir.
            let (head, tail) = wire.split_at(wire.len() / 2);
            decoder.push(head);
            assert!(decoder.next_frame().unwrap().is_none());
            decoder.push(tail);
            let decoded = decoder.next_frame().unwrap().expect("frame utuh");
            assert!(decoded.fin);
            assert_eq!(decoded.opcode, OP_TEXT);
            assert_eq!(decoded.payload, payload);
            assert_eq!(decoder.buffered_len(), 0);
        }
        // Frame server tanpa mask + dua frame dalam satu chunk.
        let mut wire = frame::encode_fin(true, OP_PING, b"hi", None);
        wire.extend(frame::encode_fin(
            true,
            OP_CLOSE,
            &1000u16.to_be_bytes(),
            None,
        ));
        let mut decoder = Decoder::default();
        decoder.push(&wire);
        let ping = decoder.next_frame().unwrap().unwrap();
        assert_eq!(
            (ping.opcode, ping.payload.as_slice()),
            (OP_PING, b"hi".as_slice())
        );
        let close = decoder.next_frame().unwrap().unwrap();
        assert_eq!(close.opcode, OP_CLOSE);
        assert_eq!(
            u16::from_be_bytes([close.payload[0], close.payload[1]]),
            1000
        );
        // Frame kontrol terfragmentasi ditolak.
        let bad = frame::encode_fin(false, OP_PING, b"x", None);
        let mut decoder = Decoder::default();
        decoder.push(&bad);
        assert!(decoder.next_frame().is_err());
    }

    #[test]
    fn fragmentasi_pesan_dirakit() {
        let mut assembler = Assembler::default();
        let first = frame::Frame {
            fin: false,
            opcode: OP_BINARY,
            payload: b"hel".to_vec(),
        };
        assert!(assembler.feed(first).unwrap().is_none());
        let second = frame::Frame {
            fin: true,
            opcode: OP_CONTINUATION,
            payload: b"lo".to_vec(),
        };
        let (kind, message) = assembler.feed(second).unwrap().unwrap();
        assert_eq!(kind, OP_BINARY);
        assert_eq!(message, b"hello");
        // Continuation tanpa awal = error protokol.
        let orphan = frame::Frame {
            fin: true,
            opcode: OP_CONTINUATION,
            payload: vec![],
        };
        assert!(assembler.feed(orphan).is_err());
    }

    #[test]
    fn inflater_zlib_stream_konteks_bersama() {
        let mut compressor = flate2::Compress::new(flate2::Compression::default(), true);
        let mut compress_sync = |data: &[u8]| -> Vec<u8> {
            let mut out = Vec::with_capacity(4096);
            compressor
                .compress_vec(data, &mut out, flate2::FlushCompress::Sync)
                .unwrap();
            out
        };
        let msg1 = br#"{"op":0,"t":"READY","d":{"session_id":"abc"}}"#;
        let msg2 = br#"{"op":0,"t":"MESSAGE_CREATE","d":{"content":"halo"}}"#;
        let chunk1 = compress_sync(msg1);
        let chunk2 = compress_sync(msg2);
        assert!(chunk1.ends_with(&[0, 0, 0xFF, 0xFF]));

        let mut inflater = FlateInflater::new();
        let mut out = Vec::new();
        inflater.inflate(&chunk1, &mut out, 1 << 20).unwrap();
        assert_eq!(out, msg1);
        out.clear();
        inflater.inflate(&chunk2, &mut out, 1 << 20).unwrap();
        assert_eq!(out, msg2);
        // Reset: konteks baru bisa membaca stream baru dari awal.
        inflater.reset();
        let mut fresh = flate2::Compress::new(flate2::Compression::default(), true);
        let mut chunk3 = Vec::with_capacity(4096);
        fresh
            .compress_vec(msg1, &mut chunk3, flate2::FlushCompress::Sync)
            .unwrap();
        out.clear();
        inflater.inflate(&chunk3, &mut out, 1 << 20).unwrap();
        assert_eq!(out, msg1);
    }

    #[test]
    fn send_gateway_payload_validasi_tanpa_transport() {
        let _guard = serial();
        stop_gateway();
        let deadline = Instant::now() + Duration::from_secs(10);
        while is_running() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        let state: Shared = Arc::new(Mutex::new(Inner::default()));
        assert!(!send_gateway_payload(&state, json!({"d": {}})));
        assert!(!send_gateway_payload(&state, json!("bukan objek")));
        let big = json!({"op": 8, "d": {"query": "x".repeat(5000)}});
        assert!(!send_gateway_payload(&state, big));
        // Bentuk valid tapi transport tidak berjalan.
        assert!(!send_gateway_payload(
            &state,
            json!({"op": 8, "d": {"guild_id": "1"}})
        ));
    }

    fn server_read_frame(stream: &mut TcpStream, decoder: &mut Decoder) -> frame::Frame {
        let mut chunk = [0u8; 4096];
        loop {
            if let Some(frame) = decoder.next_frame().unwrap() {
                return frame;
            }
            let n = stream.read(&mut chunk).expect("server read");
            assert!(n > 0, "client menutup koneksi lebih awal");
            decoder.push(&chunk[..n]);
        }
    }

    #[test]
    fn mock_gateway_handshake_hello_identify_ready_forward() {
        let _guard = serial();
        crate::events::reset_dispatch_state();
        let fake = FakeHost::new(true);
        let host = fake.host();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (event_tx, event_rx) = channel::<String>();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            // Handshake HTTP Upgrade.
            let mut received = Vec::new();
            let mut chunk = [0u8; 2048];
            let head_end = loop {
                if let Some(end) = find_header_end(&received) {
                    break end;
                }
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0);
                received.extend_from_slice(&chunk[..n]);
            };
            let head = String::from_utf8_lossy(&received[..head_end]).into_owned();
            assert!(
                head.starts_with("GET /?v=10&encoding=json HTTP/1.1"),
                "{head}"
            );
            let key = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.trim()
                        .eq_ignore_ascii_case("sec-websocket-key")
                        .then(|| value.trim().to_string())
                })
                .expect("Sec-WebSocket-Key ada");
            let response = format!(
                "HTTP/1.1 101 Switching Protocols\r\n\
                 Upgrade: websocket\r\n\
                 Connection: Upgrade\r\n\
                 Sec-WebSocket-Accept: {}\r\n\
                 \r\n",
                websocket_accept(&key)
            );
            stream.write_all(response.as_bytes()).unwrap();

            let mut decoder = Decoder::default();
            decoder.push(&received[head_end + 4..]);

            // Hello -> client wajib Identify.
            let hello = frame::encode_fin(
                true,
                OP_TEXT,
                br#"{"op":10,"d":{"heartbeat_interval":60000}}"#,
                None,
            );
            stream.write_all(&hello).unwrap();
            let identify = server_read_frame(&mut stream, &mut decoder);
            assert_eq!(identify.opcode, OP_TEXT);
            let identify: Json = serde_json::from_slice(&identify.payload).unwrap();
            assert_eq!(identify["op"], json!(2));
            assert_eq!(identify["d"]["token"], json!("test-token"));
            assert_eq!(identify["d"]["intents"], json!(513));
            event_tx.send("identify".into()).unwrap();

            // READY -> forward DCC_OnReady di sisi client.
            let ready = json!({
                "op": 0, "s": 1, "t": "READY",
                "d": {
                    "session_id": "sess-mock",
                    "resume_gateway_url": "wss://gateway.discord.gg",
                    "application": {"id": "222222222222222222", "flags": 0},
                    "user": {"id": "111111111111111111", "username": "mockbot", "bot": true},
                    "guilds": [],
                    "private_channels": []
                }
            });
            stream
                .write_all(&frame::encode_fin(
                    true,
                    OP_TEXT,
                    ready.to_string().as_bytes(),
                    None,
                ))
                .unwrap();

            // Payload eksternal op 8 dari send_gateway_payload.
            // Presence replay op 3 sesudah READY boleh mendahului.
            let request = loop {
                let frame = server_read_frame(&mut stream, &mut decoder);
                let payload: Json = serde_json::from_slice(&frame.payload).unwrap();
                if payload["op"] == json!(3) {
                    continue;
                }
                break payload;
            };
            assert_eq!(request["op"], json!(8));
            assert_eq!(request["d"]["guild_id"], json!("333333333333333333"));
            event_tx.send("op8".into()).unwrap();

            // Ping server -> pong client payload sama.
            stream
                .write_all(&frame::encode_fin(true, OP_PING, b"ping-1", None))
                .unwrap();
            let pong = server_read_frame(&mut stream, &mut decoder);
            assert_eq!(pong.opcode, OP_PONG);
            assert_eq!(pong.payload, b"ping-1");
            event_tx.send("pong".into()).unwrap();

            // stop_gateway() -> close 1000 dari client.
            let close = server_read_frame(&mut stream, &mut decoder);
            assert_eq!(close.opcode, OP_CLOSE);
            assert_eq!(
                u16::from_be_bytes([close.payload[0], close.payload[1]]),
                1000
            );
            event_tx.send("close".into()).unwrap();
        });

        let state: Shared = Arc::new(Mutex::new(Inner {
            gateway_url: format!("ws://127.0.0.1:{port}/?v=10&encoding=json"),
            ..Inner::default()
        }));
        start(
            host,
            state.clone(),
            "test-token".to_string(),
            513,
            false,
            false,
            false,
        );

        assert_eq!(
            event_rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            "identify"
        );
        // READY dispatch -> forward menyala (post_main_thread inline
        // di FakeHost) dan Inner terisi.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if fake.record.lock().unwrap().names().contains(&"DCC_OnReady") {
                break;
            }
            assert!(Instant::now() < deadline, "DCC_OnReady tidak menyala");
            std::thread::sleep(Duration::from_millis(10));
        }
        {
            let inner = lock(&state);
            assert!(inner.ready);
            assert_eq!(inner.bot_id, "111111111111111111");
            assert_eq!(inner.application_id, "222222222222222222");
        }
        assert!(gateway_sender().is_some());
        assert!(send_gateway_payload(
            &state,
            json!({"op": 8, "d": {"guild_id": "333333333333333333", "query": "", "limit": 0}})
        ));
        assert_eq!(
            event_rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            "op8"
        );
        assert_eq!(
            event_rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            "pong"
        );

        stop_gateway();
        assert_eq!(
            event_rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            "close"
        );
        server.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while is_running() {
            assert!(Instant::now() < deadline, "loop transport tidak berhenti");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(gateway_sender().is_none());
        assert!(!send_gateway_payload(
            &state,
            json!({"op": 8, "d": {"guild_id": "1"}})
        ));
    }
}
