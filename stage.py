"""Paint an interactive approximation of the selected mania skin."""

from PySide6.QtCore import QElapsedTimer, QPointF, QRectF, Qt, QTimer
from PySide6.QtGui import QColor, QFont, QImage, QLinearGradient, QPainter, QPen
from PySide6.QtWidgets import QSizePolicy, QWidget
from PIL import ImageOps

from converter import COLUMN_WIDTHS

INK = QColor("#93a1bb")
ACCENT = QColor("#7eedcc")


class PreviewStage(QWidget):
    def __init__(self):
        super().__init__()
        self.setMinimumSize(320, 350)
        self.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Expanding)
        self.skin = None
        self.mode = 4
        self.frame = -1
        self.pending = False
        self.placeholder = "正在寻找 DJMAX 安装"
        self.images = {}
        self.player = QTimer(self)
        self.player.timeout.connect(self.advance)
        self.decoration_clock = QElapsedTimer()
        self.decoration_timer = QTimer(self)
        self.decoration_timer.setInterval(50)
        self.decoration_timer.timeout.connect(self.update)

    def set_skin(self, skin, mode):
        self.player.stop()
        self.decoration_timer.stop()
        self.skin = skin
        self.mode = mode
        self.frame = -1
        self.images.clear()
        if skin and skin.decorations:
            self.decoration_clock.start()
            if any(len(item.frames) > 1 for item in skin.decorations.values()):
                self.decoration_timer.start()
        self.update()

    def play(self):
        if self.skin is None or self.skin.coolbomb is None:
            return
        self.frame = 0
        self.player.start(max(16, round(1000 / max(1, self.skin.coolbomb.fps))))
        self.update()

    def advance(self):
        self.frame += 1
        if self.frame >= len(self.skin.coolbomb.frames):
            self.player.stop()
            self.frame = -1
        self.update()

    def mousePressEvent(self, event):
        if event.button() == Qt.MouseButton.LeftButton and not self.pending:
            self.play()
        super().mousePressEvent(event)

    def sprite(self, painter, image, rect, stretch=False):
        if image is None:
            return
        if id(image) not in self.images:
            rgba = image.convert("RGBA")
            packed = QImage(rgba.tobytes(), rgba.width, rgba.height, rgba.width * 4,
                            QImage.Format.Format_RGBA8888)
            self.images[id(image)] = packed.copy()
        picture = self.images[id(image)]
        if not stretch:
            scale = min(rect.width() / picture.width(), rect.height() / picture.height())
            w, h = picture.width() * scale, picture.height() * scale
            rect = QRectF(rect.center().x() - w / 2, rect.center().y() - h / 2, w, h)
        painter.drawImage(rect, picture)

    def hold(self, painter, tile, x, y, width, length):
        tail = ImageOps.flip(tile.tail)
        head_height = width * tile.head.height / tile.head.width
        tail_height = width * tail.height / tail.width
        if tile.head.height >= .7 * tile.head.width and tail.height >= .7 * tail.width:
            body_top = y + min(tail_height/2, length/3)
            body_length = length - (body_top-y) - min(head_height/2, length/3)
        else:
            body_top, body_length = y, length
        self.sprite(painter, tile.body, QRectF(x, body_top, width, body_length), stretch=True)
        self.sprite(painter, tail, QRectF(x, y, width, tail_height), stretch=True)
        self.images.pop(id(tail), None)
        self.sprite(painter, tile.head, QRectF(x, y + length - head_height, width, head_height), stretch=True)

    def decoration(self, slot):
        effect = self.skin.decorations.get(slot)
        if effect:
            index = int(self.decoration_clock.elapsed()*effect.fps / 1000) % len(effect.frames)
            return effect.frames[index]
        return None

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
        self.paint_playfield(painter, outer)
        if self.pending:
            painter.setPen(Qt.PenStyle.NoPen)
            painter.setBrush(QColor(10, 15, 23, 120))
            painter.drawRoundedRect(outer, 14, 14)

    def paint_playfield(self, painter, outer):
        skin, mode = self.skin, self.mode
        gear = skin.gear
        lane_width = min(66, (outer.width() - 52) / mode)
        play_width = lane_width * mode
        left = (outer.width() - play_width) / 2
        top, bottom = 35, outer.bottom() - 26
        hit = top + (bottom - top) * .82
        footer = self.decoration("bottom")
        if footer:
            prefix = skin.rows.get(mode, {}).get("StageBottom")
            exported = skin.images.get(f"{prefix}.png") or skin.images.get(f"{prefix}-0.png")
            fraction = exported.width / (COLUMN_WIDTHS[mode] * mode) if exported else 1
            width = play_width * fraction
            height = width * footer.height / footer.width
            footer_rect = QRectF(left + (play_width-width)/2, bottom-height, width, height)
            hit = min(hit, footer_rect.top() - 42)
        field = QRectF(left, top, play_width, bottom - top)
        painter.setPen(Qt.PenStyle.NoPen)
        painter.setBrush(QColor(7, 10, 19, 108))
        painter.drawRoundedRect(field.adjusted(-10, -8, 10, 8), 13, 13)
        right = left + play_width
        for slot, edge, available in (("left", left, left), ("right", right, outer.width()-right)):
            image = self.decoration(slot)
            if image:
                width = min(max(1, available-9), (bottom-top)*image.width/image.height)
                self.sprite(painter, image, QRectF(edge-width if slot == "left" else edge, top, width, bottom-top),
                            stretch=True)
        color = tuple(max(channel, floor) for channel, floor in zip(gear.color, (13, 18, 28))) if gear else (18, 23, 36)
        playing = self.frame >= 0 and skin.coolbomb is not None
        for index in range(mode):
            x = left + lane_width * index
            painter.fillRect(QRectF(x, top, lane_width, bottom - top),
                             QColor(*(min(255, n + 4 * (index % 2)) for n in color)))
            painter.setPen(QPen(QColor("#343e56"), 1))
            painter.drawLine(QPointF(x, top), QPointF(x, bottom))
            if mode in skin.notes:
                tile = skin.notes[mode][index]
                y = top + (hit - top) * (.26 + ((index * 3) % 5) * .105)
                # Use the same width transform for taps, hold markers and body.
                width = lane_width - 8
                if index == 1:
                    caps = width * (tile.head.height / tile.head.width + tile.tail.height / tile.tail.width)
                    y = max(top + (hit-top)*.28, min(top + (hit-top)*.43, hit - (caps+24)/.89))
                    length = min((hit-y)*.89, max((hit-top)*.34, caps+24))
                    self.hold(painter, tile, x+4, y, width, length)
                else:
                    height = width * tile.tap.height / tile.tap.width
                    self.sprite(painter, tile.tap, QRectF(x+4, y, width, height), stretch=True)
            painter.setBrush(QColor("#192439"))
            painter.setPen(QPen(QColor("#304463"), 1))
            painter.drawRoundedRect(QRectF(x+4, hit+10, lane_width-8, 30), 5, 5)
            if gear and mode in gear.keys:
                idle, pressed = gear.keys[mode][index]
                image = pressed if playing and index == mode//2 and pressed else idle
                self.sprite(painter, image, QRectF(x+5, hit+12, lane_width-10, 26))
        painter.setPen(QPen(QColor("#343e56"), 1))
        painter.drawLine(field.topRight(), field.bottomRight())
        painter.setPen(QPen(QColor(126, 239, 203, 45), 6))
        painter.drawLine(QPointF(left, hit), QPointF(left+play_width, hit))
        painter.setPen(QPen(ACCENT, 1.5))
        painter.drawLine(QPointF(left, hit), QPointF(left+play_width, hit))
        if gear and gear.line is not None:
            self.sprite(painter, gear.line, QRectF(left, hit-8, play_width, 16))
        if footer:
            self.sprite(painter, footer, footer_rect)
        if skin.judgements:
            image = skin.judgements.get("300g", next(iter(skin.judgements.values())))
            self.sprite(painter, image, QRectF(left, top+20, play_width, 47))
        if playing:
            center = left + (mode // 2 + .5) * lane_width
            span = lane_width * 2.25
            self.sprite(painter, skin.coolbomb.frames[self.frame], QRectF(center-span/2, hit-span/2, span, span))
        font = QFont(painter.font())
        font.setPointSize(9)
        painter.setFont(font)
        painter.setPen(INK)
        painter.drawText(QRectF(left, outer.bottom()-22, play_width, 18),
                         Qt.AlignmentFlag.AlignCenter, f"{mode}K  ·  osu!mania")
