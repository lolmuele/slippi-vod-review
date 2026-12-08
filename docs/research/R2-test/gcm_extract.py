# Extract a GameCube disc image's file system (FST) and main.dol into a flat folder.
import struct, sys, os
iso, out = sys.argv[1], sys.argv[2]
f = open(iso, 'rb')
def rd(off, n): f.seek(off); return f.read(n)
hdr = rd(0, 0x440)
print('game id', hdr[0:6], 'rev', hdr[7])
dol_off, fst_off, fst_size = struct.unpack('>III', rd(0x420, 12))
# main.dol size: max(offset+size) over its 18 sections
d = rd(dol_off, 0x100)
offs = struct.unpack('>18I', d[0:72]); sizes = struct.unpack('>18I', d[0x90:0x90+72])
dol_size = max(o + s for o, s in zip(offs, sizes))
open(os.path.join(out, 'main.dol'), 'wb').write(rd(dol_off, dol_size))
fst = rd(fst_off, fst_size)
n = struct.unpack('>I', fst[8:12])[0]
strtab = fst[n * 12:]
def name(o): return strtab[o:strtab.index(b'\0', o)].decode('latin-1')
# Walk entries; keep directory structure for audio/, flatten everything else (the viewer wants a flat folder).
dirs = [(n, '')]  # (end index, path)
count = 0
for i in range(1, n):
    while dirs and i >= dirs[-1][0]: dirs.pop()
    flags_name, a, b = struct.unpack('>III', fst[i*12:i*12+12])
    is_dir, nm = flags_name >> 24, name(flags_name & 0xffffff)
    path = os.path.join(dirs[-1][1] if dirs else '', nm)
    if is_dir:
        dirs.append((b, path)); continue
    dest = os.path.join(out, path if path.startswith('audio') else nm)
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    open(dest, 'wb').write(rd(a, b)); count += 1
print(count, 'files')
