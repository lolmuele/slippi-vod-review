#!/usr/bin/env python3
"""Anonymize a Slippi replay (.slp) for use as a public test fixture.

Replaces every player-identifying string and keeps everything else byte-identical:
  * Game Start event (raw stream): in-game nametag (cleared), netplay display name, connect code,
    Slippi user ID, per player.
  * Metadata (UBJSON after the raw stream, if present): players.*.names.netplay / .code, consoleNick.

Works on unfinished/truncated and corrupt replays too: only the Game Start event has to be intact.
After writing, it checks that none of the original identifying byte strings occur anywhere in the
output file.

Usage: anonymize_slp.py <in.slp> <out.slp>
"""

import struct
import sys

# Game Start field offsets (from the 0x36 command byte), per the Slippi replay spec.
NAMETAG = (0x161, 0x10)  # 8 Shift-JIS chars
DISPLAY_NAME = (0x1A5, 0x1F)  # Slippi >= 3.9.0
CONNECT_CODE = (0x221, 0x0A)  # Slippi >= 3.9.0
USER_ID = (0x249, 0x1D)  # Slippi >= 3.11.0
FULLWIDTH_HASH = b"\x81\x94"  # Shift-JIS '＃' as Melee stores it in connect codes

HEADER = b"{U\x03raw[$U#l"


def placeholder_name(i):
    return f"Player {i + 1}"


def placeholder_code(i, sep):
    return f"TEST{sep}{i + 1:03d}"


# --- minimal UBJSON (the subset Slippi metadata uses) -------------------------------------------

INT_TYPES = {b"i": ">b", b"U": ">B", b"I": ">h", b"l": ">i", b"L": ">q", b"d": ">f", b"D": ">d"}


def read_len(buf, pos):
    t = buf[pos : pos + 1]
    fmt = INT_TYPES[t]
    n = struct.calcsize(fmt)
    return (t, struct.unpack(fmt, buf[pos + 1 : pos + 1 + n])[0]), pos + 1 + n


def parse_value(buf, pos):
    t = buf[pos : pos + 1]
    if t in INT_TYPES:
        fmt = INT_TYPES[t]
        n = struct.calcsize(fmt)
        return (t, struct.unpack(fmt, buf[pos + 1 : pos + 1 + n])[0]), pos + 1 + n
    if t in (b"Z", b"T", b"F"):
        return (t, None), pos + 1
    if t == b"S":
        (lt, n), pos = read_len(buf, pos + 1)
        return (t, (lt, buf[pos : pos + n])), pos + n
    if t == b"{":
        pos += 1
        items = []
        while buf[pos : pos + 1] != b"}":
            (lt, n), pos = read_len(buf, pos)
            key = buf[pos : pos + n]
            pos += n
            val, pos = parse_value(buf, pos)
            items.append(((lt, key), val))
        return (t, items), pos + 1
    if t == b"[":
        pos += 1
        items = []
        while buf[pos : pos + 1] != b"]":
            val, pos = parse_value(buf, pos)
            items.append(val)
        return (t, items), pos + 1
    raise ValueError(f"unsupported UBJSON type {t!r} at {pos}")


def write_len(lt, n):
    return lt + struct.pack(INT_TYPES[lt], n)


def fit_len_type(lt, n):
    """Keep the original length type unless the new length doesn't fit it."""
    limits = {b"i": 127, b"U": 255, b"I": 32767, b"l": 2**31 - 1, b"L": 2**63 - 1}
    return lt if n <= limits.get(lt, 0) else b"l"


def encode_value(v):
    t, x = v
    if t in INT_TYPES:
        return t + struct.pack(INT_TYPES[t], x)
    if t in (b"Z", b"T", b"F"):
        return t
    if t == b"S":
        lt, s = x
        return t + write_len(fit_len_type(lt, len(s)), len(s)) + s
    if t == b"{":
        out = b"{"
        for (lt, key), val in x:
            out += write_len(lt, len(key)) + key + encode_value(val)
        return out + b"}"
    if t == b"[":
        return b"[" + b"".join(encode_value(i) for i in x) + b"]"
    raise ValueError(t)


def obj_get(obj, key):
    for (_, k), v in obj[1]:
        if k == key:
            return v
    return None


def obj_set_str(obj, key, new):
    for idx, ((lt, k), v) in enumerate(obj[1]):
        if k == key and v[0] == b"S":
            obj[1][idx] = ((lt, k), (b"S", (v[1][0], new)))
            return v[1][1]
    return None


# --- replay ---------------------------------------------------------------------------------------


def anonymize(data):
    if not data.startswith(HEADER):
        raise ValueError("not a .slp file (missing UBJSON raw header)")
    raw_len = struct.unpack(">i", data[11:15])[0]
    raw_start = 15
    raw_end = raw_start + raw_len if raw_len > 0 else len(data)
    raw_end = min(raw_end, len(data))
    out = bytearray(data)
    secrets = set()

    if data[raw_start] != 0x35:
        raise ValueError("raw stream does not start with Event Payloads (0x35)")
    payloads_size = data[raw_start + 1]
    sizes = {}
    for k in range((payloads_size - 1) // 3):
        p = raw_start + 2 + 3 * k
        sizes[data[p]] = struct.unpack(">H", data[p + 1 : p + 3])[0]
    gs = raw_start + 1 + payloads_size
    if data[gs] != 0x36:
        raise ValueError("Event Payloads not followed by Game Start (0x36)")
    gs_size = sizes[0x36]
    major, minor = data[gs + 1], data[gs + 2]

    def patch(field, i, value):
        off, width = field
        a = gs + off + width * i
        if off + width * (i + 1) > gs_size + 1:
            return  # field not present in this replay version
        old = bytes(out[a : a + width]).rstrip(b"\x00")
        if old:
            secrets.add(old)
        out[a : a + width] = value.ljust(width, b"\x00")[:width]

    for i in range(4):
        patch(NAMETAG, i, b"")
        if (major, minor) >= (3, 9):
            patch(DISPLAY_NAME, i, placeholder_name(i).encode("ascii"))
            patch(CONNECT_CODE, i, placeholder_code(i, "#").encode("ascii").replace(b"#", FULLWIDTH_HASH))
        if (major, minor) >= (3, 11):
            patch(USER_ID, i, f"anonymous-player-{i + 1}".encode("ascii"))

    # Metadata follows the raw stream as `U\x08metadata{...}` inside the root object.
    meta_key = b"U\x08metadata"
    tail = raw_end
    if raw_len > 0 and data[tail : tail + len(meta_key)] == meta_key:
        mstart = tail + len(meta_key)
        meta, mend = parse_value(data, mstart)
        if encode_value(meta) != data[mstart:mend]:
            raise ValueError("metadata UBJSON did not round-trip; refusing to rewrite it")
        players = obj_get(meta, b"players")
        if players is not None:
            for (_, port), pl in players[1]:
                names = obj_get(pl, b"names")
                if names is None:
                    continue
                i = int(port)
                old = obj_set_str(names, b"netplay", placeholder_name(i).encode("ascii"))
                if old:
                    secrets.add(old)
                old = obj_set_str(names, b"code", placeholder_code(i, "#").encode("ascii"))
                if old:
                    secrets.add(old)
        old = obj_set_str(meta, b"consoleNick", b"anonymous")
        if old:
            secrets.add(old)
        out = out[:mstart] + encode_value(meta) + out[mend:]

    # Verify: no original identifying string is left anywhere (ignore trivially short ones).
    leftover = [s for s in secrets if len(s) >= 3 and s in out]
    if leftover:
        raise ValueError(f"{len(leftover)} identifying strings still present after anonymizing")
    return bytes(out), len(secrets)


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    src, dst = sys.argv[1], sys.argv[2]
    with open(src, "rb") as f:
        data = f.read()
    out, n = anonymize(data)
    with open(dst, "wb") as f:
        f.write(out)
    print(f"{dst}: replaced {n} identifying strings, {len(data)} -> {len(out)} bytes")


if __name__ == "__main__":
    main()
