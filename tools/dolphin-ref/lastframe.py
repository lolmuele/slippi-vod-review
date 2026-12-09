# Prints the last frame index in a .slp replay (highest post-frame update), or exits 1 if unreadable.
import struct, sys

try:
    d = open(sys.argv[1], "rb").read()
    i = d.index(b"raw[$U#l") + 8
    n = struct.unpack(">I", d[i:i + 4])[0]
    i += 4
    end = len(d) if n == 0 else min(len(d), i + n)  # n == 0: replay still being written
    if d[i] != 0x35:
        raise ValueError("no event payloads")
    ps = d[i + 1]
    sizes = {}
    for j in range((ps - 1) // 3):
        c, s = struct.unpack(">BH", d[i + 2 + 3 * j:i + 5 + 3 * j])
        sizes[c] = s
    i += 1 + ps
    last = None
    while i < end:
        c = d[i]
        if c not in sizes:
            break
        if c == 0x38 and i + 5 <= end:
            f = struct.unpack(">i", d[i + 1:i + 5])[0]
            last = f if last is None else max(last, f)
        i += 1 + sizes[c]
    if last is None:
        raise ValueError("no frames")
    print(last)
except Exception as e:  # noqa: BLE001
    print(f"cannot read replay: {e}", file=sys.stderr)
    sys.exit(1)
