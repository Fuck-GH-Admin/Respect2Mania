from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from wave import open as wave_open
from zipfile import ZipFile

from converter import MODES
from mania_preview import (DEFAULT_SPEED, HIT_WINDOWS, KEY_LABELS, MISS, SAMPLE_RATE, SPEED_RANGE,
                           PracticeState, hit_result, practice_chart, scroll_time, write_practice_chart)


class ManiaPreviewTest(TestCase):
    def test_lazer_speed_controls_reference_time_and_distance(self):
        slowest, fastest = SPEED_RANGE
        self.assertEqual(scroll_time(slowest), 11485)
        self.assertEqual(int(scroll_time(DEFAULT_SPEED)), 1435)
        self.assertEqual(int(scroll_time(fastest)), 287)
        chart = practice_chart(4)
        for hit_position in (302, 402):
            self.assertAlmostEqual(chart.y_at(2000, 2000-scroll_time(32.5), hit_position, 32.5),
                                   hit_position-402)

    def test_scrolling_crosses_velocity_changes_without_moving_hit_times(self):
        chart = practice_chart(5)
        notes = chart.notes
        hold = next(note for note in notes if note.end)
        self.assertEqual((hold.lane, hold.start, hold.end), (2, 3000, 5750))
        self.assertEqual(chart.distance_at(4500)-chart.distance_at(3500), 750)
        self.assertEqual(chart.distance_at(5500)-chart.distance_at(4500), 1000)
        self.assertEqual(chart.y_at(hold.start, hold.start, 291, DEFAULT_SPEED), 291)
        self.assertEqual(chart.y_at(hold.end, hold.end, 291, DEFAULT_SPEED), 291)

    def test_exported_chart_shares_timing_audio_and_lane_mapping(self):
        self.assertEqual(tuple(KEY_LABELS), MODES)
        for keys in MODES:
            with self.subTest(keys=keys):
                chart = practice_chart(keys)
                self.assertEqual(len(set(KEY_LABELS[keys])), keys)
                self.assertEqual({note.lane for note in chart.notes}, set(range(keys)))
                self.assertTrue(any(note.end is not None for note in chart.notes))
                end_by_lane = {}
                for note in chart.notes:
                    self.assertGreater(note.start, end_by_lane.get(note.lane, 0))
                    end_by_lane[note.lane] = note.end or note.start
                objects = chart.osu().split("[HitObjects]\n", 1)[1].splitlines()
                for note, row in zip(chart.notes, objects, strict=True):
                    self.assertEqual(int(row.split(",", 1)[0]) * keys // 512, note.lane)
        chart = practice_chart(5)
        with TemporaryDirectory() as directory:
            path = write_practice_chart(chart, Path(directory)/"check.osz")
            with ZipFile(path) as archive:
                self.assertIsNone(archive.testzip())
                self.assertEqual(archive.read("Respect2Mania Skin Check [5K].osu").decode(), chart.osu())
                self.assertIn("256,192,3000,128,0,5750:", chart.osu())
                with wave_open(BytesIO(archive.read("check.wav"))) as audio:
                    self.assertEqual(audio.getframerate(), SAMPLE_RATE)
                    self.assertEqual(audio.getnframes(), chart.duration*SAMPLE_RATE//1000)

    def test_windows_and_multikey_input(self):
        self.assertEqual(hit_result(19.5), 0)
        self.assertEqual(hit_result(-19.51), 1)
        self.assertEqual(hit_result(HIT_WINDOWS[MISS]), MISS)
        self.assertIsNone(hit_result(HIT_WINDOWS[MISS]+.01))
        state = PracticeState(practice_chart(5))
        self.assertTrue(state.press(0, 2000))
        self.assertFalse(state.press(0, 2010))
        state.release(0, 2020)
        state.press(4, 2500)
        state.release(4, 2520)
        state.press(2, 3000)
        self.assertTrue(state.press(0, 3500))
        self.assertTrue(state.press(4, 3500))
        self.assertEqual(state.pressed, {0, 2, 4})
        self.assertEqual(state.combo, 5)

    def test_hold_pins_after_head_and_release_uses_lazer_lenience(self):
        state = PracticeState(practice_chart(5))
        state.press(2, 2986)
        hold = next(item for item in state.notes if item.note.end)
        self.assertTrue(hold.pinned)
        self.assertEqual(hold.holding_since, 2986)
        self.assertTrue(state.release(2, 5778))
        self.assertEqual(state.last_hit.result, 0)
        self.assertEqual(state.last_hit.offset, 28)
        self.assertEqual(state.hold_lights[2], (2986, 5778))

    def test_regrab_after_hold_break_caps_the_tail(self):
        state = PracticeState(practice_chart(5))
        state.press(2, 3000)
        self.assertFalse(state.release(2, 4300))
        hold = next(item for item in state.notes if item.note.end)
        self.assertFalse(hold.pinned)
        self.assertEqual(hold.missed_at, 4300)
        state.press(2, 4500)
        self.assertTrue(state.release(2, 5750))
        self.assertEqual(state.last_hit.result, MISS-1)
