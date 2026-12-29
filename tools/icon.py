"""Puts the icon into an exe: python tools/icon.py target/release/deepdive.exe Deepdive.exe"""
import ctypes as c, shutil, struct, sys, zlib

def png(n):
    """The sign of Deepdive, as the window draws it: a dark disc with a white rim and a white pointer inside."""
    dark, white, b = (12, 12, 14), (255, 255, 255), .9
    dart = [(0, 0), (.92, .37), (.5, .5), (.37, .92)]
    def in_dart(u, v):
        q = ((u + .3 * b) / (.72 * b), (v + .33 * b) / (.72 * b))
        # The shape has a dent at the third corner, so it is two triangles.
        tri = lambda a, b, c: all(((y[0] - x[0]) * (q[1] - x[1]) - (y[1] - x[1]) * (q[0] - x[0])) >= 0 for x, y in ((a, b), (b, c), (c, a)))
        return tri(dart[0], dart[1], dart[2]) or tri(dart[0], dart[2], dart[3])
    def color(u, v):
        d = (u * u + v * v) ** .5
        if d > b + .05: return None
        if d > b - .05 or in_dart(u, v): return white
        return dark
    rows, m = bytearray(), 3
    for y in range(n):
        rows.append(0)
        for x in range(n):
            got = [color((x + (i + .5) / m) / n * 2 - 1, (y + (j + .5) / m) / n * 2 - 1) for i in range(m) for j in range(m)]
            hit = [g for g in got if g]
            rows += bytes(int(sum(g[k] for g in hit) / len(hit)) if hit else 0 for k in range(3)) + bytes([255 * len(hit) // len(got)])
    part = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0)) + part(b"IDAT", zlib.compress(bytes(rows), 9)) + part(b"IEND", b"")

src, dst = sys.argv[1:3]
shutil.copyfile(src, dst)
k = c.WinDLL("kernel32", use_last_error=True)
k.BeginUpdateResourceW.restype = c.c_void_p
k.BeginUpdateResourceW.argtypes = [c.c_wchar_p, c.c_int]
k.UpdateResourceW.argtypes = [c.c_void_p, c.c_void_p, c.c_void_p, c.c_ushort, c.c_char_p, c.c_uint]
k.EndUpdateResourceW.argtypes = [c.c_void_p, c.c_int]
h = k.BeginUpdateResourceW(dst, 0)
sizes = [16, 32, 48, 256]
group = struct.pack("<HHH", 0, 1, len(sizes))
ok = bool(h)
for i, n in enumerate(sizes, 1):
    d = png(n)
    ok = ok and k.UpdateResourceW(h, 3, i, 0, d, len(d))
    group += struct.pack("<BBBBHHIH", n % 256, n % 256, 0, 0, 1, 32, len(d), i)
ok = ok and k.UpdateResourceW(h, 14, 1, 0, group, len(group)) and k.EndUpdateResourceW(h, 0)
if not ok: sys.exit(f"Windows error {c.get_last_error()}")
