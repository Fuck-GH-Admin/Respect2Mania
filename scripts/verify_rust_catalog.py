"""Compare a Rust dev catalog listing with the Python v0.1.11 oracle on a real local game."""
import argparse
import json
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from catalog import CATEGORIES, CUSTOM_NOTE, load_catalog
from steam import manual_installation


def binary_command(binary):
    binary = binary.resolve()
    return [str(binary), "--appimage-extract-and-run"] if binary.suffix == ".AppImage" else [str(binary)]


def installed_presets(aa):
    from sounds import SOUND_CATEGORIES, load_sounds

    catalog = load_catalog(aa)
    audio = load_sounds(aa.parent / "Packs")
    labels = dict(CATEGORIES) | SOUND_CATEGORIES
    return labels, catalog | audio


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--game", required=True, type=Path)
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    installed = manual_installation(args.game)
    labels, catalog = installed_presets(installed.aa)
    expected = []
    counts = {}
    for category, label in labels.items():
        items = catalog[category]
        counts[category] = len(items)
        expected.append(f"{label} ({len(items) + (category == 'note')})")
        if category == "note":
            expected.append(f"  {CUSTOM_NOTE} (custom)")
        expected.extend(f"  {asset.name}" for asset in items)
    result = subprocess.run(
        [*binary_command(args.binary), "--list", "--game", str(installed.aa)],
        capture_output=True, text=True, encoding="utf-8", errors="strict", timeout=120,
        check=False,
    )
    lines = result.stdout.splitlines()
    actual = lines[1:] if lines and lines[0].startswith("DJMAX · ") else lines
    passed = result.returncode == 0 and actual == expected
    report = {"result": "pass" if passed else "fail", "scope": "real local catalog and sound presets",
              "counts": counts, "rust_returncode": result.returncode,
              "expected_line_count": len(expected), "actual_line_count": len(actual)}
    if not passed:
        from difflib import unified_diff
        report["diff"] = list(unified_diff(expected, actual, fromfile="Python", tofile="Rust"))[:100]
        report["rust_stderr"] = result.stderr
    output = json.dumps(report, ensure_ascii=False, indent=2)
    print(output)
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(output + "\n", encoding="utf-8")
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
