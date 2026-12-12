"""Paint an interactive approximation of the selected mania skin."""

from bisect import bisect_right
from collections import OrderedDict
from dataclasses import dataclass, replace
from itertools import accumulate
from weakref import ref

from PySide6.QtCore import QElapsedTimer, QPointF, QRectF, Qt, QTimer, Signal
from PySide6.QtGui import QColor, QFont, QImage, QLinearGradient, QPainter, QPainterPath, QPen
from PySide6.QtWidgets import QSizePolicy, QWidget
from PIL import Image, ImageChops, ImageFilter, ImageOps

from background import BackgroundVideo
from converter import (COLUMN_WIDTHS, LEGACY_SCALE, LEGACY_STAGE_FPS, LEGACY_STAGE_HEIGHT, MANIA_MARKER_FPS,
                       MANIA_HOLD_BODY_FRAME_MS, OSU_COMBO_POSITION, OSU_LIGHTING_SPAN, SIDE_TRACKS, PackedStageFrame,
                       STABLE_HEALTH_SCALE, stage_frame_count)
from judgement import JUDGEMENT_VISIBLE_SECONDS
from mania_preview import DEFAULT_SPEED, KEY_LABELS, MEASURE_MS, RESULT_ASSETS, PracticeState, practice_chart
from preview_demo import (
    CONTINUE_PENALTY, DEFAULT_SCROLL_SPEED, DEMO_BGA_START, DEMO_CLOCK, RANK_REVEAL_SECONDS, RESULT_REVEAL_SECONDS,
    SCROLL_UNITS_PER_SPEED,
    cues, fever_multiplier, frame_at, record_health, side_warnings, timing_input, timing_inputs,
)
from source_preview import IDENTITY, NOTE_POOL_Y, SIDE_NOTE_GREEN, STAGE_HEIGHT, STAGE_WIDTH, TRIGGER_TRACKS, WHITE, Layer
from sounds import PracticeAudio
from stage_failure import FAILURE_REPLAY_DELAY
from source_render import paint_source_layer
from timing import DEFAULT_TIMING_HEIGHT, TIMING_POSITION_STEP

INK = QColor("#93a1bb")
ACCENT = QColor("#7eedcc")
OPENING_FADE_SECONDS = .65
KEY_GUIDE_OVERLAP_SECONDS = .3
IMAGE_CACHE_BYTES = 32*1024*1024
OSU_COMBO_PULSE_MS = 300
OSU_COMBO_ROLL_MS = 20
OSU_LIGHT_RELEASE_MS = 250
OSU_JUDGEMENT_POSITION = 300
OSU_PREVIEW_WIDTH = LEGACY_STAGE_HEIGHT * 16/9
OSK_HIT_RESULTS = {"max": "300g", "max100": "300", "max80": "200", "max60": "100", "max40": "50", "break": "0"}
PRACTICE_KEYS = {mode: {Qt.Key[f"Key_{label if label != ';' else 'Semicolon'}"].value: lane
                        for lane, label in enumerate(labels)} for mode, labels in KEY_LABELS.items()}


@dataclass(frozen=True)
class HudPlacement:
    position: int = 0
    display: str = "front"


class PreviewStage(QWidget):
    fever_triggered = Signal(int)
    clear_triggered = Signal(str)
    failure_triggered = Signal()
    demo_phase_changed = Signal()
    background_failed = Signal(str)
    practice_changed = Signal()

    def __init__(self):
        super().__init__()
        self.setMinimumSize(320, 285)
        self.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Expanding)
        self.skin = None
        self.mode = 4
        self.osk_upscroll = False
        self.osk_speed = DEFAULT_SPEED
        self.practice = None
        self.practice_audio = None
        self.practice_silent = False
        self.practice_timer = QTimer(self)
        self.practice_timer.setTimerType(Qt.TimerType.PreciseTimer)
        self.practice_timer.setInterval(8)
        self.practice_timer.timeout.connect(self.advance_practice)
        self.frame = -1
        self.pending = False
        self.pending_message = "正在更新预览…"
        self.placeholder = "正在寻找 DJMAX 安装"
        self.images = OrderedDict()
        self.image_bytes = 0
        self.source = None
        self.timing_style = "both"
        self.timing_setting = "NORMAL"
        self.timing_position = 0
        self.hud_placements = dict.fromkeys(("combo", "judgement", "fever"),HudPlacement())
        self.key_beam = 1
        self.scroll_speed = DEFAULT_SCROLL_SPEED
        self.side_alarm = "full"
        self.side_panel_position = 0
        self.side_note_color = SIDE_NOTE_GREEN
        self.trigger_note_color = "red"
        self.gear_transparency = 0
        self.fog_enabled = False
        self.fog_start = 0
        self.background_level = 0
        self.background_video = None
        self.failure_video = None
        self.failure_start = 0
        self.background_failed_once = False
        self.background_frame = None
        self.background_picture = None
        self.result_background = None
        self.show_key_guide = True
        self.demo_clock = QElapsedTimer()
        self.resume_clock = QElapsedTimer()
        self.demo_time_offset = 0
        self.pause_at = None
        self.demo_cues = ()
        self.demo_keys = ()
        self.manual_keys = []
        self.manual_health = []
        self.demo_profile = "mixed"
        self.demo_end = 0
        self.demo_failure_at = None
        self.demo_result = None
        self.demo_finished = False
        self.demo_continued = False
        self.demo_opening = False
        self.demo_guide_duration = 0
        self.pressed_track = None
        self.released_track = None
        self.release_clock = QElapsedTimer()
        self.animate_stage = False
        self.fever_level = 0
        self.fever_clock = QElapsedTimer()
        self.fever_level_clock = QElapsedTimer()
        self.demo_fever_changes = []
        self.demo_fever_stops = []
        self.last_fever_sound = None
        self.hit_track = None
        self.hit_result = "max"
        self.hit_offset = None
        self.hit_clock = QElapsedTimer()
        self.press_clock = QElapsedTimer()
        self.press_timer = QTimer(self)
        self.press_timer.setSingleShot(True)
        self.press_timer.timeout.connect(self.release_track)
        self.combo = None
        self.combo_count = 0
        self.combo_before_break = 0
        self.combo_clock = QElapsedTimer()
        self.combo_title_clock = QElapsedTimer()
        self.combo_timer = QTimer(self)
        self.combo_timer.setInterval(16)
        self.combo_timer.timeout.connect(self.advance_combo)
        self.player = QTimer(self)
        self.player.timeout.connect(self.advance)
        self.decoration_clock = QElapsedTimer()
        self.decoration_timer = QTimer(self)
        self.decoration_timer.setInterval(50)
        self.decoration_timer.timeout.connect(self.advance_scene)

    def set_skin(self, skin, mode, combo=None, source=None):
        self.stop_practice()
        self.player.stop()
        self.combo_timer.stop()
        self.press_timer.stop()
        self.decoration_timer.stop()
        self.close_background_video()
        self.close_failure_video()
        self.background_failed_once = False
        self.skin = skin
        self.combo = combo
        self.source = source
        self.fog_start = 0
        self.demo_clock.invalidate()
        self.resume_clock.invalidate()
        self.demo_time_offset = 0
        self.pause_at = None
        self.demo_result = None
        self.demo_finished = False
        self.demo_continued = False
        self.demo_opening = False
        self.demo_guide_duration = 0
        self.result_background = None
        self.build_demo()
        self.manual_keys.clear()
        self.manual_health.clear()
        self.pressed_track = None
        self.released_track = None
        self.fever_level = 0
        self.fever_clock.invalidate()
        self.fever_level_clock.invalidate()
        self.demo_fever_changes.clear()
        self.demo_fever_stops.clear()
        self.last_fever_sound = None
        self.hit_track = None
        self.hit_clock.invalidate()
        self.combo_count = 0
        self.combo_before_break = 0
        self.mode = mode
        self.frame = -1
        self.images.clear()
        self.last_packed_picture = None
        self.osk_animations = {}
        self.image_bytes = 0
        animated_notes = skin and any(lane.animations for lane in skin.notes.get(mode, ()))
        foreground = skin.stage_foregrounds.get(mode) if skin else None
        self.animate_stage = bool(source or animated_notes or (foreground and len(foreground.frames) > 1))
        self.decoration_clock.start()
        if self.animate_stage:
            self.decoration_timer.start(16 if source or animated_notes else 50)
        self.update()

    def play(self):
        if self.practice is not None:
            self.stop_practice()
        if self.source:
            notes = self.source.button_notes
            if notes:
                self.press_track(notes[len(notes)//2].track)
                self.press_timer.start(160)
        elif self.skin:
            self.press_track(self.mode // 2)
            self.press_timer.start(160)
        self.play_hit()

    def start_practice(self):
        if self.source or not self.skin or self.mode not in self.skin.notes or self.pending:
            return
        self.stop_practice()
        self.press_timer.stop()
        self.combo_timer.stop()
        self.release_track()
        self.hit_clock.invalidate()
        self.frame = -1
        self.player.stop()
        chart = practice_chart(self.mode)
        self.practice = PracticeState(chart)
        self.practice_audio = PracticeAudio(chart)
        self.practice_silent = not self.practice_audio.start()
        self.setFocus(Qt.FocusReason.OtherFocusReason)
        self.practice_timer.start()
        self.practice_changed.emit()
        self.update()

    def stop_practice(self, *, finished=False):
        if self.practice is None:
            return
        self.practice_timer.stop()
        if self.practice_audio is not None:
            self.practice_audio.close()
            self.practice_audio = None
        if not finished:
            self.practice = None
            self.combo_count = 0
            self.manual_health.clear()
        else:
            self.practice.pressed.clear()
            self.practice.released.clear()
        self.practice_changed.emit()
        self.update()

    def advance_practice(self):
        if self.practice_audio is None:
            return
        time = self.practice_audio.time()
        self.practice.advance(time)
        if time >= self.practice.chart.duration:
            self.stop_practice(finished=True)
        self.update()

    def practice_key(self, lane, down):
        if self.practice_audio is None:
            return
        time = self.practice_audio.time()
        hit = self.practice.press(lane, time) if down else self.practice.release(lane, time)
        if hit:
            self.practice_audio.hit()
        self.update()

    def keyPressEvent(self, event):
        if self.practice_audio is not None:
            if event.key() == Qt.Key.Key_Escape:
                self.stop_practice()
                event.accept()
                return
            if (lane := PRACTICE_KEYS[self.mode].get(event.key())) is not None:
                if not event.isAutoRepeat():
                    self.practice_key(lane, True)
                event.accept()
                return
        super().keyPressEvent(event)

    def keyReleaseEvent(self, event):
        if self.practice_audio is not None and (lane := PRACTICE_KEYS[self.mode].get(event.key())) is not None:
            if not event.isAutoRepeat():
                self.practice_key(lane, False)
            event.accept()
            return
        super().keyReleaseEvent(event)

    def focusOutEvent(self, event):
        if self.practice_audio is not None:
            for lane in tuple(self.practice.pressed):
                self.practice_key(lane, False)
        super().focusOutEvent(event)

    def toggle_demo(self, active):
        self.close_failure_video()
        self.demo_fever_stops.clear()
        self.last_fever_sound = None
        self.pause_at = None
        self.demo_result = None
        self.demo_finished = False
        self.demo_continued = False
        self.demo_opening = False
        self.demo_guide_duration = 0
        self.result_background = None
        self.resume_clock.invalidate()
        self.demo_time_offset = 0
        if active and self.demo_cues:
            self.fog_start = 0
            self.release_track()
            self.hit_clock.invalidate()
            self.combo_timer.stop()
            self.combo_count = 0
            opening = self.source.opening
            if self.show_key_guide and opening and opening.key_guide:
                self.demo_guide_duration = opening.key_guide.duration(self.mode)
                self.demo_time_offset = -self.demo_guide_duration
            if self.background_level and self.source.background and opening and opening.duration:
                first = self.sample_background(3.4)
                if first is not None:
                    self.demo_time_offset -= opening.duration+OPENING_FADE_SECONDS-self.guide_overlap
                    self.demo_opening = True
            self.demo_clock.start()
            self.demo_fever_changes = [(0,self.fever_level)] if self.fever_level else []
        else:
            self.demo_clock.invalidate()
            self.fog_start = self.decoration_clock.elapsed()/1000
            self.close_background_video()
        self.update()

    def build_demo(self):
        buttons = self.source.button_notes if self.source else ()
        sides = tuple(note.track for note in self.source.notes if note.track in SIDE_TRACKS) if self.source else ()
        self.demo_cues = cues(tuple(note.track for note in buttons),sides,self.demo_profile) if buttons else ()
        self.demo_keys = tuple((cue.track,*keys) for cue in self.demo_cues if (keys := cue.key_times))
        last_note = max((max(cue.end,cue.key_up) for cue in self.demo_cues),default=0)
        last_judgement = max((time for cue in self.demo_cues for time,_,_ in cue.hit_samples(DEMO_CLOCK)),default=0)
        self.demo_end = max(last_note,last_judgement)
        self.demo_failure_at = None
        if self.demo_profile == "failure" and self.demo_cues:
            self.demo_failure_at = next((when for when,health in self.demo_frame(self.demo_end).health_changes
                                         if health<=0),None)
            if self.demo_failure_at is not None:
                self.demo_end = self.demo_failure_at

    def set_demo_profile(self, profile):
        self.demo_profile = profile
        self.build_demo()
        self.toggle_demo(self.demo_clock.isValid())
        self.demo_phase_changed.emit()

    def demo_time(self):
        return self.pause_at if self.pause_at is not None else self.demo_time_offset+self.demo_clock.elapsed()/1000

    @property
    def guide_overlap(self):
        return min(KEY_GUIDE_OVERLAP_SECONDS,self.demo_guide_duration)

    def preview_pause(self):
        if not self.demo_clock.isValid() or self.resume_clock.isValid() or self.demo_opening:
            return
        if self.demo_finished:
            self.toggle_demo(True)
        elif self.demo_result is not None:
            return
        elif self.pause_at is None:
            self.pause_at = self.demo_time()
            self.demo_fever_stops.append(self.pause_at)
        elif self.source.countdown:
            self.resume_clock.start()
        else:
            self.resume_demo()
        self.demo_phase_changed.emit()
        self.update()

    def resume_demo(self, overshoot=0):
        self.demo_continued = True
        self.demo_time_offset = self.pause_at+overshoot
        self.pause_at = None
        self.resume_clock.invalidate()
        self.demo_clock.start()

    def demo_frame(self, total_time):
        duration = self.combo.visible_duration if self.combo else 1.0
        return frame_at(self.demo_cues,total_time,self.demo_fever_changes,combo_duration=duration,
                        auto_fever=not self.demo_fever_changes,clock=DEMO_CLOCK,fever_stops=self.demo_fever_stops)

    def current_award(self):
        if self.source and self.source.awards and self.demo_result:
            return self.source.awards.get(self.demo_result.clear_event)
        return None

    def demo_intro_time(self):
        award = self.current_award()
        return self.demo_time()-self.demo_end-(award.duration if award else .45)

    def advance_scene(self):
        if (not self.animate_stage and self.active_osk_judgement() is None and
                (not self.release_clock.isValid() or self.release_clock.elapsed() >= OSU_LIGHT_RELEASE_MS)):
            self.decoration_timer.stop()
        if self.demo_finished:
            intro = self.source.clear_intro
            if self.failure_video or (intro and intro.ranks and intro.has_result_ring and self.demo_failure_at is None):
                self.update()
            return
        if self.resume_clock.isValid():
            over = self.resume_clock.elapsed()/1000-self.source.countdown.duration
            if over >= 0:
                self.resume_demo(over)
                self.demo_phase_changed.emit()
        if self.demo_clock.isValid() and self.pause_at is None and not self.demo_finished:
            time = self.demo_time()
            if self.demo_opening and time+self.demo_guide_duration>=self.guide_overlap:
                self.demo_opening = False
                self.demo_phase_changed.emit()
            if time >= self.demo_end:
                self.advance_ending(time)
            elif time >= 0 and not self.demo_fever_changes:
                fever = self.demo_frame(time).fever
                if fever.level and fever.age is not None and fever.age < .2:
                    event = round((time-fever.age)*1000)
                    if event != self.last_fever_sound:
                        self.last_fever_sound = event
                        self.fever_triggered.emit(fever.level)
        self.update()

    def advance_ending(self, time):
        failed = self.demo_failure_at is not None
        if self.demo_result is None:
            self.demo_result = self.demo_frame(self.demo_end)
            if failed:
                self.start_failure()
            else:
                if image := self.background_at(self.demo_end):
                    self.result_background = image.filter(ImageFilter.GaussianBlur(9))
                if event := self.demo_result.clear_event:
                    self.clear_triggered.emit(event)
            self.demo_phase_changed.emit()
        if failed:
            finished = time >= self.failure_start+FAILURE_REPLAY_DELAY
        else:
            intro = self.source.clear_intro
            duration = intro.duration if intro else 0
            if intro and intro.has_result_ring:
                ring = intro.ranks.ring if intro.ranks else None
                duration += ring.rank_start(self.demo_result.scoring_counts) if ring else RESULT_REVEAL_SECONDS
            finished = self.demo_intro_time() >= duration
        if finished:
            self.demo_finished = True
            self.demo_phase_changed.emit()

    def start_failure(self):
        self.close_background_video()
        media = self.source.failure
        if media and media.video:
            try:
                self.failure_video = BackgroundVideo(media.video)
                self.failure_video.frame(0)
            except (ValueError,IndexError):
                self.close_failure_video()
        self.failure_start = self.demo_time()
        self.failure_triggered.emit()

    def close_failure_video(self):
        if self.failure_video is not None:
            self.failure_video.close()
            self.failure_video = None
            self.background_frame = self.background_picture = None

    def close_background_video(self):
        if self.background_video is not None:
            self.background_video.close()
        self.background_video = None
        self.background_frame = self.background_picture = None

    def set_background_level(self, level):
        self.background_level = level
        if not level:
            self.close_background_video()
        self.update()

    def set_gear_transparency(self, value):
        self.gear_transparency = value/100
        self.update()

    def set_fog(self, enabled):
        self.fog_enabled = enabled
        self.fog_start = (max(0,self.demo_time()) if self.demo_clock.isValid()
                          else self.decoration_clock.elapsed()/1000)
        self.update()

    def background_at(self, time):
        if time >= DEMO_BGA_START:
            return self.sample_background(time - DEMO_BGA_START)
        return None

    def sample_background(self, time):
        if not self.source or not self.background_level or not self.source.background or self.background_failed_once:
            return None
        try:
            if self.background_video is None:
                self.background_video = BackgroundVideo(self.source.background.video)
            return self.background_video.frame(time)
        except (ValueError,IndexError) as error:
            self.close_background_video()
            self.background_failed_once = True
            self.background_failed.emit(str(error))
            return None

    def set_scroll_speed(self, value):
        self.scroll_speed = value
        self.update()

    def play_hit(self, result="max", timing_offset=None):
        record_health(self.manual_health,self.decoration_clock.elapsed()/1000,result)
        self.hit_track = self.pressed_track
        self.hit_result = result
        self.hit_offset = timing_offset
        self.hit_clock.start()
        if self.active_osk_judgement() is not None:
            self.decoration_timer.start(16)
        if self.skin and self.skin.coolbomb:
            self.frame = 0
            self.player.start(max(16, round(1000 / max(1, self.skin.coolbomb.fps))))
        if not self.source and self.skin and self.skin.combo_digits:
            if result == "break":
                self.combo_before_break = self.combo_count
                self.combo_count = 0
            else:
                self.combo_before_break = 0
                self.combo_count += 1
            self.combo_clock.start()
            self.combo_timer.start()
        elif result == "break":
            self.combo_count = 0
            self.combo_timer.stop()
        elif self.combo:
            self.combo_count += fever_multiplier(self.fever_level)
            if not self.combo_timer.isActive() or self.combo_clock.elapsed() >= 1000*self.combo.visible_duration:
                self.combo_title_clock.start()
            self.combo_clock.start()
            self.combo_timer.start()
        self.update()

    def press_track(self, track):
        self.release_track()
        self.pressed_track = track
        self.press_clock.start()
        self.manual_keys.append((track,self.decoration_clock.elapsed()/1000,None))
        self.update()

    def release_track(self):
        self.press_timer.stop()
        if self.pressed_track is not None:
            self.released_track = self.pressed_track
            self.release_clock.start()
            track,start,_ = self.manual_keys[-1]
            self.manual_keys[-1] = track,start,self.decoration_clock.elapsed()/1000
            if (not self.animate_stage and self.skin and
                    "StageLight" in self.skin.rows.get(self.mode, {})):
                self.decoration_timer.start(16)
        self.pressed_track = None
        self.update()

    @property
    def fever_active(self):
        return self.fever_level > 0

    def set_fever_level(self, level):
        if level == self.fever_level:
            return
        if bool(level) != self.fever_active:
            self.fever_clock.start()
        self.fever_level = level
        self.fever_level_clock.start()
        if self.demo_clock.isValid():
            self.demo_fever_changes.append((self.demo_time(),level))
        if level:
            self.fever_triggered.emit(level)
        self.update()

    def advance_combo(self):
        if self.source and self.combo:
            duration = 1000*self.combo.visible_duration
        else:
            duration = max(OSU_COMBO_PULSE_MS, self.combo_before_break*OSU_COMBO_ROLL_MS)
        if self.combo_clock.elapsed() >= duration:
            self.combo_timer.stop()
        self.update()

    def advance(self):
        self.frame += 1
        if self.frame >= len(self.skin.coolbomb.frames):
            self.player.stop()
            self.frame = -1
        self.update()

    def mousePressEvent(self, event):
        if self.practice_audio is not None:
            self.setFocus(Qt.FocusReason.MouseFocusReason)
            return
        if self.practice is not None:
            self.stop_practice()
        if self.demo_clock.isValid():
            return
        if (event.button() == Qt.MouseButton.RightButton and not self.pending
                and (self.source or (self.skin and (self.skin.combo_digits or "0" in self.skin.judgement_animations)))):
            self.release_track()
            self.play_hit("break")
            return
        if event.button() == Qt.MouseButton.LeftButton and not self.pending:
            if self.source and (notes := self.source.button_notes):
                field = self.source_field(QRectF(self.rect()).adjusted(.6,.6,-.6,-.6))
                scale = field.height()/STAGE_HEIGHT
                local_x = (event.position().x()-field.center().x())/scale
                if self.mode == 8:
                    if event.modifiers() & Qt.KeyboardModifier.ControlModifier:
                        notes = (notes[0],notes[-1])
                    else:
                        notes = notes[1:-1]
                lane = min(notes,key=lambda note:abs(note.tap.nodes[0].x-local_x))
                self.press_track(lane.track)
                modifiers = event.modifiers()
                if modifiers & Qt.KeyboardModifier.ShiftModifier:
                    self.play_hit("max80",-2.5 if local_x < 0 else 2.5)
                else:
                    self.play_hit()
            elif self.skin:
                outer = QRectF(self.rect()).adjusted(.6, .6, -.6, -.6)
                field, scale, edges, _, _ = self.osk_geometry(outer)
                column = bisect_right(edges, (event.position().x() - field.left()) / scale) - 1
                if 0 <= column < self.mode:
                    self.press_track(column)
                    self.play_hit("max80" if event.modifiers() & Qt.KeyboardModifier.ShiftModifier else "max")
                else:
                    self.play()
        super().mousePressEvent(event)

    def mouseReleaseEvent(self, event):
        if self.practice_audio is not None:
            return
        if event.button() == Qt.MouseButton.LeftButton and not self.demo_clock.isValid():
            self.release_track()
        super().mouseReleaseEvent(event)

    def picture(self, image, tint=WHITE):
        if isinstance(image, PackedStageFrame):
            if self.last_packed_picture is None or self.last_packed_picture[0] is not image:
                rgba = image.decode()
                picture = QImage(rgba.tobytes(), rgba.width, rgba.height, rgba.width*4, QImage.Format.Format_RGBA8888)
                self.last_packed_picture = image, picture.copy()
            return self.last_packed_picture[1]
        key = id(image), tint
        if key in self.images:
            original, picture = self.images[key]
            if original() is image:
                self.images.move_to_end(key)
                return picture
            self.image_bytes -= picture.sizeInBytes()
            del self.images[key]
        rgba = image if image.mode == "RGBA" else image.convert("RGBA")
        if tint != WHITE:
            rgba = ImageChops.multiply(rgba, Image.new("RGBA", rgba.size, (*tint, 255)))
        packed = QImage(rgba.tobytes(), rgba.width, rgba.height, rgba.width*4, QImage.Format.Format_RGBA8888)
        picture = packed.convertToFormat(QImage.Format.Format_ARGB32_Premultiplied)
        size = picture.sizeInBytes()
        if size <= IMAGE_CACHE_BYTES:
            while self.image_bytes + size > IMAGE_CACHE_BYTES:
                _, (_, stale) = self.images.popitem(last=False)
                self.image_bytes -= stale.sizeInBytes()
            self.images[key] = ref(image), picture
            self.image_bytes += size
        return picture

    def sprite(self, painter, image, rect, stretch=False, tint=WHITE):
        if image is None:
            return
        picture = self.picture(image,tint)
        if not stretch:
            scale = min(rect.width() / picture.width(), rect.height() / picture.height())
            w, h = picture.width() * scale, picture.height() * scale
            rect = QRectF(rect.center().x() - w / 2, rect.center().y() - h / 2, w, h)
        painter.drawImage(rect, picture)

    def hold(self, painter, tile, x, y, width, length, frame=0, *, width_for_height=None):
        head = tile.frame("head", frame)
        tail = ImageOps.flip(tile.frame("tail", frame))
        if width_for_height is None:
            width_for_height = width
        head_height = width_for_height * head.height / head.width
        tail_height = width_for_height * tail.height / tail.width
        head_y = y + length - head_height
        body_top = y + tail_height / 2
        body_bottom = head_y + head_height / 2
        # The target client places the body underneath the middle of both markers.
        if body_bottom > body_top:
            self.sprite(painter, tile.frame("body", 0), QRectF(x, body_top, width, body_bottom - body_top), stretch=True)
        self.sprite(painter, tail, QRectF(x, y, width, tail_height), stretch=True)
        self.images.pop(id(tail), None)
        self.sprite(painter, head, QRectF(x, head_y, width, head_height), stretch=True)

    def paintEvent(self, _):
        painter = QPainter(self)
        painter.setRenderHints(QPainter.RenderHint.Antialiasing | QPainter.RenderHint.SmoothPixmapTransform)
        outer = QRectF(self.rect()).adjusted(.6, .6, -.6, -.6)
        gradient = QLinearGradient(outer.topLeft(), outer.bottomRight())
        gradient.setColorAt(0, "#182138")
        gradient.setColorAt(.56, "#101724")
        gradient.setColorAt(1, "#111b27")
        painter.setPen(QPen(QColor("#293650"), 1))
        painter.setBrush(gradient)
        painter.drawRoundedRect(outer, 14, 14)
        if self.skin is None:
            painter.setPen(INK)
            painter.drawText(outer, Qt.AlignmentFlag.AlignCenter, self.placeholder)
            return
        if self.source:
            self.paint_source(painter, outer)
        else:
            self.paint_playfield(painter, outer)
        if self.pending:
            message = self.pending_message
            width = painter.fontMetrics().horizontalAdvance(message) + 28
            badge = QRectF(outer.center().x()-width/2, outer.top()+12, width, 28)
            painter.setPen(Qt.PenStyle.NoPen)
            painter.setBrush(QColor("#26222c"))
            painter.drawRoundedRect(badge, 10, 10)
            painter.setPen(INK)
            painter.drawText(badge, Qt.AlignmentFlag.AlignCenter, message)

    def source_field(self, outer):
        scale = min((outer.width()-20)/STAGE_WIDTH, (outer.height()-32)/STAGE_HEIGHT)
        width,height = STAGE_WIDTH*scale,STAGE_HEIGHT*scale
        return QRectF(outer.center().x()-width/2, outer.center().y()-height/2-5, width,height)

    def note_color(self, track):
        if track in SIDE_TRACKS:
            return self.side_note_color
        if track in TRIGGER_TRACKS:
            return self.trigger_note_color
        return None

    def paint_source(self, painter, outer):
        field = self.source_field(outer)
        scale = field.height()/STAGE_HEIGHT
        demo_time = self.demo_time() if self.demo_clock.isValid() else None
        guide_time = demo_time+self.demo_guide_duration if demo_time is not None else 0
        guide_active = self.demo_guide_duration and 0<=guide_time<self.demo_guide_duration
        opening_fade = 0
        if self.demo_opening and guide_time<self.guide_overlap:
            lead = self.guide_overlap-guide_time
            opening = self.source.opening
            if lead > OPENING_FADE_SECONDS:
                self.paint_opening(painter,field,opening.duration+OPENING_FADE_SECONDS-lead)
                return
            opening_fade = lead/OPENING_FADE_SECONDS
        if self.demo_result is not None:
            if self.demo_failure_at is not None:
                self.paint_failure(painter,field,demo_time-self.failure_start)
                return
            age = self.demo_intro_time()
            if age >= 0:
                intro = self.source.clear_intro
                if intro and age < intro.duration:
                    self.paint_clear_intro(painter,field,scale,intro,age)
                else:
                    self.paint_demo_result(painter,field,age-intro.duration if intro else age)
                return
        time = self.decoration_clock.elapsed()/1000
        held_time = self.press_clock.elapsed()/1000 if self.pressed_track is not None else 0
        release_time = self.release_clock.elapsed()/1000 if self.released_track is not None else 0
        fever = (self.fever_active,self.fever_clock.elapsed()/1000) if self.fever_clock.isValid() else None
        level = (self.fever_level,self.fever_level_clock.elapsed()/1000) if self.fever_active else None
        hud_progress = 0
        combo = None
        if self.demo_clock.isValid():
            time = elapsed = max(0,demo_time)
            demo = self.demo_frame(elapsed)
            fever = level = None
            if demo.fever:
                hud_progress = demo.fever.progress
                if demo.fever.age is not None:
                    active = demo.fever.level > 0
                    level = (demo.fever.level,demo.fever.age) if active else None
                    fever = active,demo.fever.gear_age
            if self.demo_result is not None and level:
                fever,level,hud_progress = (False,elapsed-self.demo_end),None,0
            hits,judgement,combo = demo.hits,demo.judgement,demo.combo
            hud_values = None if guide_active or opening_fade else {"score": str(demo.score), "rate": f"{demo.rate:.2f}%"}
            layers = self.source.gear_layers(time,keys=demo.keys,fever=fever,fever_level=level,
                                             judgement=judgement,measure=DEMO_CLOCK.tick_at(elapsed)/DEMO_CLOCK.ticks_per_measure,
                                             side_warnings=side_warnings(self.demo_cues,elapsed,DEMO_CLOCK),side_alarm=self.side_alarm,
                                             side_panel_position=self.side_panel_position,key_beam=self.key_beam,
                                             scroll_speed=self.scroll_speed,hud_values=hud_values,
                                             gear_transparency=self.gear_transparency,key_intervals=self.demo_keys,
                                             health_changes=demo.health_changes,
                                             fog_time=time-self.fog_start if self.fog_enabled else None)
            layers.extend(self.source_note_layers(elapsed))
        else:
            judgement = (self.hit_result,self.hit_clock.elapsed()/1000) if self.hit_clock.isValid() else None
            layers = self.source.gear_layers(time,self.pressed_track,held_time,released=self.released_track,
                                             release_time=release_time,fever=fever,fever_level=level,
                                             judgement=judgement,key_beam=self.key_beam,scroll_speed=self.scroll_speed,
                                             hud_values={"score":"0","rate":"0.00%"},
                                             gear_transparency=self.gear_transparency,key_intervals=self.manual_keys,
                                             health_changes=self.manual_health,
                                             fog_time=time-self.fog_start if self.fog_enabled else None)
            positions = (335,145,210,95,380,290,220,55)
            for index,note in enumerate(self.source.button_notes):
                view = note.hold if index == 1 and note.hold else note.tap
                layers.extend(view.layers(time,origin=(1,0,0,1,0,positions[index]),note_color=self.note_color(note.track)))
            hits = {self.hit_track:judgement} if judgement and self.hit_result != "break" else {}
        for track,(result,age) in hits.items():
            kind = "max" if result in ("max","max100") else "normal"
            if (effect := self.source.effects.get((track,kind))) and (layer := effect.layer(age)):
                layers.append(layer)
        if self.source.fever_hud:
            placement = self.hud_placements["fever"]
            layers.extend(self.source.fever_hud.layers(*(level or (0,0)),progress=hud_progress,
                                                       position=placement.position,display=placement.display))
        if self.source.timing_hud and self.timing_style != "off":
            if self.demo_clock.isValid():
                marks,time = timing_inputs(self.demo_cues,elapsed),elapsed
            else:
                marks = (timing_input(0,self.hit_result,self.hit_offset),) if judgement else ()
                time = judgement[1] if judgement else 0
            height = DEFAULT_TIMING_HEIGHT+self.timing_position*TIMING_POSITION_STEP
            layers.extend(self.source.timing_hud.layers(marks,time,self.timing_style,self.timing_setting,y=height))
        if judgement:
            result,age = judgement
            display_result = "max100" if result == "max" else result
            if visual := self.source.judgements.get(display_result):
                placement = self.hud_placements["judgement"]
                layers.extend(visual.layers(age,position=placement.position,display=placement.display))
        if self.combo and (pose := self.combo_pose(combo)):
            placement = self.hud_placements["combo"]
            layers.extend(self.combo.stage_layers(*pose,position=placement.position,display=placement.display))
        if award := self.current_award():
            layers.extend(award.layers(self.demo_time()-self.demo_end))
        if guide_active:
            layers.extend(self.source.opening.key_guide.layers(self.mode,guide_time))
        painter.save()
        painter.setClipRect(field)
        before_bga = (demo_time is not None and demo_time < DEMO_BGA_START
                      and self.background_level and self.source.background)
        if opening_fade or guide_active or before_bga:
            painter.fillRect(field,Qt.GlobalColor.black)
        elif demo_time is not None:
            fade = max(0,1-(demo_time-self.demo_end)/.9) if self.demo_result else 1
            self.paint_background(painter,field,self.background_at(min(demo_time,self.demo_end)),self.background_level*fade)
        else:
            painter.fillRect(field,QColor("#0c101a"))
        cached_masks = {}
        for layer in sorted(layers,key=lambda item:item.order):
            paint_source_layer(painter,layer,field,field.center(),scale,cached_masks,self.picture)
        if self.pause_at is not None:
            self.paint_pause(painter,field,scale)
        if opening_fade:
            self.paint_opening_fade(painter,field,opening_fade)
        painter.restore()
        painter.setPen(INK)
        painter.drawText(QRectF(outer.left(),outer.bottom()-21,outer.width(),18),
                         Qt.AlignmentFlag.AlignCenter,f"{self.mode}B  ·  DJMAX")

    def paint_background(self, painter, field, frame, brightness):
        painter.fillRect(field,QColor("#0c101a"))
        if frame is None:
            if self.source.opening and (art := self.source.opening.off_background):
                painter.drawImage(field,self.picture(art))
            return
        if frame is not self.background_frame:
            image = frame.convert("RGBA")
            self.background_picture = QImage(image.tobytes(),image.width,image.height,image.width*4,
                                             QImage.Format.Format_RGBA8888).copy()
            self.background_frame = frame
        painter.fillRect(field,Qt.GlobalColor.black)
        painter.drawImage(field,self.background_picture)
        if brightness < 1:
            painter.fillRect(field,QColor(0,0,0,round(255*(1-brightness))))

    def paint_failure(self, painter, field, time):
        if self.failure_video:
            try:
                if frame := self.failure_video.frame(time):
                    self.paint_background(painter,field,frame,1)
                    return
            except (ValueError,IndexError):
                self.close_failure_video()
        painter.fillRect(field,QColor("#0c101a"))
        painter.setPen(INK)
        painter.drawText(field,Qt.AlignmentFlag.AlignCenter,"未能播放本机的失败转场")

    def paint_opening(self, painter, field, time):
        opening = self.source.opening
        self.paint_background(painter,field,self.sample_background(3.4),opening.reveal(time))
        sprites = opening.sprites
        height = max(32,field.height()*.16)
        banner = QRectF(field.left(),field.bottom()-height*1.45,field.width(),height)
        painter.save()
        painter.setClipRect(field)
        painter.fillRect(banner,QColor(13,18,27,198))
        if art := sprites.get("result_slide_bg"):
            scale = field.height()/STAGE_HEIGHT
            plate = QRectF(banner.left()-256*scale,banner.top(),2304*scale,banner.height())
            self.sprite(painter,art,plate,stretch=True,tint=(27,27,27))
        painter.setPen(QColor("#eef4fc"))
        title = banner.adjusted(14,0,-14,-3)
        painter.drawText(title,Qt.AlignmentFlag.AlignLeft|Qt.AlignmentFlag.AlignVCenter,self.source.background.title)
        painter.drawText(title,Qt.AlignmentFlag.AlignRight|Qt.AlignmentFlag.AlignVCenter,"本机 BGA 片段")
        if bar := sprites.get("square_2"):
            elapsed = min(1,time/opening.duration)
            progress = QRectF(field.left(),banner.bottom()-2,field.width()*elapsed,2)
            painter.save()
            painter.setOpacity(.51)
            painter.drawImage(progress,self.picture(bar))
            painter.restore()
            if art := sprites.get("eyecatch_shine_new"):
                shine_width = min(progress.width(),60*field.height()/STAGE_HEIGHT)
                shine = QRectF(progress.right()-shine_width,progress.top(),shine_width,2)
                painter.drawImage(shine,self.picture(art))
        painter.restore()

    def paint_opening_fade(self, painter, field, alpha):
        width,height = round(field.width()),round(field.height())
        card = QImage(width,height,QImage.Format.Format_ARGB32_Premultiplied)
        card.fill(Qt.GlobalColor.transparent)
        compose = QPainter(card)
        compose.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
        self.paint_opening(compose,QRectF(0,0,width,height),self.source.opening.duration)
        compose.end()
        painter.save()
        painter.setOpacity(alpha)
        painter.drawImage(field,card)
        painter.restore()

    def paint_clear_intro(self, painter, field, scale, intro, time):
        title,invert,covers = intro.frame(time)
        title = max(0,min(1,title))
        painter.save()
        painter.setClipRect(field)
        self.paint_result_background(painter,field)
        if title:
            left,right = (1-title,1) if invert else (0,title)
            tilt = .078
            start,end = left*(1+tilt),right*(1+tilt)
            self.paint_intro_slice(painter,field,scale,intro.sprites["stageclear_title"],
                                   start,end,start-tilt,end-tilt)
        cover = intro.sprites["result_001"]
        for (left,right),alpha in reversed(tuple(zip(covers,(1,100/255)))):
            tilt = .135
            if right-left > tilt:
                self.paint_intro_slice(painter,field,scale,cover,left+tilt,right,left,right-tilt,alpha)
        painter.restore()

    def paint_intro_slice(self, painter, field, scale, art, top_left, top_right, bottom_left, bottom_right, alpha=1):
        width,height = art.width*scale,art.height*scale
        x,y = field.center().x()-width/2,field.center().y()-height/2
        clip = QPainterPath(QPointF(x+top_left*width,y))
        clip.lineTo(x+top_right*width,y)
        clip.lineTo(x+bottom_right*width,y+height)
        clip.lineTo(x+bottom_left*width,y+height)
        clip.closeSubpath()
        painter.save()
        painter.setOpacity(alpha)
        painter.setClipPath(clip,Qt.ClipOperation.IntersectClip)
        painter.drawImage(QRectF(x,y,width,height),self.picture(art))
        painter.restore()

    def paint_demo_result(self, painter, field, time):
        result = self.demo_result
        painter.save()
        painter.setClipRect(field)
        self.paint_result_background(painter,field)
        intro = self.source.clear_intro
        has_ring = intro and intro.has_result_ring
        ranks = intro.ranks if intro else None
        native_ring = ranks.ring if ranks and has_ring else None
        display_time = RESULT_REVEAL_SECONDS if self.demo_finished or not has_ring else time
        disc,ring,rate,score = result.result_reveal(display_time,self.demo_continued)
        rank_start = RANK_REVEAL_SECONDS
        if native_ring:
            counts = result.scoring_counts
            disc,yellow,purple,rate_progress = native_ring.reveal(counts,time)
            rate = result.rate*rate_progress
            score = round(result.final_score(self.demo_continued)*native_ring.score_progress(counts,time))
            rank_start = native_ring.rank_start(counts)
        else:
            total = sum(result.scoring_counts) or 1
            perfect,other = result.scoring_counts[:2]
            yellow,purple = ring*perfect/total,ring*other/total
        rows = [("得分",f"{score:,}"),("最高连击",str(result.best_combo)),("断连",str(result.breaks))]
        if not has_ring:
            rows.insert(1,("准确率",f"{rate:.2f}%"))
        if self.demo_continued:
            rows.append(("续玩扣分",f"−{CONTINUE_PENALTY:,}"))
        width = min(340,field.width()*.89)
        left = field.center().x()-width/2
        top = field.center().y()-82
        painter.setPen(ACCENT)
        painter.drawText(QRectF(left,top,width,24),Qt.AlignmentFlag.AlignCenter,"演示结果")
        if has_ring:
            size = min(110,width*.39)
            gauge = QRectF(left,top+32,size,size)
            self.paint_result_ring(painter,gauge,intro.sprites,disc,yellow,purple)
            if ranks:
                age = time-rank_start
                perfect = result.clear_event=="perfect"
                for layer in ranks.layers(result.grade,age,perfect,intro.sprites.get("result_icn_perfect_shadow"),
                                          native_timing=native_ring is not None):
                    paint_source_layer(painter,layer,gauge,gauge.center(),gauge.width()/362,{},self.picture)
            painter.setPen(QColor("#e8f1fd"))
            painter.drawText(QRectF(left,gauge.bottom()+4,size,22),Qt.AlignmentFlag.AlignCenter,f"{rate:.2f}%")
            left += size+16
            width -= size+16
        for index,(label,value) in enumerate(rows,1):
            row = QRectF(left,top+index*29,width,23)
            painter.setPen(INK)
            painter.drawText(row,Qt.AlignmentFlag.AlignLeft|Qt.AlignmentFlag.AlignVCenter,label)
            painter.setPen(QColor("#e8f1fd"))
            painter.drawText(row,Qt.AlignmentFlag.AlignRight|Qt.AlignmentFlag.AlignVCenter,value)
        painter.restore()

    def paint_result_background(self, painter, field):
        if self.result_background is not None and self.background_level:
            self.paint_background(painter,field,self.result_background,self.background_level*.45)
        else:
            painter.fillRect(field,QColor("#0c101a"))

    def paint_result_ring(self, painter, rect, sprites, disc, yellow, purple):
        self.paint_result_sector(painter,rect,sprites["result_ranking_bg"],0,-disc)
        self.paint_result_sector(painter,rect,sprites["result_ranking_circle_yellow"],0,yellow)
        self.paint_result_sector(painter,rect,sprites["result_ranking_circle_purple"],yellow,purple)

    def paint_result_sector(self, painter, rect, image, start, fraction):
        if not fraction:
            return
        sector = QPainterPath(rect.center())
        sector.arcTo(rect,90+360*start,360*fraction)
        sector.closeSubpath()
        painter.save()
        painter.setClipPath(sector,Qt.ClipOperation.IntersectClip)
        painter.drawImage(rect,self.picture(image))
        painter.restore()

    def paint_pause(self, painter, field, scale):
        if not self.resume_clock.isValid():
            painter.fillRect(field,QColor(12,16,26,150))
            painter.setPen(QColor("#edf5ff"))
            painter.drawText(field,Qt.AlignmentFlag.AlignCenter,"已暂停")
            return
        countdown = self.source.countdown
        number,ring,background = countdown.frame(self.resume_clock.elapsed()/1000)
        center = field.center()
        sprites = countdown.sprites
        def bounds(width,height):
            return QRectF(center.x()-width*scale/2,center.y()-height*scale/2,width*scale,height*scale)
        ring_bounds = bounds(*sprites["continue_ring"].size)
        if background > 0:
            painter.save()
            painter.setOpacity(min(1,background))
            self.sprite(painter,sprites["continue_bg"],bounds(*sprites["continue_bg"].size))
            painter.restore()
        if ring > 0:
            painter.save()
            sector = QPainterPath(center)
            sector.arcTo(ring_bounds,90,-360*min(1,ring))
            sector.closeSubpath()
            painter.setClipPath(sector,Qt.ClipOperation.IntersectClip)
            self.sprite(painter,sprites["continue_ring"],ring_bounds)
            painter.restore()
        if number:
            image,size = number
            self.sprite(painter,image,bounds(*size),stretch=True)

    def source_note_layers(self, time):
        scroll_rate = self.scroll_speed*SCROLL_UNITS_PER_SPEED
        tick = DEMO_CLOCK.tick_at(time)
        ticks_per_measure = DEMO_CLOCK.ticks_per_measure
        units_per_tick = scroll_rate/DEMO_CLOCK.initial_rate
        measure_position = tick/ticks_per_measure
        if self.source.measure_line:
            lookahead = (STAGE_HEIGHT/2-NOTE_POOL_Y)/units_per_tick
            measure_now = int(measure_position)
            measure_top = int((tick+lookahead)/ticks_per_measure)
            for measure in range(measure_now,measure_top+1):
                y = NOTE_POOL_Y+(measure*ticks_per_measure-tick)*units_per_tick
                yield from self.source.measure_line.layers(time,origin=(1,0,0,1,0,y))
        notes = {note.track:note for note in self.source.notes}
        for cue in self.demo_cues:
            note = notes[cue.track]
            position = cue.position(time,scroll_rate=scroll_rate,drop_exit=max(0,NOTE_POOL_Y-note.clip_bottom),
                                    clock=DEMO_CLOCK)
            if position is None:
                continue
            head,span = position
            y = NOTE_POOL_Y+head
            if y > STAGE_HEIGHT/2+128:
                continue
            scene = (note.hold if cue.hold else None) or note.tap
            layers = scene.layers(time,origin=(1,0,0,1,0,y),tail_span=span,measure=measure_position,
                                  note_color=self.note_color(note.track))
            if cue.dropped(time):
                yield from (replace(layer,clip_bottom=note.clip_bottom) for layer in layers)
            else:
                yield from layers

    def osk_geometry(self, outer):
        skin, mode = self.skin, self.mode
        row = skin.rows.get(mode, {})
        side_names = (row.get("StageLeft", "mania-stage-left"), row.get("StageRight", "mania-stage-right"))
        side_images = tuple(self.osk_texture(name) for name in side_names)
        foreground = skin.stage_foregrounds.get(mode)
        column_setting = row.get("ColumnWidth")
        column_widths = tuple(map(int, column_setting.split(","))) if column_setting else COLUMN_WIDTHS[mode]
        column_edges = tuple(accumulate(column_widths, initial=0))
        stage_width = column_edges[-1]
        scale = min((outer.width()-20) / OSU_PREVIEW_WIDTH,
                    (outer.height()-53) / LEGACY_STAGE_HEIGHT)
        field = QRectF(0, 0, stage_width * scale, LEGACY_STAGE_HEIGHT * scale)
        field.moveCenter(outer.center())
        return field, scale, column_edges, side_images, foreground

    def osk_texture(self, name):
        if image := self.skin.images.get(f"{name}@2x.png"):
            return image, 2
        return self.skin.images.get(f"{name}.png"), 1

    def osk_animation(self, name):
        if not name:
            return ()
        if name not in self.osk_animations:
            frames = []
            index = 0
            while (frame := self.osk_texture(f"{name}-{index}"))[0] is not None:
                frames.append(frame)
                index += 1
            if not frames and (frame := self.osk_texture(name))[0] is not None:
                frames.append(frame)
            self.osk_animations[name] = tuple(frames)
        return self.osk_animations[name]

    def osk_note_image(self, name, frame):
        frames = self.osk_animation(name)
        return frames[frame % len(frames)][0] if frames else None

    def paint_practice_notes(self, painter, row, field, edges, widths, scale, hit, width_for_height):
        session = self.practice
        time = session.time
        hit_position = (hit-field.top())/scale
        marker_frame = int(time*MANIA_MARKER_FPS/1000)
        painter.save()
        painter.setClipRect(field, Qt.ClipOperation.IntersectClip)
        for state in reversed(session.notes):
            note = state.note
            if state.completion is not None and (state.missed_at is None or note.end is None or time > state.completion+90):
                continue
            x = field.left() + edges[note.lane]*scale
            width = widths[note.lane]*scale
            target = row.get(f"NoteImage{note.lane}")
            head_y = field.top() + session.chart.y_at(note.start, time, hit_position, self.osk_speed)*scale
            if note.end is None:
                if image := self.osk_note_image(target, marker_frame):
                    height = width_for_height * image.height / image.width
                    if field.top() <= head_y <= field.bottom()+height:
                        self.sprite(painter, image, QRectF(x, head_y-height, width, height), stretch=True)
                continue

            head = self.osk_note_image(row.get(f"NoteImage{note.lane}H"), marker_frame)
            tail = self.osk_note_image(row.get(f"NoteImage{note.lane}T"), marker_frame)
            if head is None or tail is None:
                continue
            body_frame = int(max(0, time-state.holding_since)/MANIA_HOLD_BODY_FRAME_MS) if state.holding_since is not None else 0
            body = self.osk_note_image(row.get(f"NoteImage{note.lane}L"), body_frame)
            tail_y = field.top() + session.chart.y_at(note.end, time, hit_position, self.osk_speed)*scale
            natural_head_y = head_y
            if state.pinned and time >= note.start:
                head_y = hit
            head_height = width_for_height * head.height / head.width
            tail_height = width_for_height * tail.height / tail.width
            if head_y < field.top() or tail_y-tail_height > field.bottom():
                continue
            gray = (round(255 - 86 * min(1, (time-state.missed_at)/60)) if state.missed_at is not None else 255)
            tint = (gray,)*3
            body_top = tail_y-tail_height/2
            body_height = natural_head_y-head_height/2-body_top
            mask_bottom = head_y-head_height/2
            if mask_bottom > field.top():
                painter.save()
                painter.setClipRect(QRectF(x, field.top(), width, mask_bottom-field.top()), Qt.ClipOperation.IntersectClip)
                if body is not None and body_height > 0:
                    self.sprite(painter, body, QRectF(x, body_top, width, body_height), stretch=True, tint=tint)
                if tail_y-tail_height <= mask_bottom:
                    painter.translate(0, 2*tail_y-tail_height)
                    painter.scale(1, -1)
                    self.sprite(painter, tail, QRectF(x, tail_y-tail_height, width, tail_height), stretch=True, tint=tint)
                painter.restore()
            self.sprite(painter, head, QRectF(x, head_y-head_height, width, head_height), stretch=True, tint=tint)
        painter.restore()

    def paint_practice_explosions(self, painter, row, left, hit, edges, widths, scale):
        time = self.practice.time
        effects = [(lane, time-when, "LightingN", None) for lane, when in self.practice.explosions.items()
                   if time-when < 200]
        effects += [(lane, time-started, "LightingL", None if released is None else time-released)
                    for lane, (started, released) in self.practice.hold_lights.items()
                    if released is None or time-released < 120]
        painter.save()
        painter.setCompositionMode(QPainter.CompositionMode.CompositionMode_Plus)
        for lane, age, slot, since_release in effects:
            frames = self.osk_animation(row.get(slot))
            if not frames:
                continue
            step = max(1000/60, 170/len(frames))
            if slot == "LightingN":
                index = min(len(frames)-1, int(age/step))
                opacity = min(age/80, (200-age)/120, 1)
            else:
                index = int(age/step) % len(frames)
                opacity = min(age/80, 1)
                if since_release is not None:
                    opacity = min((age-since_release)/80, 1) * (1-since_release/120)
            image, density = frames[index]
            image_scale = widths[lane]*scale / (30*LEGACY_SCALE*density)
            width, height = image.width*image_scale, image.height*image_scale
            x = left+(edges[lane]+widths[lane]/2)*scale
            painter.setOpacity(max(0, opacity))
            self.sprite(painter, image, QRectF(x-width/2, hit-height/2, width, height), stretch=True)
        painter.restore()

    def paint_osu_health(self, painter, screen, field, scale):
        bg, density = self.osk_texture("scorebar-bg")
        fill, fill_density = self.osk_texture("scorebar-colour")
        if bg is None or fill is None:
            return
        health = self.practice.health if self.practice else self.manual_health[-1][1] if self.manual_health else 1
        if hud := self.skin.health_hud:
            width, height = fill.width*scale/fill_density, fill.height*scale/fill_density
            x = screen.center().x()+hud.x*scale
            for row in hud.rows:
                painter.save()
                painter.translate(x, screen.top()+row*scale)
                painter.rotate(-90*hud.direction)
                painter.setClipRect(QRectF(0, 0, width*health, height), Qt.ClipOperation.IntersectClip)
                self.sprite(painter, fill, QRectF(0, 0, width, height), stretch=True)
                painter.restore()
            return
        painter.save()
        texture_scale = scale / LEGACY_SCALE
        if self.skin.stable_health:
            painter.translate(field.right(), field.bottom())
            painter.rotate(-90)
            texture_scale *= STABLE_HEALTH_SCALE
        else:
            painter.translate(screen.left(), screen.top())
        self.sprite(painter, bg, QRectF(0, 0, bg.width*texture_scale/density, bg.height*texture_scale/density),
                    stretch=True)
        rect = QRectF(5*texture_scale, 16*texture_scale, fill.width*texture_scale/fill_density,
                      fill.height*texture_scale/fill_density)
        painter.setClipRect(rect.adjusted(0, 0, -rect.width()*(1-health), 0), Qt.ClipOperation.IntersectClip)
        self.sprite(painter, fill, rect, stretch=True)
        painter.restore()

    def paint_osu_stage_light(self, painter, row, column, field, x, width, scale):
        if self.practice is not None:
            if column in self.practice.pressed:
                strength = 1
            else:
                released = self.practice.released.get(column, float("-inf"))
                strength = max(0, 1-(self.practice.time-released)/OSU_LIGHT_RELEASE_MS)
        elif column == self.pressed_track:
            strength = 1
        elif column == self.released_track:
            strength = max(0, 1 - self.release_clock.elapsed() / OSU_LIGHT_RELEASE_MS)
        else:
            return
        name = row.get("StageLight")
        image = self.skin.images.get(f"{name}.png")
        if image is None or strength == 0:
            return
        tint = tuple(map(int, row[f"ColourLight{column+1}"].split(",")))
        base = field.top() + int(row["LightPosition"]) * scale
        height = image.height * scale / LEGACY_SCALE * strength
        painter.save()
        painter.setClipRect(field)
        painter.setOpacity(tint[3] / 255 * strength)
        self.sprite(painter, image, QRectF(x, base - height, width, height), stretch=True, tint=tint[:3])
        painter.restore()

    def paint_playfield(self, painter, outer):
        skin, mode = self.skin, self.mode
        row = skin.rows.get(mode, {})
        frame = self.decoration_clock.elapsed() * MANIA_MARKER_FPS // 1000
        field, scale, column_edges, side_images, foreground = self.osk_geometry(outer)
        column_widths = tuple(end - start for start, end in zip(column_edges, column_edges[1:]))
        play_width = field.width()
        left, top, right, bottom = field.getCoords()
        configured_width = float(row.get("WidthForNoteHeightScale", 0))
        width_for_height = scale * (configured_width if configured_width > 0 else min(column_widths))
        hit = top + int(row.get("HitPosition", 405))*scale
        screen = QRectF(0, top, scale * OSU_PREVIEW_WIDTH, field.height())
        screen.moveCenter(field.center())
        painter.save()
        painter.setClipRect(screen)
        painter.setPen(Qt.PenStyle.NoPen)
        painter.fillRect(screen, QColor(0, 0, 0))
        for (image, density), edge, is_left in zip(side_images, (left, right), (True, False)):
            if image:
                width = image.width / (LEGACY_SCALE*density) * scale
                self.sprite(painter, image, QRectF(edge-width if is_left else edge, top, width, bottom-top),
                            stretch=True)
        playing = self.frame >= 0 and skin.coolbomb is not None
        painter.save()
        if self.osk_upscroll:
            # Lazer mirrors the note and key layer around its horizontal
            # centre. The stage's side and foreground textures stay upright.
            painter.translate(0, top + bottom)
            painter.scale(1, -1)
        boundary_color = QColor(*map(int, row.get("ColourColumnLine", "255,255,255,255").split(",")))
        boundary_color.setAlphaF(boundary_color.alphaF()**2)
        for index, width in enumerate(column_widths):
            x = left + column_edges[index] * scale
            lane_width = width * scale
            color = QColor(*map(int, row.get(f"Colour{index+1}", "0,0,0,255").split(",")))
            painter.fillRect(QRectF(x, top, lane_width, bottom-top), color)
            boundary = 2 * .74 / LEGACY_SCALE * scale
            painter.fillRect(QRectF(x, top, boundary, hit-top), boundary_color)
            painter.fillRect(QRectF(x+lane_width-boundary, top, boundary, hit-top), boundary_color)
        hint, density = self.osk_texture(row.get("StageHint"))
        if hint is not None:
            height = .9 * 1.6025 / LEGACY_SCALE * hint.height * scale / density
            self.sprite(painter, hint, QRectF(left, hit-height/2, play_width, height), stretch=True)
        if row.get("JudgementLine", "1") == "1":
            height = scale / LEGACY_SCALE
            painter.fillRect(QRectF(left, hit-height/2, play_width, height), QColor(255, 255, 255, 230))
        if self.practice is not None:
            time = self.practice.time
            position = (hit-top)/scale
            for measure in range(0, self.practice.chart.duration, MEASURE_MS):
                y = top + self.practice.chart.y_at(measure, time, position, self.osk_speed)*scale
                if top <= y < hit:
                    painter.fillRect(QRectF(left, y, play_width, scale*.75), QColor(255, 255, 255, 110))
        for index, width in enumerate(column_widths):
            x = left + column_edges[index] * scale
            lane_width = width * scale
            self.paint_osu_stage_light(painter, row, index, field, x, lane_width, scale)
            key = row.get(f"KeyImage{index}")
            pressed = index == self.pressed_track
            if self.practice is not None:
                last_release = self.practice.released.get(index, float("-inf"))
                pressed = index in self.practice.pressed or self.practice.time-last_release < 80
            if pressed:
                key = row.get(f"KeyImage{index}D", key)
            if image := skin.images.get(f"{key}.png"):
                height = image.height * scale / LEGACY_SCALE
                self.sprite(painter, image, QRectF(x, bottom-height, lane_width, height), stretch=True)
            if self.practice is None and mode in skin.notes:
                tile = skin.notes[mode][index]
                y = top + (hit - top) * (.26 + ((index * 3) % 5) * .105)
                if index == 1:
                    caps = width_for_height * (tile.head.height / tile.head.width + tile.tail.height / tile.tail.width)
                    y = max(top + (hit-top)*.28, min(top + (hit-top)*.43, hit - (caps+24)/.89))
                    length = min((hit-y)*.89, max((hit-top)*.34, caps+24))
                    self.hold(painter, tile, x, y, lane_width, length, frame, width_for_height=width_for_height)
                else:
                    tap = tile.frame("tap", frame)
                    height = width_for_height * tap.height / tap.width
                    self.sprite(painter, tap, QRectF(x, y, lane_width, height), stretch=True)
        if self.practice is not None:
            self.paint_practice_notes(painter, row, field, column_edges, column_widths, scale, hit, width_for_height)
        painter.restore()
        if foreground:
            period = stage_frame_count(foreground)
            client_frame = self.decoration_clock.elapsed() * LEGACY_STAGE_FPS // 1000 % period
            index = client_frame * len(foreground.frames) // period
            image = foreground.frames[index]
            width, height = image.width * scale / foreground.pixel_ratio, image.height * scale / foreground.pixel_ratio
            y = top if self.osk_upscroll else bottom-height
            self.sprite(painter, image, QRectF(field.center().x()-width/2, y, width, height), stretch=True)
        image = self.active_osk_judgement()
        if image is not None:
            position = int(row.get("ScorePosition", OSU_JUDGEMENT_POSITION)) * scale
            y = bottom-position if self.osk_upscroll else top+position
            result, elapsed = self.osk_result_time()
            age = elapsed*1000
            if result == "0":
                zoom = 1+.2*(1-min(age/100, 1))**2
            elif age < 40:
                zoom = .8+.2*age/40
            elif age < 80:
                zoom = .85-.15*(age-40)/40
            else:
                zoom = .7-.3*(max(0, age-180)/40)**2
            opacity = 1-(1-age/20)**2 if age < 20 else 1-(max(0, age-180)/40)**2
            width, height = image.width * scale * zoom / LEGACY_SCALE, image.height * scale * zoom / LEGACY_SCALE
            rect = QRectF(0, 0, width, height)
            rect.moveCenter(QPointF(field.center().x(), y))
            painter.save()
            painter.setOpacity(opacity)
            self.sprite(painter, image, rect, stretch=True)
            painter.restore()
        if self.practice is not None:
            self.paint_practice_explosions(painter, row, left, top+bottom-hit if self.osk_upscroll else hit,
                                           column_edges, column_widths, scale)
        elif playing:
            lane = self.hit_track if self.hit_track is not None else mode // 2
            lane_width = column_widths[lane] * scale
            center = left + column_edges[lane] * scale + lane_width/2
            span = lane_width * OSU_LIGHTING_SPAN / (LEGACY_SCALE * 30)
            y = top+bottom-hit if self.osk_upscroll else hit
            age = self.hit_clock.elapsed()
            painter.save()
            painter.setOpacity(max(0, min(age/80, (200-age)/120, 1)))
            painter.setCompositionMode(QPainter.CompositionMode.CompositionMode_Plus)
            self.sprite(painter, skin.coolbomb.frames[self.frame], QRectF(center-span/2, y-span/2, span, span))
            painter.restore()
        self.paint_osu_combo(painter, field)
        self.paint_osu_health(painter, screen, field, scale)
        painter.restore()
        font = QFont(painter.font())
        font.setPointSize(9)
        painter.setFont(font)
        painter.setPen(INK)
        caption = f"{mode}K  ·  osu!mania"
        if self.practice is not None:
            caption = "  ".join(KEY_LABELS[mode])
            if self.practice.last_hit and (offset := self.practice.last_hit.offset) is not None:
                caption += f"   ·   {offset:+.0f} ms"
            if self.practice_silent:
                caption += "   ·   静音"
        painter.drawText(QRectF(screen.left(), outer.bottom()-22, screen.width(), 18),
                         Qt.AlignmentFlag.AlignCenter, caption)

    def osk_result_time(self):
        if self.source or not self.skin:
            return None
        if self.practice is not None:
            if self.practice.last_hit is None:
                return None
            hit = self.practice.last_hit
            elapsed = (self.practice.time-hit.time)/1000
            result = RESULT_ASSETS[hit.result]
        elif self.hit_clock.isValid():
            elapsed = self.hit_clock.elapsed()/1000
            result = OSK_HIT_RESULTS.get(self.hit_result)
        else:
            return None
        return result, elapsed

    def active_osk_judgement(self):
        if not (result_time := self.osk_result_time()):
            return None
        result, elapsed = result_time
        if elapsed >= JUDGEMENT_VISIBLE_SECONDS:
            return None
        if animation := self.skin.judgement_animations.get(result):
            return animation.frames[min(int(elapsed * animation.fps), len(animation.frames)-1)]
        return self.skin.judgements.get(result)

    def combo_pose(self, pose=None):
        if pose is not None:
            return pose if pose[0] else None
        if self.combo_timer.isActive():
            return self.combo_count,self.combo_clock.elapsed()/1000,self.combo_title_clock.elapsed()/1000
        return None

    def paint_osu_combo(self, painter, field):
        current, previous = self.combo_count, self.combo_before_break
        if self.practice is not None:
            current, previous = self.practice.combo, self.practice.combo_before_break
            age = int(self.practice.time-self.practice.combo_at)
        else:
            age = self.combo_clock.elapsed() if self.combo_clock.isValid() else 0
        if not self.skin.combo_digits or not (current or (previous and age < max(OSU_COMBO_PULSE_MS, previous*OSU_COMBO_ROLL_MS))):
            return
        scale = field.height()/480
        position = int(self.skin.rows.get(self.mode, {}).get("ComboPosition", OSU_COMBO_POSITION))
        center_x = field.center().x()
        center_y = field.bottom()-position*scale if self.osk_upscroll else field.top()+position*scale

        def draw_count(count, stretch_x, stretch_y, opacity=1, tint=WHITE):
            if count <= 0:
                return
            images = [self.skin.combo_digits[char] for char in str(count)]
            overlap = self.skin.combo_overlap
            width = sum(image.width for image in images)-overlap*(len(images)-1)
            sx,sy = stretch_x*scale/LEGACY_SCALE,stretch_y*scale/LEGACY_SCALE
            left = center_x-width*sx/2
            painter.setOpacity(opacity)
            for image in images:
                height = image.height*sy
                self.sprite(painter, image, QRectF(left,center_y-height/2,image.width*sx,height),stretch=True,tint=tint)
                left += (image.width-overlap)*sx

        if current:
            pulse = 1-min(1,age/OSU_COMBO_PULSE_MS)
            draw_count(current, 1, 1+.4*pulse*pulse)
        else:
            painter.save()
            painter.setCompositionMode(QPainter.CompositionMode.CompositionMode_Plus)
            pop = min(1,age/200)
            draw_count(previous, 1+3*pop, 1+3*pop, .8*(1-pop), (255,0,0))
            painter.restore()
            draw_count(max(0,previous-age//OSU_COMBO_ROLL_MS), 1, 1,
                       1-.5*min(1,age/OSU_COMBO_PULSE_MS))
        painter.setOpacity(1)
