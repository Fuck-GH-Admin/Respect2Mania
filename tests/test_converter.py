from io import BytesIO
from fractions import Fraction
import json
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
from zipfile import ZipFile

from PIL import Image, ImageDraw

from converter import (COLUMN_WIDTHS, MODES, OSU_LANES, SIDE_TRACKS, TRACKS, Effect, Gear, GearHealthPlacement, KeyBeam, Lane,
                       Skin, StageLight, cut_foreground_bands, extract_gear, hold_images, note_sequence, osu_lanes,
                       populate, project_stage_light, stage_foreground, stage_frame_count, stage_loop_frames,
                       stage_pixels, write_archive)
from decorations import decoration_periods, extract_decorations, fit_decoration_cycles
from source_preview import Clip, Node, Scene, Sprite, Texture, assign_decoration_slots
from sounds import SoundPreset, SoundSample
from stage import PreviewStage


class NotesTest(unittest.TestCase):
    def test_all_osu_layouts_use_the_requested_columns_without_side_tracks(self):
        for mode in MODES:
            with self.subTest(mode=mode):
                self.assertEqual(len(OSU_LANES[mode]), mode)
                widths = COLUMN_WIDTHS[mode]
                self.assertEqual(len(widths), mode)
                self.assertEqual(widths, widths[::-1])
                self.assertTrue(all(width > 0 for width in widths))
                self.assertTrue(all(TRACKS[source][index] not in (*SIDE_TRACKS, 10, 11)
                                    for source, index in OSU_LANES[mode]))
        for mode in (4, 5, 6):
            self.assertEqual(OSU_LANES[mode], tuple((mode, index) for index in range(mode)))
        self.assertEqual(osu_lanes(8)[1:-1], osu_lanes(6))
        self.assertEqual(osu_lanes(8, True), tuple((8, index) for index in range(8)))
        for mode in (1, 3, 7, 9):
            self.assertEqual(OSU_LANES[mode][mode//2], (5, 2))

    def test_high_keycounts_scale_caps_and_preserve_press_only_or_silent_states(self):
        idle = Image.new("RGBA", (72, 72), "white")
        pressed = Image.new("RGBA", (72, 72), "red")
        blank = Image.new("RGBA", (16, 16))
        keys = [(blank, blank), (None, pressed), (idle, None), *((idle, pressed),)*7]
        skin = Skin(gear=Gear({10: keys}, None, (0, 0, 0)))
        populate(skin, (10,))
        row = skin.rows[10]
        for index, (before, after) in enumerate(((False, False), (False, True), (True, True), (True, True))):
            self.assertEqual(bool(skin.images[row[f"KeyImage{index}"]+".png"].getbbox()), before)
            self.assertEqual(bool(skin.images[row[f"KeyImage{index}D"]+".png"].getbbox()), after)
        self.assertEqual(row["KeyImage2"], row["KeyImage2D"])
        self.assertEqual(skin.images[row["KeyImage3D"]+".png"].size, (42, 42))
        self.assertIsNone(skin.images[row["StageLight"]+".png"].getbbox())

    def test_hit_and_lane_lighting_can_be_disabled_independently_in_osk(self):
        art = Image.new("RGBA", (16, 16), "cyan")
        lane = Lane(art, art, art, art)
        gear = Gear({mode: [(art, art)]*mode for mode in MODES}, art, (0, 0, 0),
                    {mode: StageLight(art, 9, ((255, 255, 255, 255),)*mode) for mode in MODES})
        for hit_explosions, stage_lights in ((True, True), (False, True), (True, False), (False, False)):
            with self.subTest(hit_explosions=hit_explosions, stage_lights=stage_lights):
                skin = Skin(notes={mode: [lane]*mode for mode in MODES}, gear=gear,
                            coolbomb=Effect([art, art], 60), judgements={"300g": art})
                populate(skin, MODES, hit_explosions=hit_explosions, stage_lights=stage_lights)
                output = BytesIO()
                write_archive(skin, output, "Lighting controls")
                with ZipFile(output) as archive:
                    ini = archive.read("skin.ini").decode("utf-8-sig")
                    self.assertEqual(ini.count("LightingN: lightingN"), len(MODES))
                    self.assertEqual(ini.count("LightingL: lightingL"), len(MODES))
                    self.assertEqual(ini.count("StageLight: mania-stage-light"), len(MODES))
                    self.assertIn("mania-hit300g.png", archive.namelist())
                    self.assertIn("mania-stage-hint.png", archive.namelist())
                    for key in ("lightingN", "lightingL"):
                        path = f"{key}-0.png" if hit_explosions else f"{key}.png"
                        with Image.open(BytesIO(archive.read(path))) as image:
                            self.assertEqual(image.getbbox() is not None, hit_explosions)
                        self.assertEqual(f"{key}-0@2x.png" in archive.namelist(), hit_explosions)
                    with Image.open(BytesIO(archive.read("mania-stage-light.png"))) as image:
                        self.assertEqual(image.getbbox() is not None, stage_lights)
                    self.assertEqual(skin.coolbomb is not None, hit_explosions)

    def test_original_sounds_share_an_archive_with_the_skin(self):
        tap = Image.new("RGBA", (16, 16), "red")
        skin = Skin(notes={4: [Lane(tap, tap, tap, tap)]*4})
        populate(skin, (4,))
        fever = SoundPreset("test", (SoundSample("fever_start", "source", b"OggS fever"),))
        clear = SoundPreset("test", (SoundSample("maxcombo", "source", b"OggS full combo"),
                                     SoundSample("perfect", "source", b"OggS perfect")))
        stream = BytesIO()
        write_archive(skin, stream, "Test skin", sound_presets=(fever, clear))
        with ZipFile(stream) as archive:
            self.assertEqual(set(archive.namelist()), {"skin.ini", *skin.images,
                             "respect2mania/sounds/fever_start.ogg", "respect2mania/sounds/maxcombo.ogg",
                             "respect2mania/sounds/perfect.ogg"})
            for preset in (fever, clear):
                for sample in preset.samples:
                    self.assertEqual(archive.read(f"respect2mania/sounds/{sample.event}.ogg"), sample.ogg)

    def test_round_note_borders_leave_a_seam(self):
        for size, horizontal in ((120, 59), (96, 47.999)):
            with self.subTest(size=size):
                image = Image.new("RGBA", (size, size))
                ImageDraw.Draw(image).ellipse((0, 0, size-1, size-1), fill=(45, 135, 170, 255))
                sprite = SimpleNamespace(
                    image=image, m_Rect=SimpleNamespace(height=size, width=size),
                    m_Border=SimpleNamespace(w=horizontal, y=horizontal, x=size/2, z=size/2),
                )
                head, body, tail = hold_images(sprite, image)
                self.assertEqual(head.size, image.size)
                self.assertEqual(tail.size, image.size)
                self.assertEqual(body.width, size)
                self.assertGreaterEqual(body.height, 1)
                self.assertLess(body.getbbox()[2]-body.getbbox()[0], size*.45)

    def test_brick_preserves_full_body_width(self):
        image = Image.new("RGBA", (100, 20), (1, 2, 3, 255))
        sprite = SimpleNamespace(
            image=image, m_Rect=SimpleNamespace(height=20, width=100),
            m_Border=SimpleNamespace(w=6, y=6, x=0, z=0),
        )
        head, body, tail = hold_images(sprite, image)
        self.assertEqual(head.size, (100, 6))
        self.assertEqual(body.getbbox(), (0, 0, 100, 8))
        self.assertEqual(tail.size, (100, 6))

    def test_sliced_caps_join_the_full_width_body_at_the_marker_midpoint(self):
        image = Image.new("RGBA", (40, 41))
        ImageDraw.Draw(image).rounded_rectangle((0, 0, 39, 40), 19, fill="blue")
        sprite = SimpleNamespace(
            image=image, m_Rect=SimpleNamespace(height=41, width=40),
            m_Border=SimpleNamespace(w=20, y=20, x=0, z=0),
        )
        head, body, tail = hold_images(sprite, image)
        self.assertEqual(body.size, (40, 1))
        self.assertEqual(body.getbbox(), (0, 0, 40, 1))
        for cap, expected in ((head, image.crop((0, 21, 40, 41))),
                              (tail, image.transpose(Image.Transpose.FLIP_TOP_BOTTOM).crop((0, 21, 40, 41)))):
            seam = cap.height // 2
            self.assertEqual(seam, 20)
            self.assertIsNone(cap.crop((0, 0, 40, seam)).getbbox())
            self.assertEqual(cap.crop((0, seam, 40, cap.height)).tobytes(), expected.tobytes())
            self.assertEqual(cap.crop((0, seam, 40, seam+1)).tobytes(), body.tobytes())

    def test_osk_preview_places_body_at_marker_midpoints(self):
        head = Image.new("RGBA", (80, 16))
        tail = Image.new("RGBA", (80, 12))
        body = Image.new("RGBA", (80, 2))
        lane = Lane(head, head, body, tail)
        preview = SimpleNamespace(sprite=Mock(), images={})

        PreviewStage.hold(preview, None, lane, 20, 50, 40, 60)

        self.assertIs(preview.sprite.call_args_list[0].args[1], body)
        self.assertEqual(preview.sprite.call_args_list[0].args[2].getRect(), (20, 53, 40, 53))
        self.assertEqual(len(preview.sprite.call_args_list), 3)

    def test_osk_hold_preview_uses_common_height_in_a_wider_column(self):
        head = Image.new("RGBA", (80, 16))
        tail = Image.new("RGBA", (80, 12))
        body = Image.new("RGBA", (80, 2))
        lane = Lane(head, head, body, tail)
        preview = SimpleNamespace(sprite=Mock(), images={})

        PreviewStage.hold(preview, None, lane, 20, 50, 44, 60, width_for_height=43)

        rect = preview.sprite.call_args_list[0].args[2]
        self.assertEqual(rect.width(), 44)
        self.assertAlmostEqual(rect.top(), 53.225)
        self.assertAlmostEqual(rect.bottom(), 105.7)
        self.assertAlmostEqual(preview.sprite.call_args_list[-1].args[2].height(), 8.6)

    def test_note_animation_uses_the_target_slot_clock_and_keeps_source_order(self):
        source = tuple(Image.new("RGBA", (2, 2), (i, 0, 0, 255)) for i in range(40))
        markers = note_sequence(source, source[0])
        body = note_sequence(source, source[0], body=True)
        self.assertEqual(len(markers), 72)
        self.assertEqual(tuple(dict.fromkeys(frame.getpixel((0, 0))[0] for frame in markers)), tuple(range(40)))
        self.assertEqual(body, source)
        self.assertEqual(note_sequence((source[0], source[0]), source[0]), ())

        lane = Lane(*(source[0],)*4, animations={"tap": markers, "body": body})
        skin = Skin(notes={4: [lane]*4})
        populate(skin, (4,))
        self.assertEqual(skin.rows[4]["NoteImage0"], skin.rows[4]["NoteImage3"])
        self.assertIs(skin.images["note-4k-0-71.png"], source[-1])
        self.assertIs(skin.images["note-4k-0l-39.png"], source[-1])
        self.assertIn("note-4k-0h.png", skin.images)

    def test_independent_decoration_slots_export(self):
        tap = Image.new("RGBA", (16, 16), "red")
        changed = Image.new("RGBA", (16, 16), "green")
        footer = Image.new("RGBA", (160, 64), "blue")
        lane = Lane(tap, tap, tap, tap)
        gear = Gear({4: [(tap, changed)]*4, 5: [(tap, changed)]*5}, None, (0, 0, 0))
        skin = Skin(notes={4: [lane]*4, 5: [lane]*5}, gear=gear, decorations={
            "left": Effect([tap, changed], 20),
            "bottom": Effect([footer, footer], 20),
        })
        populate(skin, (4, 5))
        sink = BytesIO()
        write_archive(skin, sink, "Test skin")
        with ZipFile(sink) as archive:
            self.assertIsNone(archive.testzip())
            names = archive.namelist()
            self.assertIn("mania-stage-left.png", names)
            self.assertIn("respect2mania/left/001.png", names)
            self.assertNotIn("mania-stage-right.png", names)
            self.assertEqual(skin.rows[4]["StageBottom"], skin.rows[5]["StageBottom"])
            self.assertIs(skin.stage_foregrounds[4], skin.stage_foregrounds[5])
            self.assertEqual(skin.rows[4]["ColumnWidth"], "54,54,54,54")
            self.assertEqual(skin.rows[5]["ColumnWidth"], "43,43,44,43,43")
            self.assertEqual(skin.rows[4]["ColumnStart"], skin.rows[5]["ColumnStart"])
            self.assertEqual(len([name for name in names if name.startswith("mania-stage-bottom-")]), 6)
            with Image.open(BytesIO(archive.read("mania-stage-bottom-1.png"))) as frame:
                self.assertEqual(frame.size, (216, 86))
            with Image.open(BytesIO(archive.read("gear-5k-key0.png"))) as key:
                self.assertEqual(key.getbbox(), (0, 0, 16, 16))
                self.assertGreaterEqual(key.height - 16, 86 * 1.6)
            self.assertLess(int(skin.rows[5]["HitPosition"]), 480 - 86)

    def test_default_keys_leave_space_without_distorting_footer(self):
        footer = Image.new("RGBA", (160, 64), "blue")
        skin = Skin(decorations={"bottom": Effect([footer], 20)})
        populate(skin, (5,))
        self.assertEqual(skin.images["mania-stage-bottom.png"].size, (72, 29))
        self.assertEqual(skin.rows[5]["HitPosition"], "405")

    def test_narrow_fields_keep_authored_gear_proportions_and_side_spacing(self):
        cap = Image.new("RGBA", (70, 14), "blue")
        bottom = Image.new("RGBA", (576, 200), "red")
        rail = Image.new("RGBA", (40, 1080), "white")
        decorations = {
            "left": Effect([rail], 60, pixel_ratio=2, source_bounds=(-280, -540, -240, 540)),
            "right": Effect([rail], 60, pixel_ratio=2, source_bounds=(240, -540, 280, 540)),
            "bottom": Effect([bottom], 60, pixel_ratio=2, source_bounds=(-288, -540, 288, -340)),
        }
        gear = Gear({1: [(cap, cap)], 9: [(cap, cap)]*9}, None, (0, 0, 0))
        export = Skin(gear=gear, decorations=decorations)
        preview = Skin(gear=gear, decorations=decorations)
        populate(export, (1, 9))
        populate(preview, (1, 9), preview=True)
        self.assertIs(export.stage_foregrounds[1], export.stage_foregrounds[9])
        self.assertEqual(export.stage_foregrounds[1].frames[0].size, (512, 178))
        self.assertEqual(export.rows, preview.rows)
        self.assertEqual(export.stage_foregrounds[1].frames[0].tobytes(),
                         preview.stage_foregrounds[1].frames[0].tobytes())
        for slot in ("Left", "Right"):
            name = export.rows[1]["Stage" + slot]
            narrow = export.images[f"{name}@2x.png"]
            wide = export.images[f"mania-stage-{slot.lower()}@2x.png"]
            self.assertEqual(narrow.width - wide.width, 275)
            self.assertEqual(narrow.crop(narrow.getbbox()).tobytes(), wide.tobytes())
        self.assertIn("mania-stage-bottom.png", export.images)
        self.assertNotIn("mania-stage-bottom.png", preview.images)
        changed_preview = Skin(gear=gear, decorations=decorations)
        populate(changed_preview, (9,), preview=True, previous_preview=preview)
        self.assertIs(changed_preview.stage_foregrounds[9], preview.stage_foregrounds[9])

    def test_upscroll_moves_authored_lower_rail_with_the_footer(self):
        rail = Image.new("RGBA", (32, 480), "red")
        rail.paste("yellow", (0, 440, 32, 480))
        footer = Effect([Image.new("RGBA", (100, 40), "blue")], 60)
        sides = {"left": Effect([rail], 60, source_bounds=(-280, -540, -240, 540))}
        effect = stage_foreground(216, footer, sides, upscroll=True, move_footer_band=True)
        frame, = effect.frames
        self.assertEqual(frame.getpixel((1, 10)), (255, 255, 0, 255))
        self.assertEqual(frame.getpixel((1, 479)), (255, 0, 0, 255))

    def test_authored_keycaps_keep_position_and_aspect_when_the_footer_overlaps(self):
        cap = Image.new("RGBA", (90, 90), "red")
        rail_art = Image.new("RGBA", (480, 343), "blue")
        footer = Effect([rail_art], 60, pixel_ratio=2, source_bounds=(-240, -557, 240, -214))
        gear = Gear({3: [(cap, cap)]*3, 10: [(cap, cap)]*10}, None, (0, 0, 0),
                    key_layout={3: [((90, 90, -297, 0),)*2]*3,
                                10: [((90, 90, -297-i%2*18, 0),)*2 for i in range(10)]})
        skin = Skin(gear=gear, decorations={"bottom": footer})
        populate(skin, (3, 10), preview=True)
        self.assertEqual([row["HitPosition"] for row in skin.rows.values()], ["335", "335"])
        def red_pixels(name):
            image = skin.images[f"{name}.png"]
            return image.getchannel("R").getbbox()

        low = red_pixels("gear-3k-key0")
        wide = red_pixels("gear-10k-key0")
        alternate = red_pixels("gear-10k-key1")
        self.assertEqual(low[2]-low[0], low[3]-low[1])
        self.assertGreater(low[2]-low[0], wide[2]-wide[0])
        self.assertGreater(alternate[1], wide[1])

    def test_keycap_and_footer_use_the_same_source_coordinates(self):
        cap = Image.new("RGBA", (64, 22), "red")
        footer = Image.new("RGBA", (600, 351), "blue")
        gear = Gear({5: [(cap, cap)]*5}, None, (0, 0, 0),
                    key_layout={5: [((64, 22, -280, x),)*2 for x in (-142, -72, 0, 72, 142)]})
        decoration = Effect([footer], 60, source_bounds=(-300, -581, 300, -230))
        previews = []
        for preview in (False, True):
            skin = Skin(gear=gear, decorations={"bottom": decoration})
            populate(skin, (5,), preview=preview)
            first = skin.images["gear-5k-key0.png"]
            center = first.getchannel("R").getbbox()
            y = 480 - (first.height - (center[1] + center[3])/2)/1.6
            self.assertAlmostEqual(y, (540 + 280)*480/(540 + 581), delta=1)
            self.assertEqual(center[2], first.width)
            self.assertEqual(skin.rows[5]["HitPosition"], "335")
            previews.append(first.tobytes())
        self.assertEqual(*previews)

    def test_four_key_caps_share_the_lane_axis_in_both_states(self):
        idle = Image.new("RGBA", (64, 22), "red")
        pressed = Image.new("RGBA", (64, 22), "lime")
        skin = Skin(gear=Gear({4: [(idle, pressed)]*4}, None, (0, 0, 0), key_layout={
            4: [((64, 22, -280, x), (64, 22, -280, x)) for x in (-140, -48, 48, 140)],
        }))
        populate(skin, (4,))
        row = skin.rows[4]
        self.assertEqual(row["ColumnWidth"], "54,54,54,54")
        for index in range(4):
            for state in ("", "D"):
                key = skin.images[f'{row[f"KeyImage{index}{state}"]}.png']
                left, _, right, _ = key.getbbox()
                self.assertLessEqual(abs(left + right - key.width), 1)

    def test_composited_gear_cannot_cover_the_judgement_line(self):
        rail = Effect([Image.new("RGBA", (256, 480), "blue")], 60)
        for upscroll, y in ((False, 335), (True, 145)):
            with self.subTest(upscroll=upscroll):
                result, _ = cut_foreground_bands(rail, None, (216, 333, 337), upscroll)
                frame = result.frames[0]
                self.assertEqual(frame.getpixel((128, y))[3], 0)
                self.assertEqual(frame.getpixel((128, y+2))[3], 255)
                self.assertEqual(frame.getpixel((19, y))[3], 255)

    def test_two_rails_make_a_single_short_legacy_health_strip(self):
        fill = Image.new("RGBA", (600, 350))
        fill.paste("cyan", (0, 0, 600, 8))
        fill.paste("violet", (0, 340, 600, 350))
        skin = Skin(gear=Gear({4: [(None, None)]*4}, None, (0, 0, 0), health=fill))
        populate(skin, (4,))
        bar = skin.images["scorebar-colour.png"]
        self.assertEqual(bar.size, (156, 4))
        self.assertEqual(bar.getcolors(), [(156*4, (0, 255, 255, 255))])

    def test_native_health_hud_keeps_both_original_rails_in_preview_and_archive(self):
        fill = Image.new("RGBA", (400, 600))
        fill.paste("cyan", (0, 0, 400, 20))
        fill.paste("violet", (0, 580, 400, 600))
        source = GearHealthPlacement(-300, -320, 400, 600, 1, ("left", "right"))
        gear = Gear({1: [(None, None)], 10: [(None, None)]*10}, None, (0, 0, 0), health=fill,
                    health_placement=source)
        rail = Image.new("RGBA", (36, 1080), "gray")
        decorations = {
            "left": Effect([rail], 60, source_bounds=(-280, -540, -240, 540)),
            "right": Effect([rail], 60, source_bounds=(240, -540, 280, 540)),
        }
        exported = Skin(gear=gear, decorations=decorations)
        preview = Skin(gear=gear, decorations=decorations)
        populate(exported, (1, 10))
        populate(preview, (10,), preview=True)
        self.assertEqual(exported.health_hud, preview.health_hud)
        self.assertEqual(exported.images["scorebar-colour@2x.png"].tobytes(),
                         preview.images["scorebar-colour@2x.png"].tobytes())
        converted = exported.images["scorebar-colour.png"]
        self.assertEqual(converted.size, (178, 270))
        self.assertEqual(converted.getpixel((90, 2)), (0, 255, 255, 255))
        self.assertEqual(converted.getpixel((90, 100))[3], 0)
        self.assertEqual(converted.getpixel((90, 267)), (238, 130, 238, 255))
        stream = BytesIO()
        write_archive(exported, stream, "Test skin")
        with ZipFile(stream) as archive:
            layout = json.loads(archive.read("MainHUDComponents.json"))
            health = layout["DrawableInfo"]["global"][-1]
            self.assertEqual(health["Rotation"], -90)
            self.assertEqual(health["Anchor"], "TopCentre")
            self.assertAlmostEqual(health["Position"]["x"], (-135-16)*1.6)
            self.assertEqual(health["Type"], "osu.Game.Skinning.LegacyHealthDisplay, osu.Game")

        legacy = Skin(gear=gear, decorations=decorations)
        populate(legacy, (1,), native_health=False)
        self.assertIsNone(legacy.health_hud)
        self.assertTrue(legacy.stable_health)
        fill = legacy.images["scorebar-colour@2x.png"]
        self.assertEqual(fill.crop(fill.getbbox()).size, (312, 16))
        left, top, right, bottom = fill.getbbox()
        self.assertGreater(top, 0)
        self.assertEqual(legacy.images["scorebar-bg@2x.png"].getbbox(),
                         (left+10, top+32, right+10, bottom+32))

    def test_upscroll_wraps_the_health_drawable_with_its_original_side(self):
        fill = Image.new("RGBA", (360, 20), "cyan")
        source = GearHealthPlacement(-280, -310, 360, 20, 1, ("left",))
        gear = Gear({1: [(None, None)]}, None, (0, 0, 0), health=fill, health_placement=source)
        decorations = {
            "left": Effect([fill], 60, source_bounds=(-310, -540, -240, 540)),
            "bottom": Effect([fill], 60, source_bounds=(-310, -540, 310, -240)),
        }
        skin = Skin(gear=gear, decorations=decorations)
        populate(skin, (1,), upscroll=True, preview=True)
        self.assertEqual(len(skin.health_hud.rows), 2)
        self.assertAlmostEqual(skin.health_hud.rows[1]-skin.health_hud.rows[0], 480)

    def test_gear_health_and_hit_line_have_normal_and_high_resolution_textures(self):
        source = Image.new("RGBA", (360, 10), (30, 210, 185, 255))
        line = Image.new("RGBA", (502, 36), "white")
        gear = Gear({4: [(None, None)]*4}, line, (0, 0, 0), health=source)
        skin = Skin(gear=gear)
        populate(skin, (4,))
        self.assertEqual(skin.rows[4]["StageHint"], "mania-stage-hint")
        self.assertEqual(skin.images["mania-stage-hint@2x.png"].height, 5)
        fill = skin.images["scorebar-colour.png"]
        self.assertEqual(fill.getpixel((0, 0)), source.getpixel((0, 0)))
        self.assertEqual(skin.images["scorebar-colour@2x.png"].size, (2*fill.width, 2*fill.height))
        self.assertIsNotNone(skin.images["scorebar-bg@2x.png"].getbbox())

    def test_modes_with_missing_keys_use_a_separate_compact_footer(self):
        footer = Image.new("RGBA", (160, 64), "blue")
        key = Image.new("RGBA", (24, 20), "white")
        gear = Gear({4: [(key, key)]*4, 5: [(None, None)]*5, 6: [(key, key)]*6}, None, (0, 0, 0))
        skin = Skin(gear=gear, decorations={"bottom": Effect([footer], 20)})
        populate(skin, (4, 5, 6))
        self.assertEqual(skin.rows[4]["StageBottom"], skin.rows[6]["StageBottom"])
        self.assertNotEqual(skin.rows[4]["StageBottom"], skin.rows[5]["StageBottom"])
        self.assertEqual(skin.stage_foregrounds[4].frames[0].size, (216, 86))
        self.assertEqual(skin.stage_foregrounds[5].frames[0].size, (72, 29))

    def test_trigger_with_only_a_key_beam_exports_a_transparent_cap(self):
        entries = [
            {"m_keyMode": 4, "m_trackId": 3, "m_keyPressBarAnim": {"m_PathID": 42, "m_FileID": 0}},
            {"m_keyMode": 8, "m_trackId": 10, "m_keyPressBarAnim": {"m_PathID": 42, "m_FileID": 0}},
            {"m_keyMode": 8, "m_trackId": 11, "m_keyPressBarAnim": {"m_PathID": 0}},
        ]
        controller = SimpleNamespace(deref_parse_as_dict=lambda: {"m_trackButtons": entries})
        root = SimpleNamespace(deref=lambda: SimpleNamespace(assets_file=None))
        beam = KeyBeam(Image.new("RGBA", (80, 628), "white"), 51, (255, 255, 255, 255))
        with patch("converter.walk", return_value=[(("Gear",), ())]), \
             patch("converter.scripts", return_value=[("SteamGearButtonsController", controller)]), \
             patch("converter.read_key_beam", return_value=beam):
            gear = extract_gear(root, (4, 8), djmax_8k_lr=True)
        idle, pressed = gear.keys[8][0]
        self.assertIsNone(idle.getbbox())
        self.assertIs(idle, pressed)
        self.assertTrue(all(image is not None and image.getbbox() is None for image in gear.keys[8][-1]))
        self.assertEqual(gear.keys[8][1], (None, None))
        self.assertEqual(gear.stage_lights[8].colours[0], (255, 255, 255, 255))
        self.assertEqual(gear.stage_lights[8].colours[-1], (0, 0, 0, 1))
        self.assertIsNone(gear.keys[4][0][0].getbbox())
        skin = Skin(gear=gear)
        populate(skin, (4, 8), djmax_8k_lr=True)
        self.assertIn(f'{skin.rows[4]["KeyImage0"]}.png', skin.images)

    def test_stage_light_keeps_original_gradient_and_column_tints(self):
        white = Image.new("RGBA", (2, 8), "white")
        cyan = Image.new("RGBA", (2, 8), (80, 240, 255, 255))
        light = project_stage_light([KeyBeam(cyan, 49, (255, 255, 255, 255)),
                                     KeyBeam(white, 52, (255, 64, 120, 240)),
                                     KeyBeam(white, 52, (255, 64, 120, 240)),
                                     KeyBeam(cyan, 54, (255, 255, 255, 255))])
        keys = [(None, None)] * 4
        skin = Skin(gear=Gear({4: keys}, None, (0, 0, 0), {4: light}))
        populate(skin, (4,))
        output = BytesIO()
        write_archive(skin, output, "Per-column light test")

        with ZipFile(output) as archive:
            ini = archive.read("skin.ini").decode("utf-8-sig")
            self.assertIn("LightPosition: 457\r\n", ini)
            self.assertIn("ColourLight1: 80,240,255,255\r\n", ini)
            self.assertIn("ColourLight2: 255,64,120,240\r\n", ini)
            self.assertIn("ColourLight4: 80,240,255,255\r\n", ini)
            with Image.open(BytesIO(archive.read("mania-stage-light.png"))) as image:
                self.assertEqual(image.tobytes(), white.tobytes())

    def test_animated_sides_keep_the_footer_and_key_layout(self):
        red, green = (Image.new("RGBA", (32, 346), color) for color in ("red", "green"))
        right = Image.new("RGBA", (16, 346), "gold")
        feet = Image.new("RGBA", (160, 64), "blue")
        key = Image.new("RGBA", (24, 20), "white")
        decorations = {
            "left": Effect([red, green], 20),
            "right": Effect([right], 20),
            "bottom": Effect([feet], 20),
        }
        gear = Gear({5: [(key, None)]*5}, None, (0, 0, 0))
        static = Skin(gear=gear, decorations=decorations)
        animated = Skin(gear=gear, decorations=decorations)
        populate(static, (5,))
        populate(animated, (5,), animate_sides=True)
        overlay = animated.stage_foregrounds[5].frames
        self.assertEqual([frame.size for frame in overlay], [(256, 480)]*2)
        self.assertEqual(overlay[0].getpixel((8, 10)), (255, 0, 0, 255))
        self.assertEqual(overlay[1].getpixel((8, 10)), (0, 128, 0, 255))
        self.assertIs(animated.images["mania-stage-bottom-2.png"], overlay[0])
        self.assertIs(animated.images["mania-stage-bottom-3.png"], overlay[1])
        self.assertIs(animated.images["mania-stage-bottom-5.png"], overlay[1])
        self.assertEqual(overlay[0].getpixel((125, 10)), (0, 0, 0, 0))
        footer = static.stage_foregrounds[5].frames[0]
        self.assertEqual(overlay[0].crop((20, 480-footer.height, 236, 480)).tobytes(), footer.tobytes())
        self.assertEqual(animated.rows, static.rows)
        self.assertIs(animated.images["mania-stage-right.png"], right)
        self.assertIsNone(animated.images["mania-stage-left.png"].getbbox())
        self.assertEqual(animated.images["gear-5k-key0.png"].tobytes(), static.images["gear-5k-key0.png"].tobytes())

        no_footer = Skin(gear=gear, decorations={"left": decorations["left"]})
        populate(no_footer, (5,), animate_sides=True)
        self.assertEqual(no_footer.rows[5]["HitPosition"], "405")
        self.assertIs(no_footer.images["gear-5k-key0.png"], key)

    def test_upscroll_composite_keeps_side_pixels_and_centres_the_upright_footer_at_the_top(self):
        left = Image.new("RGBA", (32, 346), "red")
        changed = Image.new("RGBA", left.size, "green")
        footer = Image.new("RGBA", (160, 64), "blue")
        footer.paste("white", (0, 0, footer.width, 16))
        decorations = {"left": Effect([left, changed], 20), "bottom": Effect([footer], 20)}
        key = Image.new("RGBA", (24, 20), "white")
        gear = Gear({5: [(key, None)]*5}, None, (0, 0, 0))
        down = Skin(gear=gear, decorations=decorations)
        up = Skin(gear=gear, decorations=decorations)
        populate(down, (5,), animate_sides=True)
        populate(up, (5,), animate_sides=True, upscroll=True)
        self.assertEqual(up.rows[5], {**down.rows[5], "UpsideDown": "1"})
        self.assertEqual(stage_frame_count(up.stage_foregrounds[5]), stage_frame_count(down.stage_foregrounds[5]))
        self.assertEqual(up.images["gear-5k-key0.png"].tobytes(), down.images["gear-5k-key0.png"].tobytes())
        for upper, lower in zip(up.stage_foregrounds[5].frames, down.stage_foregrounds[5].frames):
            self.assertEqual(upper.crop((0, 0, 20, 480)).tobytes(), lower.crop((0, 0, 20, 480)).tobytes())
            self.assertEqual(upper.crop((20, 0, 236, 86)).tobytes(), lower.crop((20, 394, 236, 480)).tobytes())
            self.assertIsNone(upper.crop((20, 86, 236, 480)).getbbox())


class AnimationTest(unittest.TestCase):
    def test_packed_foreground_preserves_archive_pixels(self):
        red = Image.new("RGBA", (48, 24), (255, 0, 0, 180))
        green = Image.new("RGBA", (48, 24), (0, 255, 0, 210))
        skin = Skin(decorations={"bottom": Effect([red, green], 20, pixel_ratio=2)})
        with patch("converter.STAGE_FRAME_MEMORY", 0):
            populate(skin, (4,))
        sink = BytesIO()
        write_archive(skin, sink, "Packed foreground")
        with ZipFile(sink) as archive:
            self.assertIsNone(archive.testzip())
            with Image.open(BytesIO(archive.read("mania-stage-bottom-0@2x.png"))) as frame:
                self.assertEqual(frame.getpixel((0, 0)), red.getpixel((0, 0)))
            with Image.open(BytesIO(archive.read("mania-stage-bottom-5@2x.png"))) as frame:
                self.assertEqual(frame.getpixel((0, 0)), green.getpixel((0, 0)))
        compact = Skin(decorations=skin.decorations)
        with patch("converter.STAGE_FRAME_MEMORY", 0), patch("converter.ZIP64_LIMIT", 100):
            populate(compact, (4,))
        self.assertEqual(compact.stage_foregrounds[4].pixel_ratio, 1)
        self.assertEqual(stage_frame_count(compact.stage_foregrounds[4]), 6)
        self.assertNotIn("mania-stage-bottom-0@2x.png", compact.images)
        self.assertIn("mania-stage-bottom-5.png", compact.images)

    def test_side_art_that_crosses_a_rail_remains_in_one_foreground_image(self):
        image = Image.new("RGBA", (100, 200), "red")
        texture = Texture(image, .5, .5, 1, (0, 0, 0, 0))
        art = Sprite(texture, 1, 100, 200, 1, (), 0, False, False, decoration_slot="left")
        node = Node(("Gear", "GearPanel", "Character"), None, -240, -410, 1, 1, 0, True, (art,), ())
        with patch("source_preview.extract_source_gear", return_value=Scene((node,), ())):
            effects = extract_decorations(None, ())

        side = effects["left"]
        self.assertEqual(side.overlap / side.pixel_ratio, 36)
        later = Image.new("RGBA", side.frames[0].size, "green")
        later.putalpha(side.frames[0].getchannel("A"))
        effects["left"] = Effect([side.frames[0], later], 20, side.overlap,
                                 pixel_ratio=side.pixel_ratio, source_bounds=side.source_bounds)
        effects["bottom"] = Effect([Image.new("RGBA", (160, 64), "blue")], 60)
        gear = Gear({5: [(Image.new("RGBA", (24, 20), "white"), None)] * 5}, None, (0, 0, 0))
        skin = Skin(gear=gear, decorations=effects)
        animated = Skin(gear=gear, decorations=effects)
        populate(skin, (5,))
        populate(animated, (5,), animate_sides=True)

        frame, = skin.stage_foregrounds[5].frames
        self.assertIsNone(skin.images["mania-stage-left.png"].getbbox())
        self.assertEqual(frame.getpixel((42, 920)), (255, 0, 0, 255))
        self.assertEqual(frame.getpixel((46, 920)), (255, 0, 0, 255))
        self.assertEqual(frame.getpixel((260, 920)), (0, 0, 255, 255))
        self.assertEqual(animated.stage_foregrounds[5].frames[1].getpixel((46, 920)), (0, 128, 0, 255))

    def test_foreground_side_frame_extends_past_legacy_crop(self):
        image = Image.new("RGBA", (332, 1080), "red")
        texture = Texture(image, .5, .5, 1, (0, 0, 0, 0))
        frame = Sprite(texture, 400, 332, 1080, 1, (), 0, False, False)
        node = Node(("Gear", "FgPanel", "D2Deco", "GearLeft"), None, -417, -90, 1, 1, 0, True, (frame,), ())
        scene = assign_decoration_slots(Scene((node,), ()))
        with patch("source_preview.extract_source_gear", return_value=scene):
            decorations = extract_decorations(None, ())

        self.assertEqual(set(decorations), {"left"})
        output, = decorations["left"].frames
        self.assertEqual(decorations["left"].pixel_ratio, 2)
        self.assertEqual(output.height, 1170)
        self.assertEqual(output.getpixel((0, 1160)), (255, 0, 0, 255))

    def test_long_beat_loop_uses_native_phase_and_keeps_target_duration(self):
        image = Image.new("RGBA", (32, 40), "white")
        texture = Texture(image, .5, .5, 1, (0, 0, 0, 0))
        art = Sprite(texture, 1, 32, 40, 1, (), 0, False, False, decoration_slot="left")
        node = Node(("Gear", "GearPanel", "Left"), None, -260, 0, 1, 1, 0, True, (art,), ())
        keys = ({"time": 0, "value": 0}, {"time": 1, "value": 1}, {"time": 2, "value": 0})
        colour = Clip(((0, "m_Color.r", keys),), 2, False, beats_per_measure=.125, automatic=False)
        fever = Clip(((0, "m_Color.a", ({"time": 0, "value": 0},)),), 1, False, trigger=("fever", 0))
        scene = Scene((node,), (colour, fever))
        self.assertEqual(decoration_periods(scene)["left"], 16*60)
        with patch("source_preview.extract_source_gear", return_value=scene):
            decorations = extract_decorations(None, ())
        left = decorations["left"]
        self.assertEqual(len(left.frames), 180)
        self.assertEqual(left.frames[0].getpixel((5, 540)), (0, 255, 255, 255))
        self.assertEqual(left.frames[90].getpixel((5, 540)), (255, 255, 255, 255))

        skin = Skin(decorations=decorations)
        populate(skin, (4,), animate_sides=True)
        overlay = skin.stage_foregrounds[4]
        self.assertEqual(stage_frame_count(overlay), 16*60)
        self.assertIs(skin.images["mania-stage-bottom-480@2x.png"], overlay.frames[90])
        self.assertIn("mania-stage-bottom-959.png", skin.images)
        self.assertNotIn("mania-stage-bottom-960.png", skin.images)

    def test_fractional_side_period_shares_the_original_twenty_second_cycle(self):
        side = Effect([Image.new("RGBA", (8, 16), (index, 0, 0, 255)) for index in range(20)], 13)
        bottom = Effect([Image.new("RGBA", (48, 12), (0, index, 0, 255)) for index in range(2)], 1)
        foreground = stage_foreground(216, bottom, {"left": side})

        self.assertEqual(stage_frame_count(foreground), 20 * 60)
        middle = stage_pixels(foreground.frames[len(foreground.frames) // 2])
        self.assertEqual(middle.getpixel((2, 100)), (10, 0, 0, 255))

    def test_composite_fits_whole_repetitions_when_the_exact_period_is_over_the_limit(self):
        side = Effect([Image.new("RGBA", (8, 16), (index, 0, 0, 255)) for index in range(13)], 13 * 60 / 131)
        bottom = Effect([Image.new("RGBA", (48, 12), (0, index, 0, 255)) for index in range(2)], .5)
        foreground = stage_foreground(216, bottom, {"left": side})

        self.assertEqual(stage_frame_count(foreground), 24 * 60)
        self.assertEqual(stage_pixels(foreground.frames[-1]).getpixel((2, 100)), (12, 0, 0, 255))
        self.assertEqual(stage_pixels(foreground.frames[0]).getpixel((2, 100)), (0, 0, 0, 255))

    def test_complete_period_includes_the_slowest_authored_cycle(self):
        self.assertEqual(stage_loop_frames([30, 72, Fraction(1200, 13), 120]), 60 * 60)
        self.assertEqual(stage_loop_frames([120 * 60]), 120 * 60)

    def test_bake_fits_a_free_running_sprite_inside_a_long_beat_cycle(self):
        texture = Texture(Image.new("RGBA", (8, 8), "white"), .5, .5, 1, (0, 0, 0, 0))
        sprite = Sprite(texture, 1, 8, 8, 1, (texture,) * 19, 3.2, True, False, decoration_slot="bottom")
        node = Node(("Gear", "GearPanel", "Bottom"), None, 0, -400, 1, 1, 0, True, (sprite,), ())
        keys = ({"time": 0, "value": 0}, {"time": 1, "value": 1})
        clip = Clip(((0, "m_Color.r", keys),), 1, False, beats_per_measure=.0625)
        scene = Scene((node,), (clip,))
        period = decoration_periods(scene)["bottom"]
        fitted = fit_decoration_cycles(scene, period)

        self.assertEqual(period, Fraction(1920))
        self.assertAlmostEqual(fitted.nodes[0].art[0].fps * 32 / 19, 5)
        self.assertEqual(fitted.clips[0].beats_per_measure, clip.beats_per_measure)
        self.assertEqual(scene.nodes[0].art[0].fps, 3.2)


if __name__ == "__main__":
    unittest.main()
