#!/usr/bin/env python3
"""Generate the Crazy 2001 asset repair from a user's original EVO2 CZ2000.POD.

No game assets are distributed by this script. Output is a new POD1 archive,
optionally preserving and augmenting the entries of an existing FIXMORE4.POD.
"""
import argparse
import hashlib
import struct
from pathlib import Path

SOURCE = r"MODELS\CZ3STAND.SMF"
DEST = r"EVO2\CZ2000\MODELS\CZ3STAND.SMF"
ORIGINAL = "d60c53b1851e6dcc189409a5546280c59a48001e2673e7b547fc470f64bc33f6"
REMOVE = frozenset((100, 101, 105, 106, 108, 109))


def norm(name):
    return name.replace("/", "\\").upper()


def checked_payload(data, size, offset):
    if offset > len(data) or size > len(data) - offset:
        raise ValueError("POD payload outside archive")
    return data[offset:offset + size]


def pod2_entries(data):
    if not data.startswith(b"POD2") or len(data) < 96:
        raise ValueError("Expected original EVO2 POD2")
    count = struct.unpack_from("<I", data, 88)[0]
    start = 96 + 20 * count
    if not 1 <= count <= 65536 or start > len(data):
        raise ValueError("Invalid POD2 directory")
    rows = [struct.unpack_from("<5I", data, 96 + i * 20) for i in range(count)]
    end = min(row[2] for row in rows)
    for name, size, offset, _, _ in rows:
        if not start <= start + name < end:
            raise ValueError("Invalid POD2 path offset")
        pos = data.index(b"\0", start + name, end)
        yield data[start + name:pos].decode("latin1"), checked_payload(data, size, offset)


def pod1_entries(data):
    if len(data) < 84:
        raise ValueError("FIXMORE must be a POD1 archive")
    count = struct.unpack_from("<I", data)[0]
    if not 1 <= count <= 8192 or 84 + 40 * count > len(data):
        raise ValueError("FIXMORE must be a valid POD1 archive")
    for i in range(count):
        at = 84 + i * 40
        field = data[at:at + 32]
        size, offset = struct.unpack_from("<II", data, at + 32)
        if offset < 84 + 40 * count:
            raise ValueError("Invalid POD1 payload offset")
        yield field, checked_payload(data, size, offset)


def corrected_model(source):
    if hashlib.sha256(source).hexdigest() != ORIGINAL:
        raise ValueError("Unknown CZ3STAND.SMF revision; not modifying it")
    lines = source.splitlines(keepends=True)
    # Exact known source: one static group, 400 vertices, 220 face records.
    if len(lines) != 629 or lines[7].strip() != b"400,1,220,0":
        raise ValueError("Unexpected SMF structure")
    lines[7] = lines[7].replace(b"400,1,220,0", b"400,1,214,0")
    return b"".join(lines[:409] + [line for i, line in enumerate(lines[409:]) if i not in REMOVE])


def build_pod(entries, comment):
    count = len(entries)
    assert 1 <= count <= 8192
    directory = bytearray(struct.pack("<I", count) + comment)
    offset = 84 + count * 40
    payloads = []
    for field, data in entries:
        if len(field) != 32:
            raise ValueError("Invalid POD1 name")
        directory.extend(field + struct.pack("<II", len(data), offset))
        payloads.append(data)
        offset += len(data)
    return bytes(directory) + b"".join(payloads)


def make_patch(source, existing=None):
    found = [b for n, b in pod2_entries(source) if norm(n) == SOURCE]
    if len(found) != 1:
        raise ValueError("Expected exactly one original CZ3STAND.SMF")
    fixed = corrected_model(found[0])
    entries = list(pod1_entries(existing)) if existing is not None else []
    name = DEST.encode("ascii").ljust(32, b"\0")
    # Preserve the entire 32-byte name field (including palette aliases),
    # file order, original archive comment, and all unrelated payload bytes.
    output = []
    inserted = False
    for field, payload in entries:
        if norm(field.split(b"\0", 1)[0].decode("latin1")) == DEST:
            if inserted:
                raise ValueError("Duplicate override entry in FIXMORE")
            output.append((field, fixed))
            inserted = True
        else:
            output.append((field, payload))
    if not inserted:
        output.append((name, fixed))
    comment = existing[4:84] if existing is not None else b"Crazy 2001 asset repair".ljust(80, b"\0")
    return build_pod(output, comment)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="original EVO2 CZ2000.POD")
    parser.add_argument("output", type=Path, help="new output POD (never overwrites)")
    parser.add_argument("--fixmore", type=Path, help="existing FIXMORE4.POD (read only)")
    args = parser.parse_args()
    data = make_patch(args.source.read_bytes(), args.fixmore.read_bytes() if args.fixmore else None)
    with args.output.open("xb") as out:
        out.write(data)
    print(f"Created {args.output}: {DEST}, 220 -> 214 faces.")


if __name__ == "__main__":
    main()
