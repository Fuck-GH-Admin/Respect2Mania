from unittest import TestCase

from PIL import Image, ImageDraw

from thumbnails import note_shape, visible_art


class NoteShapeTest(TestCase):
    def test_shape_ignores_transparent_padding_and_faint_pixels(self):
        padded = Image.new("RGBA", (120, 48))
        draw = ImageDraw.Draw(padded)
        draw.ellipse((44, 8, 75, 39), fill="white")
        draw.point((0, 0), fill=(255, 255, 255, 5))
        self.assertEqual(note_shape([visible_art(padded)]), "球")

    def test_horizontal_mixed_and_empty_notes(self):
        bar = Image.new("RGBA", (80, 18), "white")
        round_note = Image.new("RGBA", (40, 40), "white")
        self.assertEqual(note_shape([bar]), "砖")
        self.assertEqual(note_shape([round_note, bar]), "球／砖")
        self.assertEqual(note_shape([Image.new("RGBA", (40, 40))]), "")
