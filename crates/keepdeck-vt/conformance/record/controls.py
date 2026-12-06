"""Writes the diff-run's control campaigns from the generated streams:

    python3 -I crates/keepdeck-vt/conformance/record/controls.py ascii SRC DST
    python3 -I crates/keepdeck-vt/conformance/record/controls.py samewidth SRC DST

Every stream of SRC (`fuzz-NNNN.jsonl`) is written to DST with the code
points above U+009F taken out of its bytes: all of them (`ascii`), or all but
the ones both sides measure alike and never join (`samewidth`: CJK
ideographs, Hangul syllables and fullwidth forms, two columns on both
sides). Bytes that are no UTF-8 sequence stay, and a step left with no bytes
goes. With no width the two sides count apart, the widths classes have
nothing to excuse: what these runs leave is wide-character logic, wrapping,
reflow and pair hygiene."""
import json
import os
import sys

MODE, SRC, DST = sys.argv[1], sys.argv[2], sys.argv[3]
SAME_WIDTH = [(0x4E00, 0x9FFF), (0xAC00, 0xD7A3), (0xFF01, 0xFF5E)]
KEPT = {"ascii": [], "samewidth": SAME_WIDTH}[MODE]


def kept(cp):
    return cp <= 0x9F or any(low <= cp <= high for low, high in KEPT)


def sequence_length(byte):
    if 0xC2 <= byte <= 0xDF:
        return 2
    if 0xE0 <= byte <= 0xEF:
        return 3
    if 0xF0 <= byte <= 0xF4:
        return 4
    return 0


def filtered(data):
    out = bytearray()
    at = 0
    while at < len(data):
        length = sequence_length(data[at])
        if length and at + length <= len(data):
            chunk = bytes(data[at:at + length])
            try:
                cp = ord(chunk.decode("utf-8"))
            except (UnicodeDecodeError, TypeError):
                out.append(data[at])
                at += 1
                continue
            if kept(cp):
                out += chunk
            at += length
            continue
        out.append(data[at])
        at += 1
    return bytes(out)


os.makedirs(DST, exist_ok=True)
for name in sorted(os.listdir(SRC)):
    if not name.endswith(".jsonl"):
        continue
    with open(os.path.join(SRC, name)) as f:
        lines = [line for line in f.read().splitlines() if line.strip()]
    out = [lines[0]]
    for line in lines[1:]:
        step = json.loads(line)
        if "bytes" in step:
            step = {"bytes": filtered(bytes.fromhex(step["bytes"])).hex()}
            if not step["bytes"]:
                continue
        out.append(json.dumps(step))
    with open(os.path.join(DST, name), "w") as f:
        f.write("\n".join(out) + "\n")
