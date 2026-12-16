#!/usr/bin/env python3
"""Extract the parameter table from AmplifireEditor.exe 6.2.0.1.

The editor holds a static table of 387 rows, 96 bytes each, in .rdata, sorted by UI block:

    +0  u32  key        protocol id: what `C7` (set param) sends. Unique.
    +4  u32  id         id stored in the preset/global data segments (-1: none)
    +8  u32  key again
    +12 ptr  name       short LCD name, <= 12 chars
    +16 u32  kind       0 = list/int, 1 = float, 2 = other
    +24 f64  min, +32 f64 max, +40 f64 default   (device units)
    +48 ptr  labels     NULL-terminated char*[] for lists, or 0
    +52 u32  ?          1 or 2
    +56 u32  unit       0 none, 1 dB, 2 Hz, 3 Hz (shown as kHz), 4 s (shown as ms), 5 0..1 (shown as %),
                        6 compression ratio, 7 bits, 8 degrees, 9 cents
    +60 u32  group      UI block (1 amp, 10 gate, 20 MIDI CCs, 21 footswitches, 22 options, ...)
    +64 u32  scope      1 = stored in the preset, 2 = stored in the globals
    +72 f64  display scale (e.g. 10: a 0..1 knob shows 0..10)
    +80 f64  step
    +88 u32  index within group

Usage: extract_params.py AmplifireEditor.exe > params.json
"""
import json
import struct
import sys

UNITS = {0: "", 1: "dB", 2: "Hz", 3: "Hz", 4: "s", 5: "ratio", 6: ":1", 7: "bits", 8: "deg", 9: "cents"}


def main(path):
    d = open(path, "rb").read()
    pe = struct.unpack_from("<I", d, 0x3C)[0]
    nsec = struct.unpack_from("<H", d, pe + 6)[0]
    opt = struct.unpack_from("<H", d, pe + 20)[0]
    base = struct.unpack_from("<I", d, pe + 24 + 28)[0]
    secs = [struct.unpack_from("<8sIIII", d, pe + 24 + opt + 40 * i) for i in range(nsec)]

    def off(va):
        r = va - base
        for _, vs, sva, rs, rp in secs:
            if sva <= r < sva + rs:
                return rp + r - sva
        return None

    def cstr(va):
        o = off(va) if va else None
        if o is None:
            return None
        s = d[o : d.find(b"\0", o)]
        return s.decode("latin1") if 0 < len(s) < 80 and all(32 <= c < 127 for c in s) else None

    def labels(va):
        o = off(va) if va else None
        out = []
        while o is not None and len(out) < 400:
            p = struct.unpack_from("<I", d, o)[0]
            if p == 0:
                break
            s = cstr(p)
            if s is None:
                break
            out.append(s)
            o += 4
        return out

    # Find the first row: the one whose name is "Bypass" and key 0, then walk by 96.
    o = None
    for cand in range(0, len(d) - 96, 4):
        k, x, k2, p = struct.unpack_from("<4I", d, cand)
        if k == 0 and k2 == 0 and x == 0xFFFFFFFF and cstr(p) == "Bypass":
            o = cand
            break
    rows = []
    while True:
        k, x, k2, p = struct.unpack_from("<4I", d, o)
        name = cstr(p)
        if k != k2 or name is None:
            break
        w = struct.unpack_from("<24I", d, o)
        f = lambda at: struct.unpack_from("<d", d, o + at)[0]
        rows.append(
            {
                "key": k,
                "id": None if x == 0xFFFFFFFF else x,
                "name": name,
                "kind": w[4],
                "min": f(24),
                "max": f(32),
                "default": f(40),
                "labels": labels(w[12]),
                "unit": UNITS.get(w[14], str(w[14])),
                "group": w[15],
                "scope": {1: "preset", 2: "global"}.get(w[16], str(w[16])),
                "display_scale": f(72),
                "step": f(80),
                "index": w[22],
            }
        )
        o += 96
    json.dump(rows, sys.stdout, indent=1)
    print(f"{len(rows)} parameters", file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv[1])
