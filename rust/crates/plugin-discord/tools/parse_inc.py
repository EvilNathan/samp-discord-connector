#!/usr/bin/env python3
"""Parse discord-connector.inc (samp-discord-api C++) -> ledger QA port Rust.

Sumber kebenaran: build/artifact/pawno/include/discord-connector.inc di repo
samp-discord-connector-extended (574 native + 83 forward, versi 0.3.9).
Skrip ini:
  * mem-parse native/forward/enum/stock/#define DCC_* dari .inc,
  * mengklasifikasi tiap native/forward ke satu domain QA,
  * memetakan tiap native ke file natives*.cpp asal di src/ C++
    (definisi AMX_DEFINE_NATIVE_IMPL / makro *_GETTER, lalu registrasi
    AMX_DEFINE_NATIVE, lalu penyebutan utuh pertama),
  * mencetak hitungan per domain + total + anomali signature,
  * GAGAL (exit 1) bila total != 574 native / 83 forward atau ada duplikat,
  * dengan --write-ledger menulis ulang ../QA-LEDGER.md dari hasil parse
    (PERINGATAN: kolom status ditulis ulang jadi BELUM semua; jangan jalankan
    sesudah status mulai diisi kecuali memang mau reset),
  * dengan --verify-ledger memeriksa signature di QA-LEDGER.md persis sama
    dengan .inc (tanpa mengubah file).

Contoh:
  python3 tools/parse_inc.py
  python3 tools/parse_inc.py --write-ledger
  python3 tools/parse_inc.py --verify-ledger
  python3 tools/parse_inc.py --inc /path/discord-connector.inc --src /path/src
"""
from __future__ import annotations

import argparse
import re
import sys
from collections import Counter, OrderedDict
from dataclasses import dataclass, field
from pathlib import Path

EXPECTED_NATIVES = 574
EXPECTED_FORWARDS = 83

DOMAINS = [
    "channel", "message", "user", "role", "guild", "member", "emoji",
    "webhook", "interaction", "automod", "application", "bot", "misc",
    "generic",
]

DEFAULT_INC = (
    Path.home()
    / "workspace/samp-discord-connector-extended/build/artifact/pawno/include"
    / "discord-connector.inc"
)
LEDGER = Path(__file__).resolve().parent.parent / "QA-LEDGER.md"

# ---------------------------------------------------------------------------
# Klasifikasi domain. Urutan penting: override eksplisit dulu, lalu aturan
# regex pertama yang cocok. Nama yang diperiksa = nama tanpa awalan DCC_
# (forward tetap memakai bentuk On...). Invite mandiri (GetInvite dsb.) masuk
# webhook mengikuti fragment webhook.inc.txt asalnya; invite berawalan
# Guild/Channel tetap guild/channel. Embed builder/setter lokal masuk misc,
# kirim embed masuk message/interaction. Lobby + Permission + EscapeMarkdown
# masuk misc (tidak ada domain sendiri di daftar QA). Scheduled event masuk
# guild, SKU/entitlement/subscription masuk application, sticker/soundboard
# masuk emoji, command/component/modal/autocomplete masuk interaction.
# ---------------------------------------------------------------------------
OVERRIDES = {
    "ModifyCurrentApplicationEventWebhooks": "application",
    "GetBotApplicationFlags": "bot",
    "FetchGateway": "bot",
    "FetchGatewayBot": "bot",
    "LeaveGuild": "user",
    "IsGuildUserBanned": "guild",
    "CreateGuildMemberBan": "guild",
    "RemoveGuildMemberBan": "guild",
    "BulkBanGuildMembers": "guild",
    "FetchGuildMemberVerification": "guild",
    "ModifyGuildMemberVerification": "guild",
    "GetGuildRoleMemberCounts": "role",
    "FetchChannelRolePermissions": "channel",
    "FetchChannelMemberPermissions": "channel",
    "FetchGuildScheduledEventUsers": "guild",
    "OnChannelPinsUpdate": "message",
    "GetRoleUnicodeEmoji": "role",
    "FetchVoiceRegions": "guild",
    "OnRawGatewayEvent": "generic",
    # Getter field guild yang namanya mengandung Channel/Message/Member.
    "GetGuildSystemChannelId": "guild",
    "GetGuildRulesChannelId": "guild",
    "GetGuildPublicUpdatesChannelId": "guild",
    "GetGuildAfkChannelId": "guild",
    "GetGuildWidgetChannelId": "guild",
    "GetGuildSystemChannelFlags": "guild",
    "GetGuildDefaultMessageNotifications": "guild",
    "GetGuildApproximateMemberCount": "guild",
    "GetGuildApproximatePresenceCount": "guild",
    "GetCachedInviteChannel": "guild",
    "OnGuildScheduledEventUserAdd": "guild",
    "OnGuildScheduledEventUserRemove": "guild",
    "GetMessageRoleMentionCount": "message",
    "GetMessageRoleMention": "message",
    "RemoveMessageEmojiReactions": "message",
    "GetCachedGuildSoundCount": "emoji",
    "GetCachedGuildSound": "emoji",
    "IsUserBot": "user",
    "GetCachedVoiceStateFlags": "channel",
}

# (domain, regex) — dicoba berurutan, yang pertama cocok menang.
RULES: list[tuple[str, str]] = [
    ("generic", r"^(SendRestRequest|UploadRestFile|Json)"),
    ("automod", r"AutoMod|AutoModeration"),
    ("misc", r"^Lobby|Lobby(Member|Message|Invite|Channel)|^(Create|Fetch|Modify|Delete|Link|Leave|Send|Add|Remove|Bulk)Lobby|CreateOrJoinLobby"),
    ("interaction", r"Interaction|ApplicationCommand|CommandPermissions|^(Create|Delete)Command$|AddCommandOption|Component|Modal|Button|SelectMenu|TextInput|FileUpload|ActionRow|Autocomplete|AutoDefer"),
    ("webhook", r"Webhook|Execute(Slack|GitHub)|^(Get|Delete)Invite|InviteTargetUsers|^(Update|Add|Remove|BulkAdd|BulkDelete)Invite|OnInvite"),
    ("emoji", r"Emoji|Sticker|Soundboard"),
    ("application", r"Application|OAuth2|Entitlement|Sku|Subscription|TestEntitlement|TeamIconCdnUrl"),
    ("bot", r"Bot|Shard|^On(Ready|Resumed|RateLimited)$"),
    ("channel", r"Thread|StageInstance"),
    ("member", r"GuildMember|Member|VoiceState|Presence|GuildMembersChunk"),
    ("role", r"Role"),
    ("message", r"Message|Poll|PinMessage|UnpinMessage|FetchChannelPins|Reaction|TypingStart|Crosspost"),
    ("channel", r"Channel|Forum|VoiceChannel|CachedVoice|GroupD[Mm]|CreateDM|PrivateChannel|RequestChannelInfo|OnChannelInfo|VoiceServer|VoiceChannel"),
    ("user", r"User|DefaultAvatarCdnUrl|CachedUser"),
    ("guild", r"Guild|Integration|AuditLog|Template|Onboarding|WelcomeScreen|Vanity|Widget|Prune|Ban|ScheduledEvent|VoiceRegions|CachedInvite|GetAllGuilds"),
    ("misc", r"EscapeMarkdown|Permission|Embed|AttachmentCdnUrl"),
]


def classify(name: str) -> tuple[str, bool]:
    """Return (domain, fell_back_to_misc)."""
    short = name[len("DCC_"):] if name.startswith("DCC_") else name
    if short in OVERRIDES:
        return OVERRIDES[short], False
    for domain, pattern in RULES:
        if re.search(pattern, short):
            return domain, False
    return "misc", True


# ---------------------------------------------------------------------------
# Cara uji minimum per baris:
#   fixture    = lokal murni / cache getter / builder / forward dari payload
#                gateway fixture; tanpa jaringan.
#   mock       = mock REST (assert method/path/body + callback status/body)
#                atau mock gateway; kontrak cukup dibuktikan tanpa token.
#   live-token = wajib token bot asli: state gateway (presence/activity/
#                voice/DM), interaksi nyata, atau lifecycle gateway.
# ---------------------------------------------------------------------------
LIVE_RE = re.compile(
    r"^DCC_(SetBot|TriggerBotTyping|CreatePrivateChannel|"
    r"GetCreatedPrivateChannel|SendInteraction|UpdateVoiceState|"
    r"RequestChannelInfo|RequestGuildMembers|SendSoundboardSound|"
    r"RequestSoundboardSounds|OnReady|OnResumed|OnRateLimited|"
    r"OnRawGatewayEvent)"
)
FIXTURE_RE = re.compile(
    r"^DCC_(Json|EscapeMarkdown|Permission|Build|CreateEmbed|DeleteEmbed|"
    r"AddEmbedField|SetEmbed|CreateEmoji|DeleteEmoji|GetEmojiName|"
    r"CreateCommand|DeleteCommand|AddCommandOption|CreateButton|"
    r"CreateSelectMenu|AddSelectMenuOption|CreateTextInput|"
    r"CreateFileUpload|CreateActionRow|AddComponentToActionRow|CreateModal|"
    r"AddModal|SetAutoDefer|GetAutoDefer|GetBotPresenceStatus|GetShardInfo)"
)
GETTER_RE = re.compile(r"^DCC_(Get|Is|Has|Find|FetchCached|ListCached)")


def test_method(entry: "Entry") -> str:
    if LIVE_RE.match(entry.name):
        return "live-token"
    if entry.kind == "forward":
        return "fixture"
    if FIXTURE_RE.match(entry.name) or "CdnUrl" in entry.name or "Cached" in entry.name and GETTER_RE.match(entry.name):
        return "fixture"
    if entry.varargs:
        return "mock"
    if GETTER_RE.match(entry.name) and (entry.ref_params or entry.string_out):
        return "fixture"
    return "mock"


@dataclass
class Entry:
    kind: str            # native | forward
    name: str
    signature: str       # persis seperti di .inc, tanpa komentar ekor
    line: int
    domain: str = ""
    fallback: bool = False
    cpp_file: str = "—"
    alias_target: str | None = None
    return_tag: str | None = None
    params: list[str] = field(default_factory=list)

    @property
    def varargs(self) -> bool:
        return "..." in self.signature

    @property
    def ref_params(self) -> list[str]:
        return [p for p in self.params if re.search(r"(?<![\w&])&[A-Za-z_]", p)]

    @property
    def string_out(self) -> list[str]:
        out = []
        names = [re.split(r"[\s\[:=]", p.strip())[-1] for p in self.params]
        has_size = any(
            re.search(r"\b(max_size|maxlen|size|path_size|value_size)\b", p)
            for p in self.params
        )
        for p in self.params:
            m = re.match(r"^(dest|path|value)(\[[^\]]*\])+$", p.strip())
            if m and has_size:
                out.append(p.strip())
        return out

    @property
    def float_typed(self) -> bool:
        # Float: di luar tag-set varargs {Float, _}
        return "Float:" in self.signature.replace("{Float, _}", "")

    @property
    def defaults(self) -> int:
        return sum(1 for p in self.params if "=" in p)

    def flags(self) -> str:
        f = []
        if self.alias_target:
            f.append(f"alias→{self.alias_target}")
        if self.varargs:
            f.append("varargs")
        if self.ref_params:
            f.append(f"ref×{len(self.ref_params)}")
        if self.string_out:
            f.append("string-out")
        if self.float_typed:
            f.append("Float")
        if self.defaults:
            f.append(f"default×{self.defaults}")
        if "][" in self.signature:
            f.append("array-2D")
        if self.return_tag:
            f.append(f"return:{self.return_tag}")
        return ", ".join(f) if f else "—"


def split_params(sig: str) -> list[str]:
    """Pisah parameter di koma tingkat atas (hormati {}, [], string)."""
    start, end = sig.index("("), sig.rindex(")")
    inner = sig[start + 1:end].strip()
    if not inner:
        return []
    parts, depth, in_str, cur = [], 0, False, ""
    for ch in inner:
        if in_str:
            cur += ch
            if ch == '"':
                in_str = False
            continue
        if ch == '"':
            in_str = True
        elif ch in "{[(":
            depth += 1
        elif ch in "}])":
            depth -= 1
        if ch == "," and depth == 0:
            parts.append(cur.strip())
            cur = ""
        else:
            cur += ch
    if cur.strip():
        parts.append(cur.strip())
    return parts


SIG_RE = re.compile(
    r"^\s*(native|forward)\s+(?:([A-Za-z_][\w]*):)?(DCC_[A-Za-z0-9_]+)\s*\("
)


def parse_inc(text: str):
    entries: list[Entry] = []
    enums: "OrderedDict[str, list[str]]" = OrderedDict()
    stocks: list[tuple[str, str, int]] = []
    defines: list[str] = []
    lines = text.splitlines()
    i = 0
    while i < len(lines):
        line = lines[i]
        m = SIG_RE.match(line)
        if m:
            sig = line.strip()
            # buang komentar ekor; signature berakhir di ';'
            sig = sig[: sig.index(";") + 1]
            e = Entry(kind=m.group(1), name=m.group(3), signature=sig,
                      line=i + 1, return_tag=m.group(2))
            alias = re.search(r"\)\s*=\s*(DCC_[A-Za-z0-9_]+)\s*;$", sig)
            if alias:
                e.alias_target = alias.group(1)
            e.params = split_params(sig)
            e.domain, e.fallback = classify(e.name)
            entries.append(e)
            i += 1
            continue
        m = re.match(r"^\s*enum\s+([A-Za-z_][\w]*)\s*$", line)
        if m:
            name, members = m.group(1), []
            i += 1
            while i < len(lines) and not lines[i].strip().startswith("};"):
                member = re.sub(r"//.*$", "", lines[i]).strip().rstrip(",")
                if member and member != "{":
                    members.append(member)
                i += 1
            enums[name] = members
            i += 1
            continue
        m = re.match(r"^\s*stock\s+(?:([A-Za-z_][\w]*):)?(DCC_[A-Za-z0-9_]+)\s*\(", line)
        if m:
            stocks.append((m.group(2), line.strip(), i + 1))
            i += 1
            continue
        m = re.match(r"^\s*#define\s+(DCC_[A-Za-z0-9_]+)\b", line)
        if m:
            defines.append(m.group(1))
        i += 1
    return entries, enums, stocks, defines


def map_cpp(entries: list[Entry], src: Path) -> tuple[list[str], list[str]]:
    """Petakan native -> file natives*.cpp. Return (unmapped, extra_impl)."""
    files = sorted(src.glob("natives*.cpp"))
    impl: dict[str, str] = {}
    registered: dict[str, str] = {}
    mentioned: dict[str, str] = {}
    for f in files:
        text = f.read_text(errors="ignore")
        for name in re.findall(r"AMX_DEFINE_NATIVE_IMPL\(\s*(DCC_\w+)", text):
            impl.setdefault(name, f.name)
        # makro getter hasil generate, mis. GUILD_STRING_GETTER(DCC_X, Field)
        for name in re.findall(r"\b[A-Z][A-Z0-9_]*_GETTER\(\s*(DCC_\w+)", text):
            impl.setdefault(name, f.name)
        for name in re.findall(r"AMX_DEFINE_NATIVE\(\s*(DCC_\w+)\)", text):
            registered.setdefault(name, f.name)
        for name in re.findall(r"\b(DCC_[A-Za-z0-9_]+)\b", text):
            mentioned.setdefault(name, f.name)
    by_name = {e.name: e for e in entries}
    unmapped = []
    for e in entries:
        if e.kind != "native":
            continue
        if e.alias_target:
            target_file = impl.get(e.alias_target) or registered.get(e.alias_target)
            e.cpp_file = f"{target_file} (alias)" if target_file else "— (alias)"
            continue
        e.cpp_file = (
            impl.get(e.name) or registered.get(e.name)
            or mentioned.get(e.name) or "—"
        )
        if e.cpp_file == "—":
            unmapped.append(e.name)
    extra = sorted(n for n in impl if n not in by_name)
    return unmapped, extra


def anomaly_counts(entries: list[Entry]) -> Counter:
    c: Counter = Counter()
    for e in entries:
        c[f"{e.kind}_total"] += 1
        if e.varargs:
            c[f"{e.kind}_varargs"] += 1
        if e.ref_params:
            c[f"{e.kind}_ref"] += 1
            c[f"{e.kind}_ref_params"] += len(e.ref_params)
        if e.string_out:
            c[f"{e.kind}_string_out"] += 1
        if e.float_typed:
            c[f"{e.kind}_float"] += 1
        if e.alias_target:
            c[f"{e.kind}_alias"] += 1
        if e.defaults:
            c[f"{e.kind}_defaults"] += 1
        if "][" in e.signature:
            c[f"{e.kind}_array2d"] += 1
        if e.return_tag == "bool":
            c[f"{e.kind}_bool_return"] += 1
        elif e.return_tag:
            c[f"{e.kind}_tagged_return"] += 1
        else:
            c[f"{e.kind}_cell_return"] += 1
        c[f"uji_{test_method(e)}"] += 1
    return c


def print_report(entries, enums, stocks, defines, unmapped, extra) -> None:
    per: dict[str, Counter] = {d: Counter() for d in DOMAINS}
    for e in entries:
        per[e.domain][e.kind] += 1
    print(f"{'domain':<14}{'native':>7}{'forward':>9}{'total':>7}")
    for d in DOMAINS:
        n, f = per[d]["native"], per[d]["forward"]
        print(f"{d:<14}{n:>7}{f:>9}{n + f:>7}")
    natives = sum(1 for e in entries if e.kind == "native")
    forwards = sum(1 for e in entries if e.kind == "forward")
    print(f"{'TOTAL':<14}{natives:>7}{forwards:>9}{natives + forwards:>7}")
    print(f"enum: {len(enums)}  stock: {len(stocks)}  "
          f"#define DCC_*: {len(defines)}")
    c = anomaly_counts(entries)
    print("anomali native: "
          f"varargs={c['native_varargs']} ref={c['native_ref']} "
          f"(param ref={c['native_ref_params']}) "
          f"string-out={c['native_string_out']} float={c['native_float']} "
          f"alias={c['native_alias']} default={c['native_defaults']} "
          f"array-2D={c['native_array2d']} "
          f"return bool={c['native_bool_return']} "
          f"tagged={c['native_tagged_return']} cell={c['native_cell_return']}")
    print("anomali forward: "
          f"varargs={c['forward_varargs']} ref={c['forward_ref']} "
          f"string-out={c['forward_string_out']} float={c['forward_float']} "
          f"array-2D={c['forward_array2d']}")
    print(f"cara uji: fixture={c['uji_fixture']} mock={c['uji_mock']} "
          f"live-token={c['uji_live-token']}")
    fallback = [e.name for e in entries if e.fallback]
    print(f"fallback misc (tanpa aturan): {len(fallback)} {fallback}")
    print(f"native tanpa file C++: {len(unmapped)} {unmapped}")
    print(f"impl C++ tanpa deklarasi .inc: {len(extra)} {extra}")


def render_ledger(entries, enums, stocks, defines, unmapped, extra,
                  inc_path: Path) -> str:
    per: dict[str, Counter] = {d: Counter() for d in DOMAINS}
    for e in entries:
        per[e.domain][e.kind] += 1
    natives = [e for e in entries if e.kind == "native"]
    forwards = [e for e in entries if e.kind == "forward"]
    c = anomaly_counts(entries)
    tags = sorted({e.return_tag for e in entries if e.return_tag} |
                  {t for e in entries for t in
                   re.findall(r"\b(DCC_[A-Za-z]+|bool|Float):", e.signature)})
    invalid = [d for d in defines if d.startswith("DCC_INVALID_")]
    aliases = [e for e in entries if e.alias_target]
    floats = [e for e in entries if e.float_typed]
    array2d = [e for e in entries if "][" in e.signature]

    out: list[str] = []
    w = out.append
    w("# QA Ledger — plugin-discord (port Rust samp-discord-api)")
    w("")
    w("Ledger QA per domain untuk port Rust plugin Discord (Fase 8 P2). "
      "Satu baris = satu native/forward Pawn yang wajib kompatibel 1:1 "
      "dengan plugin C++.")
    w("")
    w(f"- Sumber signature: `{inc_path}` (Discord Connector 0.3.9, "
      "repo `samp-discord-connector-extended`). Signature di tabel disalin "
      "persis dari `.inc` (komentar ekor dibuang); nomor baris `.inc` ada "
      "di kolom pertama.")
    w("- Generator: `tools/parse_inc.py` di crate ini. "
      "`python3 tools/parse_inc.py` mencetak hitungan dan gagal bila total "
      f"≠ {EXPECTED_NATIVES} native / {EXPECTED_FORWARDS} forward; "
      "`--verify-ledger` memeriksa signature ledger ini persis sama dengan "
      "`.inc`; `--write-ledger` menulis ulang ledger ini "
      "**(me-reset semua status ke BELUM — jangan jalankan sesudah status "
      "diisi)**.")
    w("- Status port Rust: `BELUM` = belum diporting. Nilai lain yang "
      "disepakati: `PORT` (terdaftar, belum teruji), `MOCK` (lolos uji "
      "mock/fixture), `LIVE` (lolos uji token asli). Awal ledger: semua "
      "`BELUM`.")
    w("- Cara uji (minimum untuk naik status): `fixture` = lokal murni / "
      "cache getter / builder / forward dari payload gateway fixture, "
      "tanpa jaringan; `mock` = mock REST/gateway (assert method/path/body "
      "+ callback `status`/`body`/format); `live-token` = wajib token bot "
      "asli (state gateway, DM, voice, interaksi nyata, lifecycle "
      "gateway). Baris `mock`/`fixture` tetap butuh smoke `live-token` "
      "per domain sebelum rilis.")
    w("- Sumber C++: file `src/natives*.cpp` asal di repo C++ "
      "(definisi `AMX_DEFINE_NATIVE_IMPL`/makro `*_GETTER`, lalu registrasi "
      "`AMX_DEFINE_NATIVE`). `natives.cpp` = file asli upstream (tanpa "
      "suffix domain). Forward tidak punya file natives — dipicu dispatch "
      "gateway, kolomnya `—`.")
    w("- Klasifikasi domain: aturan nama berurutan + override eksplisit di "
      "`tools/parse_inc.py`. Invite mandiri (`DCC_GetInvite` dsb.) masuk "
      "webhook mengikuti fragment `webhook.inc.txt`; embed builder/setter "
      "lokal masuk misc (kirim embed masuk message/interaction); lobby, "
      "permission helper, `DCC_EscapeMarkdown` masuk misc; scheduled event "
      "masuk guild; SKU/entitlement/subscription masuk application; "
      "sticker/soundboard masuk emoji; command/component/modal/"
      "autocomplete masuk interaction; REST generik + JSON helper + raw "
      "gateway event masuk generic.")
    w("")
    w("## Ringkasan per domain")
    w("")
    w("| Domain | Native | Forward | Total |")
    w("|---|---:|---:|---:|")
    for d in DOMAINS:
        n, f = per[d]["native"], per[d]["forward"]
        w(f"| {d} | {n} | {f} | {n + f} |")
    w(f"| **total** | **{len(natives)}** | **{len(forwards)}** | "
      f"**{len(entries)}** |")
    w("")
    w("## Tag, enum, stock, define")
    w("")
    w(f"- Tag yang muncul di signature ({len(tags)}): "
      + ", ".join(f"`{t}`" for t in tags) + ".")
    w(f"- `#define DCC_*`: {len(defines)} (termasuk konstanta intent, flag, "
      "ukuran buffer, dan handle invalid "
      + ", ".join(f"`{d}`" for d in invalid) + "). Define tidak jadi baris "
      "ledger; port Rust wajib menyediakan `.inc` yang sama persis.")
    w(f"- Stock ({len(stocks)}): helper Pawn murni di `.inc`, bukan native — "
      "tidak perlu diporting ke Rust, cukup `.inc` yang sama:")
    for name, sig, line in stocks:
        w(f"  - baris {line}: `{sig}`")
    w(f"- Enum ({len(enums)}): nilai wajib sama persis di `.inc` port Rust:")
    w("")
    for name, members in enums.items():
        w(f"  - `{name}`: " + ", ".join(f"`{m}`" for m in members))
    w("")
    w("## Anomali signature")
    w("")
    w(f"- Varargs `{{Float, _}}:...`: {c['native_varargs']} native "
      f"(forward {c['forward_varargs']}). Hampir semua pola callback async "
      "`callback[]/format[]/{Float, _}:...` — port Rust harus membaca "
      "argumen variadic AMX sesuai format string (`d/i/f/b/s/a+size`, `r` "
      "tidak didukung callback REST).")
    w(f"- Parameter ref `&...`: {c['native_ref']} native, total "
      f"{c['native_ref_params']} parameter ref (forward "
      f"{c['forward_ref']}). Getter cache gaya lama menulis hasil lewat "
      "ref, bukan return.")
    w(f"- String-out `dest[]/path[]/value[]` + ukuran: "
      f"{c['native_string_out']} native (heuristik nama dest/path/value + "
      "parameter `max_size/maxlen/size/*_size`). Wajib hormati ukuran, "
      "truncation, dan NUL; beberapa getter mengosongkan dest saat gagal "
      "(lihat komentar `.inc`, mis. `DCC_JsonGetString`).")
    w(f"- Float bertipe eksplisit (di luar tag-set varargs): "
      f"{len(floats)} — " + ", ".join(f"`{e.name}`" for e in floats) + ".")
    w(f"- Alias Colour: {len(aliases)} — "
      + "; ".join(f"`{e.name}` = `{e.alias_target}` (baris {e.line})"
                  for e in aliases)
      + ". Pawn mengikat alias ke native target yang sama; port Rust cukup "
      "mendaftarkan nama target, tapi `.inc` harus tetap memuat aliasnya "
      "agar script lama compile. Jangan daftarkan implementasi terpisah.")
    w(f"- Default parameter: {c['native_defaults']} native punya ≥1 default "
      "(termasuk `callback[] = \"\"`, `max_size = sizeof dest`, handle "
      "`= DCC_...:0`). Default di-resolve compiler Pawn; native Rust "
      "menerima argumen penuh, tapi jumlah argumen minimum AMX harus "
      "mengikuti pemanggilan terpendek yang sah.")
    w(f"- Return: bool {c['native_bool_return']} native, tagged "
      f"(handle/enum/Float) {c['native_tagged_return']}, cell polos "
      f"{c['native_cell_return']}. Native bool async = `true` ter-queue, "
      "`false` argumen invalid (tanpa callback); hasil HTTP datang lewat "
      "callback.")
    w(f"- Array 2D: {len(array2d)} — "
      + ", ".join(f"`{e.name}`" for e in array2d)
      + " (forward bulk-delete; baca `count` × `DCC_ID_SIZE`).")
    w(f"- Native tanpa file C++ ketemu: {len(unmapped)}"
      + (f" {unmapped}" if unmapped else "")
      + ". Alias Colour memang tidak punya definisi sendiri (menumpang "
      "targetnya).")
    w(f"- Impl C++ tanpa deklarasi `.inc`: {len(extra)}"
      + (f" — {', '.join(f'`{n}`' for n in extra)} terdefinisi + "
         "teregistrasi di `natives_emoji.cpp` tapi tidak dideklarasikan di "
         "`.inc`, jadi tidak bisa dipanggil script Pawn. Keputusan port: "
         "jangan daftarkan (atau daftarkan hanya bila integrator "
         "memutuskan sebaliknya); tidak masuk hitungan 574."
         if extra else "."))
    w(f"- Cara uji total: fixture {c['uji_fixture']}, mock {c['uji_mock']}, "
      f"live-token {c['uji_live-token']} (dari {len(entries)} baris).")
    w("")

    for d in DOMAINS:
        rows = [e for e in entries if e.domain == d]
        n = sum(1 for e in rows if e.kind == "native")
        w(f"## {d} ({n} native, {len(rows) - n} forward)")
        w("")
        w("| Baris .inc | Jenis | Signature persis | Sumber C++ | "
          "Status port Rust | Cara uji | Catatan |")
        w("|---:|---|---|---|---|---|---|")
        for e in rows:
            sig = e.signature.replace("|", "\\|")
            w(f"| {e.line} | {e.kind} | `{sig}` | {e.cpp_file} | BELUM | "
              f"{test_method(e)} | {e.flags()} |")
        w("")
    return "\n".join(out)


def verify_ledger(entries: list[Entry]) -> int:
    text = LEDGER.read_text()
    ledger_sigs = re.findall(r"\| `(native|forward) [^`]+` \|", text)
    ledger_full = re.findall(r"\| `((?:native|forward) [^`]+)` \|", text)
    inc_sigs = [e.signature for e in entries]
    # Urutan ledger = per domain, jadi bandingkan sebagai multiset.
    missing = Counter(inc_sigs) - Counter(ledger_full)
    extra = Counter(ledger_full) - Counter(inc_sigs)
    print(f"ledger: {len(ledger_full)} signature, .inc: {len(inc_sigs)}")
    if missing or extra:
        print(f"HILANG di ledger: {sum(missing.values())} {list(missing)[:5]}")
        print(f"LEBIH di ledger: {sum(extra.values())} {list(extra)[:5]}")
        return 1
    print("OK: semua signature ledger persis sama dengan .inc")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--inc", type=Path, default=DEFAULT_INC)
    ap.add_argument("--src", type=Path, default=None,
                    help="folder src/ C++ (default: ../../../../src dari .inc)")
    ap.add_argument("--write-ledger", action="store_true",
                    help="tulis ulang QA-LEDGER.md (status reset BELUM)")
    ap.add_argument("--verify-ledger", action="store_true",
                    help="periksa signature QA-LEDGER.md vs .inc")
    args = ap.parse_args()

    if not args.inc.is_file():
        print(f"ERROR: .inc tidak ketemu: {args.inc}", file=sys.stderr)
        return 2
    src = args.src or (args.inc.resolve().parents[4] / "src")
    entries, enums, stocks, defines = parse_inc(args.inc.read_text())
    unmapped, extra = ([], [])
    if src.is_dir():
        unmapped, extra = map_cpp(entries, src)
    else:
        print(f"PERINGATAN: src C++ tidak ketemu: {src}", file=sys.stderr)

    print_report(entries, enums, stocks, defines, unmapped, extra)

    natives = sum(1 for e in entries if e.kind == "native")
    forwards = sum(1 for e in entries if e.kind == "forward")
    names = [e.name for e in entries]
    dup = [n for n, k in Counter(names).items() if k > 1]
    ok = True
    if natives != EXPECTED_NATIVES or forwards != EXPECTED_FORWARDS:
        print(f"ERROR: total {natives} native / {forwards} forward, "
              f"wajib {EXPECTED_NATIVES}/{EXPECTED_FORWARDS}",
              file=sys.stderr)
        ok = False
    if dup:
        print(f"ERROR: nama duplikat: {dup}", file=sys.stderr)
        ok = False
    if not ok:
        return 1

    if args.write_ledger:
        LEDGER.write_text(render_ledger(entries, enums, stocks, defines,
                                         unmapped, extra, args.inc))
        print(f"ledger ditulis: {LEDGER}")
    if args.verify_ledger:
        return verify_ledger(entries)
    return 0


if __name__ == "__main__":
    sys.exit(main())
