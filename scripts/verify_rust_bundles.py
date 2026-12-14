"""Compare installed UnityFS bundle directories and sampled bytes with the Python reader."""

import argparse
from bisect import bisect_left, bisect_right
from collections import Counter
from contextlib import closing
from hashlib import sha256
import json
from pathlib import Path
from struct import error as StructError, unpack
import subprocess
from sys import path

path.insert(0, str(Path(__file__).resolve().parents[1]))
from bundle import Archive
from steam import manual_installation


def sample_ranges(archive):
    ranges = []
    cross_block = 0
    for index, (_, start, size, _) in enumerate(archive.entries):
        if size == 0:
            continue
        length = min(size, 4096)
        # Start in the tail and seek backwards on the same open Rust archive.
        offsets = dict.fromkeys((size - length, (size - length) // 2, 0))
        ranges.extend((index, offset, length) for offset in offsets)
        first = bisect_right(archive.starts, start)
        last = bisect_left(archive.starts, start + size)
        if first < last:
            boundary = archive.starts[(first + last) // 2] - start
            lower, upper = max(0, boundary - 2048), min(size, boundary + 2048)
            ranges.append((index, lower, upper - lower))
            cross_block += 1
    if ranges:
        ranges.append(ranges[0])
    return ranges, cross_block


def run(binary, *arguments):
    result = subprocess.run([binary, *arguments], capture_output=True, timeout=90)
    if result.returncode:
        raise ValueError(result.stderr.decode("utf-8", errors="replace").strip() or f"Exit {result.returncode}")
    return result.stdout


def compare(binary, bundle, version):
    with closing(Archive(bundle)) as oracle:
        header, *entries = run(binary, "--bundle-info", bundle).decode("utf-8").splitlines()
        if header != f"UnityFS {version} | {oracle.length} bytes":
            raise ValueError("UnityFS version or decoded size differs")
        expected = [f"{offset}\t{size}\t{flags}\t{name}" for name, offset, size, flags in oracle.entries]
        if entries != expected:
            raise ValueError("UnityFS entry directory differs")
        ranges, cross_block = sample_ranges(oracle)
        reference = b"".join(oracle.read(oracle.entries[index][1] + start, size) for index, start, size in ranges)
        if ranges:
            arguments = [str(field) for chunk in ranges for field in chunk]
            decoded = run(binary, "--bundle-slices", bundle, *arguments)
            if decoded != reference:
                raise ValueError(f"Decoded samples differ ({sha256(reference).hexdigest()} vs {sha256(decoded).hexdigest()})")
        return {
            "version": version, "entries": len(entries), "blocks": len(oracle.blocks),
            "codecs": sorted({codec & 0x3f for _, _, _, codec in oracle.blocks}),
            "ranges": len(ranges), "cross_block": cross_block, "sample_bytes": len(reference),
            "sha256": sha256(reference).hexdigest(),
        }


def inspect_bundle(binary, bundle, packs):
    with bundle.open("rb") as stream:
        signature = stream.read(8)
        if signature != b"UnityFS\0":
            return {"status": "other-format"}
        version, = unpack(">I", stream.read(4))
        # The current installation's song containers share a dummy UnityFS header.
        if version == 6 and bundle.is_relative_to(packs) and stream.read(17) == b"5.x.x\x002018.3.0f2\0":
            declared, encoded, decoded, flags = unpack(">QIII", stream.read(20))
            actual = bundle.stat().st_size
            if (declared, encoded, decoded, flags) == (12745348, 202, 1127, 0x43) and actual != declared:
                return {
                    "status": "known-song-container", "header_version": version,
                    "declared_bytes": declared, "actual_bytes": actual,
                }
    return compare(binary, bundle, version) | {"status": "pass"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path, help="Rust development probe from the root Cargo.toml")
    parser.add_argument("--game", required=True, type=Path)
    parser.add_argument("--report", required=True, type=Path)
    args = parser.parse_args()
    game = manual_installation(args.game)
    binary = args.binary.resolve(strict=True)
    assets = game.aa.parent
    packs = assets / "Packs"
    folders = (game.aa / "StandaloneWindows64", packs)
    bundles = sorted(bundle for folder in folders if folder.is_dir() for bundle in folder.rglob("*") if bundle.is_file())
    args.report.parent.mkdir(parents=True, exist_ok=True)
    counts = Counter()
    with args.report.open("x", encoding="utf-8", buffering=1) as report:
        for bundle in bundles:
            result = {"bundle": bundle.relative_to(assets).as_posix()}
            try:
                result.update(inspect_bundle(binary, bundle, packs))
            except (OSError, ValueError, StructError, subprocess.TimeoutExpired) as error:
                result.update(status="fail", error=str(error))
            counts[result["status"]] += 1
            report.write(json.dumps(result, ensure_ascii=False) + "\n")
    print(json.dumps(counts))
    return int(bool(counts["fail"]) or not counts["pass"])


if __name__ == "__main__":
    raise SystemExit(main())
