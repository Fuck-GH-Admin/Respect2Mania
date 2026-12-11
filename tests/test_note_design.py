from io import BytesIO
import unittest
from zipfile import ZipFile

from PIL import Image

from catalog import CUSTOM_NOTE, automatic_skin_name, skin_filename
from converter import Lane, Skin, populate, prepare_note_art, write_archive
from note_design import NoteDesign, TrackDesign
from project import REPOSITORY_URL


class NoteDesignTest(unittest.TestCase):
    def test_original_colour_and_scale_apply_to_holds_and_every_animation_frame(self):
        tap = Image.new("RGBA", (12, 12), "white")
        head = Image.new("RGBA", (12, 6), "white")
        body = Image.new("RGBA", (12, 1), "white")
        lane = Lane(tap, head, body, head, {"tap": (tap, tap.copy()), "body": (body,)})
        original = {2: [lane, lane]}
        at_default = prepare_note_art(original, (2,), NoteDesign(), custom=False)
        self.assertIs(at_default[2][0], lane)

        design = NoteDesign(scale=50, tracks={2: (TrackDesign(note_colour=(255, 20, 90)), TrackDesign())})
        recoloured, white = prepare_note_art(original, (2,), design, custom=False)[2]
        for part in ("tap", "head", "body", "tail"):
            art = getattr(recoloured, part)
            self.assertEqual(art.width, 2 * getattr(lane, part).width)
            self.assertEqual(art.getpixel((12, 0)), (255, 20, 90, 255))
            self.assertEqual(art.getpixel((0, 0))[3], 0)
        self.assertEqual(recoloured.animations["tap"][1].tobytes(), recoloured.tap.tobytes())
        self.assertEqual(recoloured.animations["body"][0].tobytes(), recoloured.body.tobytes())
        self.assertEqual(white.tap.getpixel((12, 0)), (255, 255, 255, 255))
        self.assertEqual(lane.tap.getpixel((0, 0)), (255, 255, 255, 255))

    def test_custom_shapes_defaults_and_lane_colours_survive_archive(self):
        design = NoteDesign(ball_colour=(245, 64, 64), brick_colour=(35, 224, 107),
                            tracks={3: (TrackDesign(track_colour=(30, 35, 70)), TrackDesign("brick"),
                                        TrackDesign("ball", (77, 170, 255)))})
        self.assertEqual(NoteDesign.from_settings(design.dumps()), design)
        notes = prepare_note_art({}, (1, 3), design, custom=True)
        ball, brick, other_ball = notes[3]
        self.assertGreater(ball.tap.height, brick.tap.height)
        self.assertEqual(ball.tap.getpixel((49, 54))[:3], design.ball_colour)
        self.assertEqual(brick.tap.getpixel((49, 14))[:3], design.brick_colour)
        self.assertEqual(other_ball.tap.getpixel((49, 54))[:3], (77, 170, 255))
        self.assertIs(notes[1][0], ball)
        skin = Skin(notes=notes)
        populate(skin, (1, 3), note_design=design)
        self.assertEqual(skin.rows[3]["Colour1"], "30,35,70,255")
        self.assertNotIn("Colour1", skin.rows[1])
        output = BytesIO()
        write_archive(skin, output, "Test")
        with ZipFile(output) as archive:
            ini = archive.read("skin.ini").decode("utf-8-sig").splitlines()
            self.assertIn(f"// Exported with Respect2Mania: {REPOSITORY_URL}", ini)
            self.assertIn("Colour1: 30,35,70,255", ini)
            self.assertEqual(set(archive.namelist()), {"skin.ini", *skin.images})

    def test_automatic_skin_name_matches_visible_components_in_requested_order(self):
        selection = {"gear": "GearVex2", "note": CUSTOM_NOTE, "judgement": "JudgementPixelArt",
                     "combo": "ComboDefault", "coolbomb": "CoolbombTradition"}
        name = automatic_skin_name(selection)
        self.assertEqual(name, "EXTENSION 2 + 自定义音符 + PixelArt + RESPECT")
        self.assertEqual(skin_filename(name), name + ".osk")
        self.assertEqual(skin_filename("CON"), "_CON.osk")
        self.assertEqual(skin_filename('A/B: C'), "A_B_ C.osk")
