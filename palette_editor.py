"""Edit note and lane colours for one osu!mania layout at a time."""

from dataclasses import replace

from PySide6.QtCore import Qt
from PySide6.QtGui import QColor
from PySide6.QtWidgets import (QColorDialog, QComboBox, QDialog, QDialogButtonBox, QGridLayout, QHBoxLayout,
                               QLabel, QLayout, QMenu, QPushButton, QVBoxLayout)

from note_design import DEFAULT_TRACK, NOTE_SHAPES, NoteDesign, TrackDesign


def shape_picker(*, inherit=False):
    picker = QComboBox()
    if inherit:
        picker.addItem("默认", None)
    for key, label in NOTE_SHAPES.items():
        picker.addItem(label, key)
    return picker


class ColourButton(QPushButton):
    def __init__(self, title, fallback, *, can_inherit=True):
        super().__init__()
        self.title = title
        self.fallback = fallback
        self.can_inherit = can_inherit
        self.colour = None
        self.clicked.connect(self.choose)
        self.setContextMenuPolicy(Qt.ContextMenuPolicy.CustomContextMenu)
        self.customContextMenuRequested.connect(self.reset_menu)
        self.setToolTip(f"{title}。右键恢复默认。")
        self.setAccessibleName(title)
        self.set_colour(None if can_inherit else fallback)

    def set_colour(self, colour):
        self.colour = colour
        name = QColor(*(colour or self.fallback)).name().upper()
        self.setText("默认" if colour is None else name)
        self.setStyleSheet(f"border-left: 7px solid {name};" if colour is not None else "")

    def choose(self):
        selected = QColorDialog.getColor(QColor(*(self.colour or self.fallback)), self, self.title)
        if selected.isValid():
            self.set_colour(selected.getRgb()[:3])

    def reset_menu(self, position):
        menu = QMenu(self)
        reset = menu.addAction("恢复默认")
        if menu.exec(self.mapToGlobal(position)) == reset:
            self.set_colour(None if self.can_inherit else self.fallback)


class PaletteEditor(QDialog):
    def __init__(self, design, mode, is_custom, parent=None):
        super().__init__(parent)
        self.setWindowTitle("音符与轨道配色")
        self.design = design
        self.layouts = dict(design.tracks)
        self.mode = mode
        self.use_custom = is_custom

        layout = QVBoxLayout(self)
        layout.setSizeConstraint(QLayout.SizeConstraint.SetMinimumSize)
        top = QHBoxLayout()
        top.addWidget(QLabel("编辑键数"))
        self.mode_picker = QComboBox()
        for keys in range(1, 11):
            self.mode_picker.addItem(f"{keys}K", keys)
        self.mode_picker.setCurrentIndex(self.mode_picker.findData(mode))
        top.addWidget(self.mode_picker)
        top.addStretch()
        layout.addLayout(top)

        defaults = NoteDesign()
        layout.addWidget(QLabel("自定义音符默认设置"))
        palette = QGridLayout()
        self.default_shape = shape_picker()
        self.default_shape.setCurrentIndex(self.default_shape.findData(design.shape))
        self.ball = ColourButton("球的默认颜色", defaults.ball_colour, can_inherit=False)
        self.brick = ColourButton("砖的默认颜色", defaults.brick_colour, can_inherit=False)
        self.ball.set_colour(design.ball_colour)
        self.brick.set_colour(design.brick_colour)
        for index, (title, widget) in enumerate((("形状", self.default_shape), ("球", self.ball), ("砖", self.brick))):
            palette.addWidget(QLabel(title), 0, index)
            palette.addWidget(widget, 1, index)
        layout.addLayout(palette)

        guide = QLabel("形状用于自定义音符。逐列音符色也可给原皮肤染色。")
        guide.setWordWrap(True)
        layout.addWidget(guide)
        grid = QGridLayout()
        for column, title in enumerate(("轨道", "形状", "音符色", "轨道底色")):
            grid.addWidget(QLabel(title), 0, column)
        self.rows = []
        for index in range(1, 11):
            number = QLabel(str(index))
            shape = shape_picker(inherit=True)
            shape.setAccessibleName(f"第 {index} 列形状")
            note = ColourButton(f"第 {index} 列音符色", design.default_colour(design.shape))
            track = ColourButton(f"第 {index} 列轨道底色", (25, 27, 35))
            widgets = (number, shape, note, track)
            for column, widget in enumerate(widgets):
                grid.addWidget(widget, index, column)
            self.rows.append(widgets)
        layout.addLayout(grid)

        buttons = QDialogButtonBox(QDialogButtonBox.StandardButton.Ok | QDialogButtonBox.StandardButton.Cancel)
        buttons.button(QDialogButtonBox.StandardButton.Ok).setText("应用")
        buttons.button(QDialogButtonBox.StandardButton.Cancel).setText("取消")
        reset = buttons.addButton("清除逐列设置", QDialogButtonBox.ButtonRole.ResetRole)
        reset.clicked.connect(self.reset_mode)
        if not is_custom:
            custom = buttons.addButton("应用并选用自定义音符", QDialogButtonBox.ButtonRole.ActionRole)
            custom.clicked.connect(self.accept_custom)
        buttons.accepted.connect(self.accept)
        buttons.rejected.connect(self.reject)
        layout.addWidget(buttons)
        self.mode_picker.currentIndexChanged.connect(self.change_mode)
        self.show_mode()

    def store_mode(self):
        tracks = tuple(TrackDesign(shape.currentData(), note.colour, track.colour)
                       for _, shape, note, track in self.rows[:self.mode])
        if any(row != DEFAULT_TRACK for row in tracks):
            self.layouts[self.mode] = tracks
        else:
            self.layouts.pop(self.mode, None)

    def show_mode(self):
        tracks = self.layouts.get(self.mode, (DEFAULT_TRACK,)*self.mode)
        for index, widgets in enumerate(self.rows):
            for widget in widgets:
                widget.setVisible(index < self.mode)
            if index < self.mode:
                _, shape, note, track = widgets
                design = tracks[index]
                shape.setCurrentIndex(shape.findData(design.shape))
                note.set_colour(design.note_colour)
                track.set_colour(design.track_colour)
        layout = self.layout()
        layout.activate()
        size = layout.sizeHint()
        self.resize(max(480, size.width()), size.height())

    def change_mode(self):
        self.store_mode()
        self.mode = self.mode_picker.currentData()
        self.show_mode()

    def reset_mode(self):
        self.layouts.pop(self.mode, None)
        self.show_mode()

    def accept_custom(self):
        self.use_custom = True
        self.accept()

    def accept(self):
        self.store_mode()
        self.design = replace(self.design, shape=self.default_shape.currentData(),
                              ball_colour=self.ball.colour, brick_colour=self.brick.colour, tracks=self.layouts)
        super().accept()
