from io import BytesIO
from types import SimpleNamespace
import unittest
from zipfile import ZipFile

from PIL import Image, ImageDraw

from converter import Effect, Lane, Skin, hold_images, populate, write_archive
from decorations import Curve


class NotesTest(unittest.TestCase):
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

    def test_independent_decoration_slots_export(self):
        tap = Image.new("RGBA", (16, 16), "red")
        changed = Image.new("RGBA", (16, 16), "green")
        lane = Lane(tap, tap, tap, tap)
        skin = Skin(notes={4: [lane]*4, 5: [lane]*5}, decorations={
            "left": Effect([tap, changed], 20),
            "bottom": Effect([changed, tap], 20),
        })
        populate(skin, (4, 5))
        sink = BytesIO()
        write_archive(skin, sink, "Test skin")
        with ZipFile(sink) as archive:
            self.assertIsNone(archive.testzip())
            names = archive.namelist()
            self.assertIn("mania-stage-left.png", names)
            self.assertIn("respect2mania/left/001.png", names)
            self.assertIn("mania-stage-bottom-4k-1.png", names)
            self.assertIn("mania-stage-bottom-5k-1.png", names)
            self.assertNotIn("mania-stage-right.png", names)
            self.assertEqual(skin.rows[5]["StageBottom"], "mania-stage-bottom-5k")


class AnimationTest(unittest.TestCase):
    def test_linear_and_step_sampling(self):
        self.assertEqual(Curve([0, 2], [1, 5]).sample(1), 3)
        step = Curve([0, 2], [1, 5], step=True)
        self.assertEqual(step.sample(1), 1)
        self.assertEqual(step.sample(2), 5)


if __name__ == "__main__":
    unittest.main()
