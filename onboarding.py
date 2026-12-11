"""Anchored first-run guide for the workbench."""

from dataclasses import dataclass

from PySide6.QtCore import QEvent, QPoint, QRect, Qt, Signal
from PySide6.QtGui import QColor, QKeySequence, QPainter, QPen, QRegion, QShortcut
from PySide6.QtWidgets import QFrame, QHBoxLayout, QLabel, QPushButton, QVBoxLayout, QWidget


@dataclass(frozen=True)
class GuideStep:
    title: str
    description: str
    targets: tuple[QWidget, ...]


class Onboarding(QWidget):
    finished = Signal()

    def __init__(self, host, steps):
        super().__init__(host)
        self.steps = steps
        self.index = 0
        self.target_rect = QRect()
        self.setAttribute(Qt.WidgetAttribute.WA_NoSystemBackground)
        self.setAccessibleName("使用引导")

        self.card = QFrame(self)
        self.card.setObjectName("guideCard")
        layout = QVBoxLayout(self.card)
        layout.setContentsMargins(18, 15, 18, 14)
        layout.setSpacing(10)
        self.progress = QLabel()
        self.progress.setObjectName("caption")
        self.title = QLabel()
        self.title.setObjectName("section")
        self.description = QLabel()
        self.description.setWordWrap(True)
        self.description.setTextFormat(Qt.TextFormat.PlainText)
        layout.addWidget(self.progress)
        layout.addWidget(self.title)
        layout.addWidget(self.description)

        self.skip = QPushButton("跳过")
        self.back = QPushButton("上一步")
        self.forward = QPushButton("下一步")
        self.skip.setObjectName("textButton")
        self.forward.setObjectName("guideNext")
        self.skip.clicked.connect(self.finish)
        self.back.clicked.connect(self.previous)
        self.forward.clicked.connect(self.advance)
        buttons = QHBoxLayout()
        buttons.addWidget(self.skip)
        buttons.addStretch()
        buttons.addWidget(self.back)
        buttons.addWidget(self.forward)
        layout.addLayout(buttons)

        self.escape = QShortcut(QKeySequence(Qt.Key.Key_Escape), self)
        self.escape.activated.connect(self.finish)
        host.installEventFilter(self)
        for step in steps:
            for target in step.targets:
                target.installEventFilter(self)
        self.hide()

    def start(self):
        self.setGeometry(self.parentWidget().rect())
        self.show_step(0)
        self.raise_()
        self.show()
        self.forward.setFocus(Qt.FocusReason.OtherFocusReason)

    def finish(self):
        self.hide()
        self.finished.emit()

    def previous(self):
        self.show_step(max(0, self.index - 1))

    def advance(self):
        if self.index + 1 == len(self.steps):
            self.finish()
        else:
            self.show_step(self.index + 1)

    def show_step(self, index):
        self.index = index
        step = self.steps[index]
        self.progress.setText(f"{index + 1} / {len(self.steps)}")
        self.title.setText(step.title)
        self.description.setText(step.description)
        self.back.setEnabled(index > 0)
        self.forward.setText("完成" if index + 1 == len(self.steps) else "下一步")
        self.forward.setAccessibleDescription(f"{step.title}。{step.description}")
        self.position_card()
        if not self.back.isEnabled() and self.back.hasFocus():
            self.forward.setFocus(Qt.FocusReason.OtherFocusReason)

    def focusNextPrevChild(self, forward):
        buttons = [button for button in (self.skip, self.back, self.forward) if button.isEnabled()]
        current = self.focusWidget()
        index = buttons.index(current) if current in buttons else -1
        buttons[(index + (1 if forward else -1)) % len(buttons)].setFocus(Qt.FocusReason.TabFocusReason)
        return True

    def position_card(self):
        host = self.parentWidget()
        target = QRect()
        for widget in self.steps[self.index].targets:
            if widget.isVisibleTo(host):
                target |= QRect(widget.mapTo(host, QPoint()), widget.size())
        self.target_rect = target.intersected(self.rect())
        limit = self.rect().adjusted(16, 16, -16, -16)
        width = min(365, limit.width())
        self.card.setFixedWidth(width)
        height = max(self.card.sizeHint().height(), self.card.layout().totalHeightForWidth(width))
        gap = 18
        bounds = self.target_rect
        candidates = (
            (bounds.right() + gap, bounds.center().y() - height // 2),
            (bounds.left() - gap - width, bounds.center().y() - height // 2),
            (bounds.center().x() - width // 2, bounds.bottom() + gap),
            (bounds.center().x() - width // 2, bounds.top() - gap - height),
        )
        for x, y in candidates:
            x = max(limit.left(), min(x, limit.right() - width + 1))
            y = max(limit.top(), min(y, limit.bottom() - height + 1))
            placement = QRect(x, y, width, height)
            if not placement.intersects(bounds.adjusted(-5, -5, 5, 5)):
                break
        self.card.setGeometry(placement)
        # Leave the highlighted widgets clickable while covering the rest of the workbench.
        self.setMask((QRegion(self.rect()) - QRegion(self.target_rect)) | QRegion(placement))
        self.update()

    def eventFilter(self, watched, event):
        if self.isVisible() and event.type() in (QEvent.Type.Resize, QEvent.Type.Move, QEvent.Type.Show, QEvent.Type.Hide):
            if watched is self.parentWidget():
                self.setGeometry(watched.rect())
            self.position_card()
        return super().eventFilter(watched, event)

    def paintEvent(self, event):
        painter = QPainter(self)
        painter.fillRect(self.rect(), QColor(0, 0, 0, 150))
        if not self.target_rect.isEmpty():
            painter.setRenderHint(QPainter.RenderHint.Antialiasing)
            painter.setPen(QPen(QColor("#d4bbff"), 2))
            painter.drawRoundedRect(self.target_rect.adjusted(-3, -3, 3, 3), 10, 10)
