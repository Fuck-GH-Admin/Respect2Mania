"""Preview DJMAX RESPECT V components and export osu!mania skins."""

import argparse
from pathlib import Path
import sys

from catalog import CATEGORIES, CUSTOM_NOTE, automatic_skin_name, load_catalog
from converter import DECORATION_SLOTS, DEFAULTS, FOLLOW_GEAR, MODES, SOURCE_MODES, Converter, write_skin
from note_design import NOTE_SCALE_RANGE, NoteDesign
from project import VERSION
from sounds import SOUND_CATEGORIES, load_sounds
from steam import manual_installation, steam_installation

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", action="version", version=f"Respect2Mania v{VERSION}")
    parser.add_argument("--game", type=Path, help="DJMAX game, aa resource, or Steam installation directory")
    actions = parser.add_mutually_exclusive_group()
    actions.add_argument("--list", action="store_true", help="List available skin components")
    actions.add_argument("--output", type=Path, help="Export to an .osk file or an existing directory")
    actions.add_argument("--self-test", type=Path, help=argparse.SUPPRESS)
    parser.add_argument("--name", help="Displayed skin name, defaulting to the selected components")
    parser.add_argument("--note-scale", type=int, choices=range(NOTE_SCALE_RANGE[0], NOTE_SCALE_RANGE[1]+1),
                        metavar="50–100", default=100, help="Note size percentage (default: 100)")
    parser.add_argument("--modes", nargs="+", type=int, choices=MODES, default=SOURCE_MODES)
    for category, default in DEFAULTS.items():
        values = "Component name, 'custom', or 'none'" if category == "note" else "Component name or 'none'"
        parser.add_argument(f"--{category}", default=default, help=f"{values} (default: {default})")
    for category, label in SOUND_CATEGORIES.items():
        parser.add_argument(f"--{category.replace('_', '-')}", default="none", help=f"{label}款式名称，默认不随包保存")
    for slot in DECORATION_SLOTS:
        parser.add_argument(f"--{slot}", default=FOLLOW_GEAR, help="Gear name, 'none', or 'follow'")
    parser.add_argument("--animate-sides", action="store_true", help="Play the side decoration loops")
    parser.add_argument("--upscroll", action="store_true", help="Export upscroll placement and enable upscroll in osu!stable")
    parser.add_argument("--no-hit-explosions", action="store_true", help="Hide short and long note hit lighting")
    parser.add_argument("--no-stage-lights", action="store_true", help="Hide lane lighting when keys are pressed")
    parser.add_argument("--legacy-health", action="store_true", help="Use the traditional health HUD for osu!stable")
    parser.add_argument("--djmax-8k-lr", action="store_true", help="Use DJMAX 8B L/R artwork on the outer 8K columns")
    args = parser.parse_args()

    try:
        if args.self_test:
            from smoke import run_smoke
            return run_smoke(args.self_test)
        if not (args.list or args.output):
            from studio import run
            return run(args.game)

        install = manual_installation(args.game) if args.game else steam_installation()
        if install is None:
            raise ValueError("Steam 清单里没有找到 DJMAX。可用 --game 指定游戏或 Steam 目录。")
        if args.list:
            print(f"DJMAX · {install.game_directory}")
            for category, assets in load_catalog(install.aa).items():
                print(f"{CATEGORIES[category]} ({len(assets) + (category == 'note')})")
                if category == "note":
                    print(f"  {CUSTOM_NOTE} (custom)")
                for asset in assets:
                    print(f"  {asset.name}")
            for category, presets in load_sounds(install.aa.parent / "Packs").items():
                print(f"{SOUND_CATEGORIES[category]} ({len(presets)})")
                for preset in presets:
                    print(f"  {preset.name}")
            return 0
        converter = Converter(install.aa)
        try:
            selection = {name: getattr(args, name) for name in CATEGORIES
                         if getattr(args, name).casefold() != "none"}
            if args.note.casefold() in ("custom", CUSTOM_NOTE.casefold()):
                selection["note"] = CUSTOM_NOTE
            for slot in DECORATION_SLOTS:
                value = getattr(args, slot)
                selection[slot] = None if value.casefold() == "none" else value
            audio = {category: getattr(args, category) for category in SOUND_CATEGORIES
                     if getattr(args, category).casefold() != "none"}
            presets = []
            if audio:
                available = load_sounds(install.aa.parent / "Packs")
                for category, name in audio.items():
                    preset = next((item for item in available[category] if item.name.casefold() == name.casefold()), None)
                    if preset is None:
                        raise ValueError(f"找不到{SOUND_CATEGORIES[category]} {name}。")
                    presets.append(preset)
            skin = converter.prepare(selection, args.modes, lambda message: print(message, file=sys.stderr),
                                     animate_sides=args.animate_sides, upscroll=args.upscroll,
                                     hit_explosions=not args.no_hit_explosions, stage_lights=not args.no_stage_lights,
                                     djmax_8k_lr=args.djmax_8k_lr, native_health=not args.legacy_health,
                                     note_design=NoteDesign(scale=args.note_scale))
            print(write_skin(skin, args.output, (args.name or "").strip() or automatic_skin_name(selection),
                             sound_presets=presets))
            for warning in skin.warnings:
                print(warning, file=sys.stderr)
        finally:
            converter.close()
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
