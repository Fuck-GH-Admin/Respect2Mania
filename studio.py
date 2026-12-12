"""Cross-platform skin library, live preview, and export window."""

from concurrent.futures import ThreadPoolExecutor
from dataclasses import replace
from pathlib import Path
from queue import Empty, SimpleQueue

from miniaudio import MiniaudioError
from PySide6.QtCore import QEvent, QRectF, QSettings, QSignalBlocker, QSize, QStandardPaths, Qt, QTimer
from PySide6.QtGui import QColor, QFont, QIcon, QKeySequence, QPixmap, QShortcut
from PySide6.QtWidgets import (
    QAbstractItemView, QApplication, QButtonGroup, QCheckBox, QColorDialog, QComboBox, QDialog, QDoubleSpinBox,
    QFileDialog, QFrame, QGridLayout, QHBoxLayout, QLabel,
    QLineEdit, QListWidget, QListWidgetItem, QMainWindow, QMessageBox, QPushButton, QSizePolicy,
    QSpinBox, QStyle, QStyledItemDelegate, QStyleOptionViewItem, QVBoxLayout, QWidget,
)

from catalog import Asset, CATEGORIES, CUSTOM_NOTE, automatic_skin_name, component_name, skin_filename
from combo import COMBO_POSITION_RANGE
from converter import DECORATION_SLOTS, DEFAULTS, FOLLOW_GEAR, MODES, SOURCE_MODES, Converter, Skin, write_skin
from fever import FEVER_POSITION_RANGE
from mania_preview import SPEED_RANGE, SPEED_STEP, TITLE as PRACTICE_TITLE, practice_chart, scroll_time, write_practice_chart
from note_design import NOTE_SCALE_RANGE, NoteDesign
from onboarding import GuideStep, Onboarding
from palette_editor import PaletteEditor
from project import ISSUES_URL, REPOSITORY_URL, VERSION
from sounds import SOUND_CATEGORIES, SoundPlayer, load_sounds
from source_preview import JUDGEMENT_POSITION_RANGE, SIDE_NOTE_GREEN, WHITE, SourcePresentation
from stage import HudPlacement, PreviewStage
from steam import manual_installation, steam_installation
from thumbnails import THUMBNAIL_CATEGORIES, THUMBNAIL_SIZE, Thumbnail, ThumbnailReader, custom_note_thumbnail
from timing import TIMING_POSITION_RANGE

NONE = "未选择"
MUTE = "静音"
STUDIO_CATEGORIES = {**CATEGORIES, **SOUND_CATEGORIES}
SOUND_EVENTS = {"fever_start": "Fever 启动", "maxcombo": "MAX COMBO", "perfect": "PERFECT PLAY"}
NOTE_SHAPE_ROLE = Qt.ItemDataRole.UserRole + 1
SKIN_NAME_ROLE = Qt.ItemDataRole.UserRole + 2
HUD_CONTROLS = {
    "combo": ("连击", COMBO_POSITION_RANGE),
    "judgement": ("判定", JUDGEMENT_POSITION_RANGE),
    "fever": ("Fever", FEVER_POSITION_RANGE),
}

STYLE = """
QMainWindow, QDialog { background: #141218; }
QWidget { color: #e8e0e9; font-size: 13px; }
QLabel#title { font-size: 29px; font-weight: 700; color: #f1eaf2; }
QLabel#subtle { color: #cfc3d4; }
QLabel#section { font-size: 16px; font-weight: 650; color: #eee5f0; }
QLabel#caption { color: #cbbdd1; font-size: 12px; }
QLabel#chosen { color: #f0dbff; font-weight: 600; }
QLabel#sourcePath { color: #cfc3d4; font-size: 12px; }
QLabel#sourceState { color: #d4bbff; font-weight: 650; }
QLabel#sourceState[connected=false] { color: #ffc797; }
QFrame#card { background: #211e26; border: 1px solid #403847; border-radius: 20px; }
QFrame#connection { background: #26222c; border: 1px solid #473c53; border-radius: 16px; }
QFrame#line { background: #403847; min-height: 1px; max-height: 1px; }
QPushButton {
    background: #312a3b; color: #efe3f8; border: 1px solid #54485e;
    padding: 7px 13px; border-radius: 16px; font-weight: 600; min-height: 16px;
}
QPushButton:hover { background: #433751; border-color: #88769a; }
QPushButton:focus { border-color: #d4bbff; }
QPushButton:disabled { background: #27232d; border-color: #28364b; color: #aaa0af; }
QPushButton#compact { border-radius: 10px; padding: 5px 8px; font-size: 12px; }
QPushButton:checked { color: #f0dcff; background: #4e3b67; border-color: #9674c2; }
QPushButton#export {
    background: #d4bbff; color: #38205b; border: 1px solid #d4bbff;
    font-size: 14px; padding: 11px 12px;
}
QPushButton#export:hover { background: #e7d0ff; }
QPushButton#export:disabled { background: #392d48; color: #b8a9c4; border-color: #38585f; }
QLineEdit {
    background: #1a171f; color: #f0e5f4; border: 1px solid #5a4e64;
    border-radius: 7px; padding: 9px; selection-background-color: #634b7c;
}
QLineEdit:focus { border-color: #d4bbff; }
QComboBox, QAbstractSpinBox {
    background: #1a171f; border: 1px solid #5a4e64; border-radius: 7px; padding: 5px 8px;
    min-height: 18px;
}
QFrame[compactControls=true] QComboBox, QFrame[compactControls=true] QAbstractSpinBox { padding: 3px 8px; }
QComboBox#hudOption, QAbstractSpinBox#hudOption { padding: 3px 5px; }
QComboBox:hover, QComboBox:focus, QAbstractSpinBox:focus { border-color: #d4bbff; }
QComboBox QAbstractItemView { background: #211e26; color: #f0e5f4; selection-background-color: #4e3b67; }
QListWidget { background: #1a171f; border: 1px solid #4c3f57; border-radius: 8px; outline: 0; padding: 3px; }
QListWidget::item { padding: 8px 11px; border: 1px solid transparent; border-radius: 6px; }
QListWidget::item:hover { background: #30273c; }
QListWidget::item:selected { background: #4e3b67; border-color: #447c75; color: #f1e1ff; }
QScrollBar:vertical { background: transparent; width: 9px; margin: 3px 2px 3px 0; }
QScrollBar::handle:vertical { background: #665471; min-height: 24px; border-radius: 3px; }
QScrollBar::add-line, QScrollBar::sub-line { height: 0; }
QScrollBar::add-page, QScrollBar::sub-page { background: transparent; }

QPushButton#textButton { background: transparent; color: #d4bbff; border-color: transparent; }
QPushButton#textButton:hover { background: #342b40; }
QPushButton#textButton:focus { border-color: #d4bbff; }
QFrame#guideCard { background: #302937; border: 1px solid #74657d; border-radius: 20px; }
QPushButton#guideNext { background: #d4bbff; color: #38205b; border-color: #d4bbff; }
QPushButton#guideNext:hover { background: #e7d0ff; }
QPushButton#guideNext:focus { border-color: #fff1ff; }
"""


def label(text, role=""):
    widget = QLabel(text)
    widget.setObjectName(role)
    widget.setTextFormat(Qt.TextFormat.PlainText)
    return widget


def line():
    widget = QFrame()
    widget.setObjectName("line")
    return widget


def display_name(category, name):
    if category in SOUND_CATEGORIES:
        if name is None:
            return MUTE
        return "默认" if name == "default" else name
    if name is None:
        return NONE
    return component_name(category, name)


class SkinListDelegate(QStyledItemDelegate):
    def paint(self, painter, option, index):
        shape = index.data(NOTE_SHAPE_ROLE)
        if not shape:
            super().paint(painter, option, index)
            return
        fitted = QStyleOptionViewItem(option)
        self.initStyleOption(fitted, index)
        style = option.widget.style() if option.widget else QApplication.style()
        text_rect = style.subElementRect(QStyle.SubElement.SE_ItemViewItemText, fitted, option.widget)
        badge_width = fitted.fontMetrics.horizontalAdvance(shape) + 10
        fitted.text = fitted.fontMetrics.elidedText(index.data(SKIN_NAME_ROLE), Qt.TextElideMode.ElideRight,
                                                   max(0, text_rect.width()-badge_width-10))
        style.drawControl(QStyle.ControlElement.CE_ItemViewItem, fitted, painter, option.widget)
        badge = QRectF(text_rect.right()-badge_width-3, option.rect.center().y()-10, badge_width, 20)
        painter.save()
        painter.setFont(fitted.font)
        painter.setPen(Qt.PenStyle.NoPen)
        painter.setBrush(QColor("#284751" if shape == "球" else "#2b3a56"))
        painter.drawRoundedRect(badge, 5, 5)
        painter.setPen(QColor("#a7f0dc" if shape == "球" else "#cbd9fa"))
        painter.drawText(badge, Qt.AlignmentFlag.AlignCenter, shape)
        painter.restore()


class Studio(QMainWindow):
    def __init__(self, path=None):
        super().__init__()
        self.setWindowTitle("DJMAX 皮肤工作台")
        self.resize(1312, 760)
        self.setMinimumSize(1020, 660)
        self.worker = ThreadPoolExecutor(max_workers=1)
        self.thumbnail_worker = ThreadPoolExecutor(max_workers=1)
        self.thumbnail_reader = None
        self.thumbnail_job = None
        self.thumbnails = {}
        self.thumbnail_rows = {}
        self.thumbnail_timer = QTimer(self)
        self.thumbnail_timer.setInterval(40)
        self.thumbnail_timer.timeout.connect(self.poll_thumbnails)
        self.messages = SimpleQueue()
        self.job = None
        self.job_kind = None
        self.converter = None
        self.installation = None
        self.selection = {}
        self.library_catalog = {}
        self.sound_player = SoundPlayer()
        self.clear_sample_index = 0
        self.bga_last_level = 2
        self.category = "note"
        self.skin = self.combo = self.source_scene = None
        self.skin_options = None
        self.preview_pending = False
        self.demo_resources_requested = False

        self.scheduled = QTimer(self)
        self.scheduled.setSingleShot(True)
        self.scheduled.timeout.connect(self.begin_preview)
        self.poller = QTimer(self)
        self.poller.setInterval(55)
        self.poller.timeout.connect(self.poll)
        self.stage = PreviewStage()
        self.stage.setFocusPolicy(Qt.FocusPolicy.StrongFocus)
        self.settings = QSettings("Respect2Mania", "Respect2Mania")
        self.note_design = NoteDesign.from_settings(self.settings.value("noteDesign", ""))
        self.make_window()
        self.update_controls()
        QTimer.singleShot(0, lambda: self.locate(path))
        QTimer.singleShot(0, self.show_first_run_guide)

    def make_window(self):
        main = QWidget()
        self.setCentralWidget(main)
        layout = QVBoxLayout(main)
        layout.setContentsMargins(22, 20, 22, 16)
        layout.setSpacing(14)

        top = QHBoxLayout()
        heading = QVBoxLayout()
        heading.setSpacing(1)
        heading.addWidget(label("DJMAX 皮肤工作台", "title"))
        heading.addWidget(label("预览本地皮肤，导出 osu!mania", "subtle"))
        top.addLayout(heading)
        top.addStretch()
        self.guide_button = QPushButton("使用引导")
        self.guide_button.setObjectName("textButton")
        self.guide_button.clicked.connect(self.open_guide)
        self.scan = QPushButton("自动定位")
        self.scan.clicked.connect(lambda: self.locate())
        self.browse = QPushButton("选择目录…")
        self.browse.clicked.connect(self.pick_directory)
        top.addWidget(self.guide_button)
        top.addWidget(self.scan)
        top.addWidget(self.browse)
        layout.addLayout(top)

        connection = QFrame()
        connection.setObjectName("connection")
        source = QHBoxLayout(connection)
        source.setContentsMargins(13, 9, 13, 9)
        source.setSpacing(14)
        self.source = label("正在查找 Steam 安装", "sourceState")
        self.source.setProperty("connected", False)
        self.install_path = label("", "sourcePath")
        self.install_path.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Preferred)
        self.install_path.setTextInteractionFlags(Qt.TextInteractionFlag.TextSelectableByMouse)
        source.addWidget(self.source)
        source.addWidget(self.install_path, 1)
        layout.addWidget(connection)

        workspace = QHBoxLayout()
        workspace.setSpacing(13)
        self.library_panel = self.make_library()
        right = self.make_export()
        workspace.addWidget(self.library_panel)
        workspace.addWidget(self.make_preview(), 1)
        workspace.addWidget(right)
        layout.addLayout(workspace, 1)
        self.status = label("正在读取 Steam 配置…", "caption")
        self.status.setWordWrap(True)
        footer = QHBoxLayout()
        footer.setSpacing(12)
        footer.addWidget(self.status, 1)
        version = label(f"Respect2Mania v{VERSION}", "caption")
        version.setTextInteractionFlags(Qt.TextInteractionFlag.TextSelectableByMouse)
        footer.addWidget(version)
        links = QLabel(
            f'<a style="color:#d4bbff" href="{REPOSITORY_URL}#readme">说明书</a>&nbsp; · &nbsp;'
            f'<a style="color:#d4bbff" href="{REPOSITORY_URL}">GitHub</a>&nbsp; · &nbsp;'
            f'<a style="color:#d4bbff" href="{ISSUES_URL}">反馈问题</a>'
        )
        links.setObjectName("caption")
        links.setTextFormat(Qt.TextFormat.RichText)
        links.setTextInteractionFlags(Qt.TextInteractionFlag.LinksAccessibleByMouse
                                      | Qt.TextInteractionFlag.LinksAccessibleByKeyboard)
        links.setOpenExternalLinks(True)
        footer.addWidget(links)
        layout.addLayout(footer)
        self.find_shortcut = QShortcut(QKeySequence("Ctrl+F"), self)
        self.find_shortcut.activated.connect(self.search.setFocus)

    def make_library(self):
        panel = QFrame()
        panel.setObjectName("card")
        panel.setFixedWidth(280)
        column = QVBoxLayout(panel)
        column.setContentsMargins(13, 15, 13, 12)
        column.setSpacing(10)
        column.addWidget(label("皮肤设置", "section"))
        self.categories = QButtonGroup(self)
        self.tabs = {}
        self.step_buttons = []
        category_rows = QVBoxLayout()
        category_rows.setSpacing(4)
        for category, title in STUDIO_CATEGORIES.items():
            row = QHBoxLayout()
            row.setSpacing(4)
            caption = label(title, "caption")
            caption.setFixedWidth(69 if category in SOUND_CATEGORIES else 57)
            row.addWidget(caption)
            button = QPushButton(NONE)
            button.setObjectName("compact")
            button.setCheckable(True)
            button.setMinimumWidth(0)
            button.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Fixed)
            button.setAccessibleName(f"选择{title}")
            button.setToolTip("↑↓ 选择类别，←→ 切换选项。音效行可用 Tab 试听。"
                              if category in SOUND_CATEGORIES else "↑↓ 选择类别，←→ 切换皮肤。")
            button.installEventFilter(self)
            button.toggled.connect(lambda checked, key=category: self.set_category(key) if checked else None)
            self.tabs[category] = button
            self.categories.addButton(button)
            for step, arrow in ((-1, "‹"), (1, "›")):
                cycle = QPushButton(arrow)
                cycle.setObjectName("compact")
                cycle.setFixedWidth(24)
                cycle.setAccessibleName(f"{'上一款' if step < 0 else '下一款'}{title}")
                cycle.clicked.connect(lambda _, key=category, amount=step: self.cycle_skin(key, amount))
                self.step_buttons.append(cycle)
                if step < 0:
                    row.addWidget(cycle)
                    row.addWidget(button, 1)
                else:
                    row.addWidget(cycle)
            if category == "coolbomb":
                self.effect_row = QWidget()
                row.setContentsMargins(0,0,0,0)
                self.effect_row.setLayout(row)
                category_rows.addWidget(self.effect_row)
                self.effect_row.hide()
            else:
                category_rows.addLayout(row)
        column.addLayout(category_rows)

        self.unbind_note_effect = QPushButton("分开选择击键效果")
        self.unbind_note_effect.setObjectName("compact")
        self.unbind_note_effect.setCheckable(True)
        self.unbind_note_effect.setToolTip("默认使用所选音符自带的击键效果。开启后，可以单独选择。")
        self.unbind_note_effect.toggled.connect(self.toggle_note_effect_binding)
        column.addWidget(self.unbind_note_effect)

        self.search = QLineEdit()
        self.search.setPlaceholderText("搜索名称、球或砖")
        self.search.setClearButtonEnabled(True)
        self.search.textChanged.connect(self.refresh_list)
        search_row = QHBoxLayout()
        search_row.addWidget(self.search, 1)
        self.audition = QPushButton("试听")
        self.audition.setObjectName("compact")
        self.audition.clicked.connect(self.play_selected_sound)
        self.audition.hide()
        search_row.addWidget(self.audition)
        column.addLayout(search_row)
        self.library = QListWidget()
        self.library.setSpacing(2)
        self.library.setIconSize(QSize(*THUMBNAIL_SIZE))
        self.library.setItemDelegate(SkinListDelegate(self.library))
        self.library.setVerticalScrollMode(QAbstractItemView.ScrollMode.ScrollPerPixel)
        self.library.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        self.library.currentItemChanged.connect(self.select_item)
        self.library.verticalScrollBar().valueChanged.connect(self.load_thumbnails)
        self.library.viewport().installEventFilter(self)
        column.addWidget(self.library, 1)
        self.library_count = label("", "caption")
        column.addWidget(self.library_count)
        return panel

    def eventFilter(self, watched, event):
        if hasattr(self, "library") and watched is self.library.viewport() and event.type() == QEvent.Type.Resize:
            QTimer.singleShot(0, self.load_thumbnails)
        if (event.type() == QEvent.Type.KeyPress and event.modifiers() == Qt.KeyboardModifier.NoModifier
                and watched in self.tabs.values()):
            rows = tuple(key for key in self.tabs if key != "coolbomb" or self.unbind_note_effect.isChecked())
            category = next(key for key in rows if self.tabs[key] is watched)
            key = event.key()
            if key in (Qt.Key.Key_Left,Qt.Key.Key_Right):
                self.cycle_skin(category,-1 if key==Qt.Key.Key_Left else 1)
                return True
            if key in (Qt.Key.Key_Up,Qt.Key.Key_Down):
                step = -1 if key==Qt.Key.Key_Up else 1
                other = self.tabs[rows[(rows.index(category)+step)%len(rows)]]
                other.setChecked(True)
                other.setFocus(Qt.FocusReason.OtherFocusReason)
                return True
            if key == Qt.Key.Key_Tab and category in SOUND_CATEGORIES and self.audition.isEnabled():
                self.play_selected_sound()
                return True
        return super().eventFilter(watched,event)

    def make_preview(self):
        panel = QFrame()
        panel.setObjectName("card")
        column = QVBoxLayout(panel)
        column.setContentsMargins(15, 13, 15, 12)
        column.setSpacing(7)
        title_row = QHBoxLayout()
        self.preview_title = label("DJMAX 原版预览", "section")
        title_row.addWidget(self.preview_title)
        title_row.addStretch()
        self.stage.fever_triggered.connect(lambda _: self.play_fever_sound())
        self.stage.clear_triggered.connect(self.play_clear_sound)
        self.stage.failure_triggered.connect(self.play_failure_sound)
        self.stage.demo_phase_changed.connect(self.update_controls)
        self.stage.practice_changed.connect(self.update_controls)
        self.stage.background_failed.connect(lambda error:self.status.setText(f"BGA 读取失败 · {error}"))
        for key,action in ((Qt.Key.Key_Delete,self.toggle_bga),
                           (Qt.Key.Key_PageUp,lambda:self.step_bga(1)),
                           (Qt.Key.Key_PageDown,lambda:self.step_bga(-1))):
            shortcut = QShortcut(QKeySequence(key),self.stage)
            shortcut.setContext(Qt.ShortcutContext.WidgetShortcut)
            shortcut.activated.connect(action)
        self.target_view = QPushButton("OSK 预览")
        self.target_view.setCheckable(True)
        self.target_view.setToolTip("按 osu!lazer 的渲染规则预览导出贴图和判定线。")
        self.target_view.toggled.connect(self.change_preview_view)
        title_row.addWidget(self.target_view)
        self.osk_practice = QPushButton("试玩")
        self.osk_practice.setToolTip("弹奏带变速和长键的测试谱。按键见舞台下方，Esc 结束。")
        self.osk_practice.clicked.connect(self.toggle_osk_practice)
        self.osk_practice.hide()
        title_row.addWidget(self.osk_practice)
        self.demo = QPushButton("打歌演示")
        self.demo.setCheckable(True)
        self.demo.setToolTip("查看长按、过线、连击、击键和演奏结束特效。")
        self.demo.toggled.connect(self.toggle_demo)
        self.demo.toggled.connect(self.update_controls)
        title_row.addWidget(self.demo)
        self.effect = QPushButton("试击")
        self.effect.setToolTip("按住 Shift 点左半试早判、点右半试晚判。右键试断连。8B 可用 Ctrl 试 L／R。")
        self.effect.clicked.connect(self.stage.play)
        title_row.addWidget(self.effect)
        self.demo_profile = QComboBox()
        self.demo_profile.setAccessibleName("演示结局")
        for text,profile in (("常规演示","mixed"),("全连演示","maxcombo"),("全准演示","perfect"),("失败演示","failure")):
            self.demo_profile.addItem(text,profile)
        self.demo_profile.currentIndexChanged.connect(self.change_demo_profile)
        self.demo_profile.hide()
        title_row.addWidget(self.demo_profile)
        self.fever = QPushButton("Fever ×5 闪烁")
        self.fever.setCheckable(True)
        self.fever.setFixedWidth(self.fever.sizeHint().width())
        self.fever.setText("Fever")
        self.fever.setToolTip("打歌演示自动蓄力。停止演示后可点此选定倍率取样。")
        self.fever.clicked.connect(self.cycle_fever)
        title_row.addWidget(self.fever)
        self.pause_demo = QPushButton("暂停")
        self.pause_demo.setFixedWidth(self.fever.width())
        self.pause_demo.setToolTip("暂停当前演示，从同一帧倒数继续。")
        self.pause_demo.clicked.connect(self.pause_preview)
        self.pause_demo.hide()
        title_row.addWidget(self.pause_demo)
        column.addLayout(title_row)

        modes = QHBoxLayout()
        self.preview_buttons = {}
        self.preview_modes = QButtonGroup(self)
        for mode in SOURCE_MODES:
            button = QPushButton(f"{mode}B")
            button.setObjectName("compact")
            button.setCheckable(True)
            button.toggled.connect(lambda checked, value=mode: self.set_preview_mode(value) if checked else None)
            modes.addWidget(button)
            self.preview_modes.addButton(button, mode)
            self.preview_buttons[mode] = button
        self.preview_buttons[4].setChecked(True)
        self.osk_mode = QComboBox()
        self.osk_mode.setAccessibleName("osu!mania 预览键数")
        for mode in MODES:
            self.osk_mode.addItem(f"{mode}K", mode)
        self.osk_mode.setCurrentIndex(self.osk_mode.findData(4))
        self.osk_mode.currentIndexChanged.connect(lambda _: self.set_preview_mode(self.preview_mode()))
        self.osk_mode.hide()
        modes.addWidget(self.osk_mode)
        self.scroll_speed = QDoubleSpinBox()
        self.scroll_speed.setDecimals(1)
        self.scroll_speed.setRange(1.0,9.0)
        self.scroll_speed.setSingleStep(.1)
        self.scroll_speed.setValue(self.stage.scroll_speed)
        self.scroll_speed.setPrefix("DJMAX 速度 ")
        self.scroll_speed.setAccessibleName("DJMAX 音符滚动速度")
        self.scroll_speed.setToolTip("调整打歌演示的音符速度。触线、判定和连击时刻保持一致。")
        self.scroll_speed.valueChanged.connect(self.stage.set_scroll_speed)
        modes.addWidget(self.scroll_speed)
        self.key_beam = QComboBox()
        self.key_beam.setAccessibleName("按键光效")
        for caption,value in (("键光 全高",1),("键光 半高",.5),("键光 四分之一",.25),("键光 关闭",0)):
            self.key_beam.addItem(caption,value)
        self.key_beam.currentIndexChanged.connect(self.change_key_beam)
        modes.addWidget(self.key_beam)
        self.osk_direction = QComboBox()
        self.osk_direction.setAccessibleName("osu!mania 滚动方向")
        self.osk_direction.addItem("下落", False)
        self.osk_direction.addItem("上滚", True)
        self.osk_direction.setToolTip("预览和导出使用所选方向。选择上滚时会写入 stable 的上滚设置。")
        self.osk_direction.currentIndexChanged.connect(self.change_osk_direction)
        self.osk_direction.hide()
        modes.addWidget(self.osk_direction)
        self.osk_speed = QDoubleSpinBox()
        self.osk_speed.setDecimals(1)
        self.osk_speed.setRange(*SPEED_RANGE)
        self.osk_speed.setSingleStep(SPEED_STEP)
        self.osk_speed.setPrefix("osu! 流速 ")
        self.osk_speed.setAccessibleName("osu!mania 滚动速度")
        self.osk_speed.valueChanged.connect(self.change_osk_speed)
        self.osk_speed.setValue(self.stage.osk_speed)
        self.osk_speed.hide()
        modes.addWidget(self.osk_speed)
        self.osk_reference = QPushButton("保存对照谱…")
        self.osk_reference.setToolTip("保存与工作台试玩共用的 .osz，可与导出的皮肤一起导入 osu!。")
        self.osk_reference.clicked.connect(self.save_osk_reference)
        self.osk_reference.hide()
        modes.addWidget(self.osk_reference)
        modes.addStretch()
        column.addLayout(modes)
        column.addWidget(self.make_source_display())
        column.addWidget(self.make_timing_controls())
        column.addWidget(self.stage, 1)
        return panel

    def make_background_controls(self):
        self.background_controls = QWidget()
        column = QVBoxLayout(self.background_controls)
        column.setContentsMargins(0,0,0,0)
        column.setSpacing(5)
        options = QHBoxLayout()
        options.setSpacing(5)
        options.addWidget(label("预览画面", "caption"))
        options.addStretch()
        self.key_guide = QCheckBox("开场提示")
        self.key_guide.setAccessibleName("开场键位提示")
        self.key_guide.setChecked(self.stage.show_key_guide)
        self.key_guide.setToolTip("下次演示开场显示 DJMAX 的默认键位。")
        self.key_guide.toggled.connect(self.change_key_guide)
        options.addWidget(self.key_guide)
        self.fog = QCheckBox("FOG")
        self.fog.setAccessibleName("FOG 雾效")
        self.fog.setToolTip("预览 DJMAX FADER FOG 对判定线附近的遮挡。")
        self.fog.toggled.connect(self.stage.set_fog)
        options.addWidget(self.fog)
        column.addLayout(options)
        row = QHBoxLayout()
        row.setSpacing(5)
        self.bga_level = QComboBox()
        self.bga_level.setAccessibleName("背景动画亮度")
        self.bga_level.setToolTip("播放本机《glory day》的 BGA 片段。聚焦预览时，Del 切换，Page Up／Down 调亮度。")
        self.bga_level.addItem("BGA 关闭",0)
        for level in range(1,5):
            self.bga_level.addItem(f"BGA {level}/4",level/4)
        self.bga_level.currentIndexChanged.connect(self.change_bga)
        row.addWidget(self.bga_level)
        self.gear_opacity = QSpinBox()
        self.gear_opacity.setRange(0,100)
        self.gear_opacity.setSingleStep(10)
        self.gear_opacity.setPrefix("透过 ")
        self.gear_opacity.setSuffix("%")
        self.gear_opacity.setAccessibleName("Gear 背景透过率")
        self.gear_opacity.setToolTip("0–50% 淡出黑色罩层，50–100% 淡出轨道底图。")
        self.gear_opacity.valueChanged.connect(self.stage.set_gear_transparency)
        row.addWidget(self.gear_opacity)
        column.addLayout(row)
        hud_row = QHBoxLayout()
        hud_row.setSpacing(4)
        self.hud_component = QComboBox()
        self.hud_component.setObjectName("hudOption")
        self.hud_component.setAccessibleName("预览画面 HUD 项目")
        for component,(caption,_) in HUD_CONTROLS.items():
            self.hud_component.addItem(caption,component)
        hud_row.addWidget(self.hud_component)
        self.hud_display = QComboBox()
        self.hud_display.setObjectName("hudOption")
        for caption,value in (("前置","front"),("后置","back"),("隐藏","off")):
            self.hud_display.addItem(caption,value)
        self.hud_display.currentIndexChanged.connect(self.change_hud_display)
        hud_row.addWidget(self.hud_display)
        self.hud_position = QSpinBox()
        self.hud_position.setObjectName("hudOption")
        self.hud_position.setPrefix("高度 ")
        self.hud_position.setToolTip("按原版档位调整当前项目。正值向上。")
        self.hud_position.valueChanged.connect(self.change_hud_display)
        hud_row.addWidget(self.hud_position)
        self.hud_component.currentIndexChanged.connect(self.select_hud_component)
        self.select_hud_component()
        column.addLayout(hud_row)
        return self.background_controls

    def change_key_guide(self, enabled):
        self.stage.show_key_guide = enabled

    def change_bga(self, level):
        if level:
            self.bga_last_level = level
        self.stage.set_background_level(self.bga_level.currentData())

    def toggle_bga(self):
        if self.demo.isChecked() and self.bga_level.isEnabled():
            self.bga_level.setCurrentIndex(0 if self.bga_level.currentIndex() else self.bga_last_level)

    def step_bga(self, step):
        level = self.bga_level.currentIndex()
        if self.demo.isChecked() and self.bga_level.isEnabled() and level:
            self.bga_level.setCurrentIndex(max(1,min(4,level+step)))

    def make_timing_controls(self):
        self.timing_controls = QWidget()
        row = QHBoxLayout(self.timing_controls)
        row.setContentsMargins(0,0,0,0)
        self.timing_style = QComboBox()
        self.timing_style.setAccessibleName("FAST／SLOW 显示")
        for caption,value in (("时机 双显示","both"),("时机 指示","indicator"),("时机 文字","text"),("时机 隐藏","off"),
                              ("双显示 后置","both_back"),("指示 后置","indicator_back"),("文字 后置","text_back")):
            self.timing_style.addItem(caption,value)
        self.timing_style.currentIndexChanged.connect(self.change_timing_display)
        row.addWidget(self.timing_style)
        self.timing_setting = QComboBox()
        self.timing_setting.addItems(("NORMAL","HARD","MAX"))
        self.timing_setting.setAccessibleName("时机刻度判定")
        self.timing_setting.setToolTip("切换 FAST／SLOW 指示器的判定档和缩放规则。")
        self.timing_setting.currentIndexChanged.connect(self.change_timing_display)
        row.addWidget(self.timing_setting)
        self.timing_position = QSpinBox()
        self.timing_position.setRange(*TIMING_POSITION_RANGE)
        self.timing_position.setPrefix("位置 ")
        self.timing_position.setAccessibleName("FAST／SLOW 显示位置")
        self.timing_position.setToolTip("与游戏 HUD 的位置档位一致。正值向上。")
        self.timing_position.valueChanged.connect(self.change_timing_display)
        row.addWidget(self.timing_position)
        row.addStretch()
        return self.timing_controls

    def make_source_display(self):
        self.source_display = QWidget()
        row = QHBoxLayout(self.source_display)
        row.setContentsMargins(0,0,0,0)
        self.side_alarm = QComboBox()
        self.side_alarm.setAccessibleName("侧轨警示")
        for text, value in (("全部","full"),("仅面板","panel"),("仅灯光","light"),("关闭","off")):
            self.side_alarm.addItem(f"警示 {text}",value)
        self.side_alarm.currentIndexChanged.connect(self.change_side_display)
        row.addWidget(self.side_alarm)
        self.side_panel_position = QSpinBox()
        self.side_panel_position.setRange(-4,6)
        self.side_panel_position.setPrefix("位置 ")
        self.side_panel_position.setAccessibleName("侧轨警示面板位置")
        self.side_panel_position.setToolTip("向上移动为正数。")
        self.side_panel_position.valueChanged.connect(self.change_side_display)
        row.addWidget(self.side_panel_position)
        self.side_color = QPushButton("侧轨颜色")
        self.side_color.setObjectName("compact")
        self.side_color.clicked.connect(self.choose_side_color)
        self.set_side_swatch(QColor(*SIDE_NOTE_GREEN))
        row.addWidget(self.side_color)
        self.trigger_color = QComboBox()
        self.trigger_color.setAccessibleName("8B L／R 音符颜色")
        for text, value in (("红色","red"),("绿色","green"),("蓝色","blue"),("黄色","yellow"),("自定…","custom")):
            self.trigger_color.addItem(f"L/R {text}",value)
        self.trigger_color.activated.connect(self.choose_trigger_color)
        self.trigger_color.setVisible(self.stage.mode==8)
        row.addWidget(self.trigger_color)
        row.addStretch()
        return self.source_display

    def change_side_display(self):
        self.stage.side_alarm = self.side_alarm.currentData()
        self.stage.side_panel_position = self.side_panel_position.value()
        self.side_panel_position.setEnabled(self.stage.side_alarm in ("full","panel"))
        self.stage.update()

    def set_side_swatch(self, color):
        swatch = QPixmap(12,12)
        swatch.fill(color)
        self.side_color.setIcon(QIcon(swatch))
        self.side_color.setToolTip(f"侧轨音符颜色 {color.name().upper()}，默认 #00FFEA。")

    def choose_side_color(self):
        color = QColorDialog.getColor(QColor(*self.stage.side_note_color),self,"侧轨音符颜色")
        if color.isValid():
            self.stage.side_note_color = color.getRgb()[:3]
            self.set_side_swatch(color)
            self.stage.update()

    def choose_trigger_color(self):
        choice = self.trigger_color.currentData()
        if choice == "custom":
            current = self.stage.trigger_note_color
            rgb = current if isinstance(current,tuple) else WHITE
            color = QColorDialog.getColor(QColor(*rgb),self,"L／R 音符颜色")
            if not color.isValid():
                self.trigger_color.setCurrentIndex(self.trigger_color.findData("custom" if isinstance(current,tuple) else current))
                return
            choice = color.getRgb()[:3]
        self.stage.trigger_note_color = choice
        self.stage.update()

    def make_export(self):
        panel = QFrame()
        panel.setObjectName("card")
        panel.setProperty("compactControls",True)
        panel.setFixedWidth(257)
        column = QVBoxLayout(panel)
        column.setContentsMargins(15, 15, 15, 14)
        column.setSpacing(5)
        column.addWidget(label("导出设置", "section"))
        self.unbind_decorations = QPushButton("取消绑定饰件")
        self.unbind_decorations.setCheckable(True)
        self.unbind_decorations.setToolTip("开启后可分别选择左侧、右侧和底部饰件。")
        column.addWidget(self.unbind_decorations)
        self.decoration_options = QWidget()
        decoration_rows = QVBoxLayout(self.decoration_options)
        decoration_rows.setContentsMargins(0, 0, 0, 0)
        decoration_rows.setSpacing(6)
        self.decorations = {}
        for key, title in DECORATION_SLOTS.items():
            row = QHBoxLayout()
            row.addWidget(label(f"{title}饰件", "caption"))
            choose = QComboBox()
            choose.setMinimumContentsLength(12)
            choose.setSizeAdjustPolicy(QComboBox.SizeAdjustPolicy.AdjustToMinimumContentsLengthWithIcon)
            choose.currentIndexChanged.connect(self.queue_preview)
            self.decorations[key] = choose
            row.addWidget(choose, 1)
            decoration_rows.addLayout(row)
        column.addWidget(self.decoration_options)
        self.decoration_options.hide()
        self.unbind_decorations.toggled.connect(self.toggle_decoration_binding)
        self.animate_sides = QCheckBox("侧饰动画 · 下落")
        self.animate_sides.setToolTip("把所选侧饰的循环帧合成到舞台动画，使用 OSK 预览所选的滚动方向。")
        self.animate_sides.toggled.connect(lambda _: self.target_view.isChecked() and self.queue_preview())
        column.addWidget(self.animate_sides)
        lighting = QHBoxLayout()
        self.hit_explosions = QCheckBox("击中爆光")
        self.hit_explosions.setToolTip("在 OSK 中保留短键、长键击中的 Coolbomb 光效。")
        self.stage_lights = QCheckBox("轨道键光")
        self.stage_lights.setToolTip("在 OSK 中保留按住按键时亮起的轨道光束。")
        for check in (self.hit_explosions, self.stage_lights):
            check.setChecked(True)
            check.toggled.connect(lambda _: self.target_view.isChecked() and self.queue_preview())
            lighting.addWidget(check)
        self.native_health = QCheckBox("Gear 原位血条（lazer）")
        self.native_health.setToolTip("lazer 将血条放进 Gear 原槽。关闭后为 osu!stable 在舞台右下导出独立血条。")
        self.native_health.setChecked(True)
        self.native_health.toggled.connect(lambda _: self.target_view.isChecked() and self.queue_preview())
        column.addLayout(lighting)
        column.addWidget(self.native_health)
        column.addWidget(line())
        notes = QHBoxLayout()
        notes.addWidget(label("音符尺寸", "caption"))
        self.note_scale = QSpinBox()
        self.note_scale.setRange(*NOTE_SCALE_RANGE)
        self.note_scale.setSingleStep(5)
        self.note_scale.setSuffix("%")
        self.note_scale.setValue(self.note_design.scale)
        self.note_scale.setAccessibleName("音符尺寸")
        self.note_scale.setToolTip("调整短键和长键的贴图尺寸。100% 使用原始大小。")
        self.note_scale.valueChanged.connect(self.change_note_scale)
        notes.addWidget(self.note_scale)
        self.note_palette = QPushButton("配色…")
        self.note_palette.setObjectName("compact")
        self.note_palette.setToolTip("编辑音符形状、颜色和随键数保存的逐列底色。")
        self.note_palette.clicked.connect(self.open_palette)
        notes.addWidget(self.note_palette)
        column.addLayout(notes)
        column.addWidget(label("皮肤名称 · 留空自动命名", "caption"))
        self.skin_name = QLineEdit()
        self.skin_name.setClearButtonEnabled(True)
        self.skin_name.setMaxLength(90)
        self.skin_name.setPlaceholderText(automatic_skin_name(self.selection))
        column.addWidget(self.skin_name)
        column.addWidget(label("导出键数", "caption"))
        self.export_key_choices = QWidget()
        mode_row = QGridLayout(self.export_key_choices)
        mode_row.setContentsMargins(0, 0, 0, 0)
        mode_row.setSpacing(5)
        self.export_modes = {}
        for index, mode in enumerate(MODES):
            button = QPushButton(f"{mode}K")
            button.setObjectName("compact")
            button.setCheckable(True)
            button.setChecked(mode in SOURCE_MODES)
            button.toggled.connect(self.update_controls)
            mode_row.addWidget(button, index // 5, index % 5)
            self.export_modes[mode] = button
        column.addWidget(self.export_key_choices)
        self.djmax_8k_lr = QCheckBox("8K 使用 DJMAX L／R 素材")
        self.djmax_8k_lr.setToolTip("将 DJMAX 8B 的 L／R 贴图用于 8K 最外两列。八条轨道仍等宽。")
        self.djmax_8k_lr.toggled.connect(
            lambda _: self.target_view.isChecked() and self.preview_mode() == 8 and self.queue_preview())
        column.addWidget(self.djmax_8k_lr)
        column.addWidget(self.make_background_controls())
        column.addStretch()
        self.export = QPushButton("导出 .osk…")
        self.export.setToolTip("所选 Fever 和 Clear 原音随包保存，可解包试听。")
        self.export.setObjectName("export")
        self.export.clicked.connect(self.save)
        column.addWidget(self.export)
        self.save_shortcut = QShortcut(QKeySequence.StandardKey.Save, self)
        self.save_shortcut.activated.connect(lambda: self.save() if self.export.isEnabled() else None)
        return panel

    def show_first_run_guide(self):
        if not self.settings.value("onboarding/seen", False, type=bool):
            self.open_guide()

    def open_guide(self):
        if not hasattr(self, "guide"):
            steps = (
                GuideStep("找到 DJMAX", "工作台会从 Steam 自动找到游戏。如果找不到，点「选择目录」指定游戏所在位置。",
                          (self.scan, self.browse)),
                GuideStep("选一套皮肤", "点左边的「音符」或「Gear」，再从下方列表选择想用的素材。", (self.library_panel,)),
                GuideStep("查看 osu!mania 外观", "点这里在 DJMAX 原版和 OSK 预览之间切换。OSK 预览显示导入后的布局。",
                          (self.target_view,)),
                GuideStep("选择导出键数", "勾选你要在 osu!mania 里玩的键数。可以一次选多个。", (self.export_key_choices,)),
                GuideStep("保存皮肤", "点「导出 .osk…」保存文件，再用 osu! 打开这个文件。", (self.export,)),
            )
            self.guide = Onboarding(self.centralWidget(), steps)
            self.guide.finished.connect(self.finish_guide)
        self.stage.stop_practice()
        self.guide.start()

    def finish_guide(self):
        self.settings.setValue("onboarding/seen", True)
        self.settings.sync()
        self.guide_button.setFocus(Qt.FocusReason.OtherFocusReason)

    def locate(self, path=None):
        if self.job is not None:
            return
        self.scheduled.stop()
        self.status.setText("正在从 Steam 库配置和安装清单定位游戏…")

        def load():
            install = manual_installation(path) if path else steam_installation()
            if install is None:
                raise FileNotFoundError("Steam 配置里没有找到 DJMAX 的完整安装。请检查 Steam 库所在的磁盘，或选择游戏目录。")
            sounds = load_sounds(install.aa.parent / "Packs")
            return install, Converter(install.aa), sounds

        self.submit("scan", load)

    def pick_directory(self):
        current = str(self.installation.game_directory) if self.installation else str(Path.home())
        folder = QFileDialog.getExistingDirectory(self, "选择游戏、aa 资源或 Steam 安装目录", current)
        if folder:
            self.locate(folder)

    def connected(self, install, converter, sounds):
        if self.converter:
            self.converter.close()
        self.sound_player.close()
        self.converter = converter
        self.library_catalog = {**converter.catalog, **sounds}
        custom = Asset("note", CUSTOM_NOTE, "内置 · 可编辑", "", (), "")
        self.library_catalog["note"] = (custom, *converter.catalog["note"])
        if self.thumbnail_reader is not None:
            self.thumbnail_worker.submit(self.thumbnail_reader.close)
        self.thumbnail_reader = ThumbnailReader(install.aa)
        self.thumbnails.clear()
        self.update_custom_thumbnail()
        self.clear_sample_index = 0
        self.installation = install
        self.demo_resources_requested = False
        self.skin = self.combo = self.source_scene = self.skin_options = None
        self.stage.set_skin(None, self.preview_mode())
        self.stage.placeholder = "正在读取所选皮肤"
        self.source.setText("已通过 Steam 定位" if install.manifest else "已连接本地安装")
        self.source.setProperty("connected", True)
        self.source.style().unpolish(self.source)
        self.source.style().polish(self.source)
        self.install_path.setText(str(install.game_directory))
        self.install_path.setToolTip(str(install.game_directory) + "\n" + str(install.manifest or install.aa))
        defaults = {**DEFAULTS, **dict.fromkeys(SOUND_CATEGORIES, "default")}
        self.selection = {category: next((item.name for item in items if item.name == defaults[category]),
                                         items[0].name if items else None)
                          for category, items in self.library_catalog.items()}
        for choose in self.decorations.values():
            selected = choose.currentData() if choose.count() else FOLLOW_GEAR
            choose.blockSignals(True)
            choose.clear()
            choose.addItem("跟随 Gear", FOLLOW_GEAR)
            choose.addItem("不添加饰件", None)
            for entry in converter.catalog["gear"]:
                choose.addItem(display_name("gear", entry.name), entry.name)
            choose.setCurrentIndex(max(0, choose.findData(selected)))
            choose.blockSignals(False)
        self.tabs[self.category].setChecked(True)
        self.refresh_list()
        self.queue_preview()

    def set_category(self, category):
        self.category = category
        self.audition.setVisible(category in SOUND_CATEGORIES)
        self.search.setPlaceholderText("搜索名称、球或砖" if category == "note" else
                                       "搜索音效" if category in SOUND_CATEGORIES else "搜索皮肤名称")
        self.search.clear()
        self.refresh_list()
        self.update_controls()

    def refresh_list(self):
        if self.converter is None:
            return
        query = self.search.text().strip().casefold()
        options = self.library_catalog[self.category]
        shown = [entry for entry in options
                 if all(term in f"{entry.name} {self.library_title(self.category, entry.name)}".casefold()
                        for term in query.split())]
        current = self.selection.get(self.category)
        self.library.blockSignals(True)
        self.library.clear()
        self.thumbnail_rows.clear()
        empty = display_name(self.category, None)
        if not query or query in empty.casefold():
            item = QListWidgetItem(empty)
            self.library.addItem(item)
            if current is None:
                self.library.setCurrentItem(item)
        for entry in shown:
            item = QListWidgetItem(self.library_title(self.category, entry.name))
            item.setData(Qt.ItemDataRole.UserRole, entry.name)
            item.setToolTip(f"{item.text()}\n{entry.address}")
            if self.category in THUMBNAIL_CATEGORIES:
                item.setSizeHint(QSize(0, THUMBNAIL_SIZE[1]+12))
                self.thumbnail_rows[entry.name] = item
                self.apply_thumbnail(item, self.category, entry.name)
            self.library.addItem(item)
            if entry.name == current:
                self.library.setCurrentItem(item)
        if query:
            self.library.scrollToTop()
        elif self.library.currentItem():
            self.library.scrollToItem(self.library.currentItem())
        self.library.blockSignals(False)
        unit = "种音效" if self.category in SOUND_CATEGORIES else "个组件"
        count = f"{len(shown)} / {len(options)} {unit}" if query else f"{len(options)} {unit}"
        if self.note_shape_query() and any(("note", entry.name) not in self.thumbnails for entry in options):
            count += " · 识别中"
        self.library_count.setText(count)
        self.load_thumbnails()

    def library_title(self, category, name):
        title = display_name(category, name)
        cached = self.thumbnails.get((category, name))
        return f"{title}（{cached[0]}）" if cached and cached[0] else title

    def apply_thumbnail(self, item, category, name):
        if not (cached := self.thumbnails.get((category, name))):
            return
        shape, icon = cached
        item.setIcon(icon)
        item.setData(NOTE_SHAPE_ROLE, shape)
        item.setData(SKIN_NAME_ROLE, display_name(category, name))
        item.setText(self.library_title(category, name))
        item.setToolTip(f"{item.text()}\n{item.toolTip().splitlines()[-1]}")

    def note_shape_query(self):
        return self.category == "note" and any(shape in self.search.text() for shape in ("球", "砖"))

    def load_thumbnails(self):
        category = self.category
        reader = self.thumbnail_reader
        if (reader is None or self.thumbnail_job is not None or category not in THUMBNAIL_CATEGORIES
                or self.library.signalsBlocked()):
            return
        missing = {entry.name: entry for entry in self.library_catalog[category]
                   if (category, entry.name) not in self.thumbnails}
        if not missing:
            return
        viewport = self.library.viewport().rect()
        visible = [name for name, item in self.thumbnail_rows.items()
                   if self.library.visualItemRect(item).intersects(viewport)]
        # A shape filter needs the whole note category. Ordinary browsing only needs visible tiles.
        background = missing if self.note_shape_query() else ()
        order = dict.fromkeys((self.selection.get(category), *visible, *background))
        entries = tuple(missing[name] for name in order if name in missing)[:8]
        if not entries:
            return
        self.thumbnail_job = reader, category, entries, self.thumbnail_worker.submit(reader.read_batch, entries)
        self.thumbnail_timer.start()

    def poll_thumbnails(self):
        if self.thumbnail_job is None:
            return
        reader, category, entries, job = self.thumbnail_job
        if not job.done():
            return
        self.thumbnail_timer.stop()
        self.thumbnail_job = None
        if reader is self.thumbnail_reader:
            try:
                results = job.result()
            except Exception:
                results = [(entry.name, Thumbnail()) for entry in entries]
            for name, thumbnail in results:
                icon = QIcon()
                pixmap = QPixmap()
                if thumbnail.png and pixmap.loadFromData(thumbnail.png):
                    icon = QIcon(pixmap)
                self.thumbnails[category, name] = thumbnail.shape, icon
                if category == self.category and (item := self.thumbnail_rows.get(name)) is not None:
                    self.apply_thumbnail(item, category, name)
            if category == self.category and self.note_shape_query():
                scroll_bar = self.library.verticalScrollBar()
                scroll_value = scroll_bar.value()
                self.refresh_list()
                scroll_bar.setValue(scroll_value)
            if category == "note":
                self.refresh_selection_labels()
        self.load_thumbnails()

    def select_item(self, current, _previous):
        if current is None:
            return
        self.choose_skin(self.category, current.data(Qt.ItemDataRole.UserRole))

    def cycle_skin(self, category, step):
        if self.converter is None:
            return
        values = [None, *(entry.name for entry in self.library_catalog[category])]
        index = values.index(self.selection[category])
        self.choose_skin(category, values[(index+step) % len(values)])
        self.tabs[category].setChecked(True)
        self.search.clear()
        self.refresh_list()

    def choose_skin(self, category, name):
        self.selection[category] = name
        if category in SOUND_CATEGORIES:
            self.sound_player.close()
            if category == "clear_sound":
                self.clear_sample_index = 0
            self.refresh_selection_labels()
            self.update_controls()
        elif category == "note" and name == CUSTOM_NOTE and not self.target_view.isChecked():
            self.osk_mode.setCurrentIndex(self.osk_mode.findData(self.preview_mode()))
            self.target_view.setChecked(True)
        else:
            self.queue_preview()

    def update_custom_thumbnail(self):
        thumbnail = custom_note_thumbnail(self.note_design)
        pixmap = QPixmap()
        pixmap.loadFromData(thumbnail.png)
        self.thumbnails["note", CUSTOM_NOTE] = thumbnail.shape, QIcon(pixmap)

    def change_note_scale(self, value):
        self.note_design = replace(self.note_design, scale=value)
        self.settings.setValue("noteDesign", self.note_design.dumps())
        if not self.target_view.isChecked():
            self.osk_mode.setCurrentIndex(self.osk_mode.findData(self.preview_mode()))
            self.target_view.setChecked(True)
        else:
            self.queue_preview()

    def open_palette(self):
        editor = PaletteEditor(self.note_design, self.preview_mode(), self.selection.get("note") == CUSTOM_NOTE, self)
        if editor.exec() != QDialog.DialogCode.Accepted:
            return
        self.note_design = editor.design
        self.settings.setValue("noteDesign", self.note_design.dumps())
        self.update_custom_thumbnail()
        if editor.use_custom:
            self.selection["note"] = CUSTOM_NOTE
        if self.category == "note":
            self.refresh_list()
        self.osk_mode.setCurrentIndex(self.osk_mode.findData(editor.mode))
        if not self.target_view.isChecked():
            self.target_view.setChecked(True)
        else:
            self.queue_preview()

    def selected_sound(self, category):
        selected = self.selection.get(category)
        return next((preset for preset in self.library_catalog.get(category, ()) if preset.name == selected), None)

    def play_sound(self, sample):
        try:
            self.sound_player.play(sample)
        except (OSError, MiniaudioError) as error:
            self.sound_player.close()
            self.status.setText(f"试听失败 · {error}")
            return False
        return True

    def play_fever_sound(self):
        if preset := self.selected_sound("fever_sound"):
            self.play_sound(preset.samples[0])

    def play_clear_sound(self, event):
        if preset := self.selected_sound("clear_sound"):
            sample = next((sample for sample in preset.samples if sample.event == event),None)
            if sample:
                self.play_sound(sample)

    def play_failure_sound(self):
        self.sound_player.close()
        if media := self.stage.source.failure:
            try:
                self.sound_player.play_failure(media.effect,media.music)
            except (OSError, MiniaudioError) as error:
                self.sound_player.close()
                self.status.setText(f"失败音效播放失败 · {error}")

    def play_selected_sound(self):
        if self.category not in SOUND_CATEGORIES or not (preset := self.selected_sound(self.category)):
            return
        index = self.clear_sample_index % len(preset.samples) if self.category == "clear_sound" else 0
        sample = preset.samples[index]
        if self.play_sound(sample):
            self.status.setText(f"正在试听 · {display_name(self.category, preset.name)} · {SOUND_EVENTS[sample.event]}")
            if self.category == "clear_sound":
                self.clear_sample_index += 1

    def toggle_demo(self, active):
        if active and not self.demo_resources_requested:
            self.demo_resources_requested = True
            self.queue_preview()
            return
        self.stage.toggle_demo(active)
        if not active:
            self.sound_player.close()

    def pause_preview(self):
        self.sound_player.close()
        self.stage.preview_pause()

    def change_demo_profile(self):
        self.sound_player.close()
        self.stage.set_demo_profile(self.demo_profile.currentData())

    def set_preview_mode(self, mode):
        if hasattr(self,"trigger_color"):
            self.trigger_color.setVisible(mode == 8 and not self.target_view.isChecked())
        self.queue_preview()

    def preview_mode(self):
        return self.osk_mode.currentData() if self.target_view.isChecked() else self.preview_modes.checkedId()

    def change_preview_view(self, export_view):
        self.stage.stop_practice()
        self.preview_title.setText("OSK 导出预览" if export_view else "DJMAX 原版预览")
        self.target_view.setText("返回原版预览" if export_view else "OSK 预览")
        if export_view:
            self.demo.setChecked(False)
        self.demo.setVisible(not export_view)
        self.source_display.setVisible(not export_view)
        self.scroll_speed.setVisible(not export_view)
        self.key_beam.setVisible(not export_view)
        self.osk_direction.setVisible(export_view)
        self.osk_practice.setVisible(export_view)
        self.osk_speed.setVisible(export_view)
        self.osk_reference.setVisible(export_view)
        self.timing_controls.setVisible(not export_view)
        for button in self.preview_buttons.values():
            button.setVisible(not export_view)
        self.osk_mode.setVisible(export_view)
        self.set_preview_mode(self.preview_mode())

    def change_osk_direction(self):
        self.animate_sides.setText("侧饰动画 · 上滚" if self.osk_direction.currentData() else "侧饰动画 · 下落")
        if self.target_view.isChecked():
            self.queue_preview()

    def change_osk_speed(self, speed):
        self.stage.osk_speed = speed
        self.osk_speed.setToolTip(f"osu!lazer 流速 {speed:.1f} · 基准滚动时间 {int(scroll_time(speed))} ms。\n"
                                  "用于工作台试玩。导入 .osk 后在 osu!mania 规则设置中调整。")
        self.stage.update()

    def toggle_osk_practice(self):
        if self.stage.practice_audio is not None:
            self.stage.stop_practice()
        else:
            self.sound_player.close()
            self.stage.start_practice()

    def save_osk_reference(self):
        chart = practice_chart(self.stage.mode)
        downloads = QStandardPaths.writableLocation(QStandardPaths.StandardLocation.DownloadLocation)
        folder = Path(downloads) if downloads and Path(downloads).is_dir() else Path.home()
        target, _ = QFileDialog.getSaveFileName(self, "保存 osu!mania 对照谱",
                                                str(folder / f"{PRACTICE_TITLE} [{chart.keys}K].osz"),
                                                "osu! 谱面包 (*.osz)", options=QFileDialog.Option.DontConfirmOverwrite)
        if target:
            try:
                path = write_practice_chart(chart, target)
            except FileExistsError:
                QMessageBox.warning(self, "保存对照谱失败", "文件已存在，请换一个名字。")
            except OSError as error:
                QMessageBox.warning(self, "保存对照谱失败", str(error))
            else:
                self.status.setText(f"已保存对照谱 · {path}")

    def change_timing_display(self):
        self.stage.timing_style = self.timing_style.currentData()
        self.stage.timing_setting = self.timing_setting.currentText()
        self.stage.timing_position = self.timing_position.value()
        self.timing_position.setEnabled(self.stage.timing_style != "off")
        self.stage.update()

    def select_hud_component(self):
        component = self.hud_component.currentData()
        caption,limits = HUD_CONTROLS[component]
        placement = self.stage.hud_placements[component]
        with QSignalBlocker(self.hud_display), QSignalBlocker(self.hud_position):
            self.hud_display.setCurrentIndex(self.hud_display.findData(placement.display))
            self.hud_position.setRange(*limits)
            self.hud_position.setValue(placement.position)
        self.hud_display.setAccessibleName(f"{caption}显示层")
        self.hud_position.setAccessibleName(f"{caption}高度")
        self.update_hud_controls()

    def change_hud_display(self):
        component = self.hud_component.currentData()
        self.stage.hud_placements[component] = HudPlacement(self.hud_position.value(),self.hud_display.currentData())
        self.update_hud_controls()
        self.stage.update()

    def update_hud_controls(self):
        component = self.hud_component.currentData()
        source = self.stage.source
        self.hud_component.setEnabled(bool(source))
        available = bool(source and {"combo": self.stage.combo, "judgement": source.judgements,
                                      "fever": source.fever_hud}[component])
        self.hud_display.setEnabled(available)
        self.hud_position.setEnabled(available and self.hud_display.currentData() != "off")

    def change_key_beam(self):
        self.stage.key_beam = self.key_beam.currentData()
        self.stage.update()

    def toggle_decoration_binding(self, unbound):
        self.decoration_options.setVisible(unbound)
        self.queue_preview()

    def toggle_note_effect_binding(self, unbound):
        self.effect_row.setVisible(unbound)
        if not unbound and self.category == "coolbomb":
            self.tabs["note"].setChecked(True)
        self.queue_preview()

    def options(self):
        selection = {key: self.selection[key] for key in CATEGORIES if self.selection.get(key)}
        if self.converter is not None and not self.unbind_note_effect.isChecked():
            note = selection.get("note")
            effect = "Coolbomb"+note.removeprefix("Note") if note else None
            if effect and any(asset.name==effect for asset in self.converter.catalog["coolbomb"]):
                selection["coolbomb"] = effect
            else:
                selection.pop("coolbomb",None)
        if self.unbind_decorations.isChecked():
            for slot, choice in self.decorations.items():
                value = choice.currentData()
                if value != FOLLOW_GEAR:
                    selection[slot] = value
        return selection, tuple(mode for mode, button in self.export_modes.items() if button.isChecked())

    def queue_preview(self):
        if self.converter is None:
            return
        self.refresh_selection_labels()
        options = self.preview_options()
        self.scheduled.stop()
        if options == self.skin_options:
            self.preview_pending = False
            if self.stage.pending or self.stage.skin is not self.skin:
                self.show_preview()
            self.update_controls()
            return
        self.preview_pending = any(options[0].values())
        self.stage.pending = self.preview_pending
        self.stage.stop_practice()
        if self.preview_pending:
            self.stage.pending_message = "正在更新预览…"
            self.stage.placeholder = "正在读取所选皮肤"
            self.scheduled.start(90)
        else:
            self.stage.set_skin(None, options[1][0])
            self.stage.placeholder = "从皮肤库选择组件"
            self.status.setText("请选择至少一个要导出的组件。")
        self.stage.update()
        self.update_controls()

    def refresh_selection_labels(self):
        name = automatic_skin_name(self.selection)
        self.skin_name.setPlaceholderText(name)
        self.skin_name.setToolTip(name)
        for key, value in self.selection.items():
            summary = self.tabs[key]
            title = self.library_title(key, value)
            cached = self.thumbnails.get((key, value))
            summary_title = f"{cached[0]} · {display_name(key, value)}" if cached and cached[0] else title
            summary.setText(summary.fontMetrics().elidedText(summary_title, Qt.TextElideMode.ElideRight,
                                                             max(50, summary.width()-18)))
            if key not in SOUND_CATEGORIES:
                summary.setToolTip(f"{title}\n{value}" if value else NONE)

    def begin_preview(self):
        if self.job is not None or not self.preview_pending or self.converter is None:
            return
        self.preview_pending = False
        preview_options = self.preview_options()
        converter = self.converter
        previous_preview = self.skin
        selection, modes, export_options, source_mode, demo_resources = preview_options

        def load():
            combo = scene = None
            if source_mode:
                combo_name = selection.get("combo")
                combo = converter.extract("combo", combo_name, ()) if combo_name else None
                gear_name = selection.get("gear")
                note_name = selection.get("note")
                result_name = selection.get("judgement")
                effect_name = selection.get("coolbomb")
                gear = converter.extract("source_gear", gear_name, (source_mode,)) if gear_name else None
                decorations = {slot: converter.extract("source_gear", selection[slot], (source_mode,))
                               if selection[slot] else None
                               for slot in DECORATION_SLOTS if slot in selection and selection[slot]!=gear_name}
                notes, measure_line = converter.extract("source_notes", note_name, (source_mode,)) if note_name else ((),None)
                judgements = converter.extract("source_judgement", result_name, ()) if result_name else {}
                effects = converter.extract("source_coolbomb", effect_name, (source_mode,)) if effect_name else {}
                skin = Skin()
                demo_assets = {}
                if demo_resources:
                    demo_assets = dict(countdown=converter.pause_countdown, awards=converter.stage_awards,
                                       clear_intro=converter.clear_intro, opening=converter.stage_opening,
                                       background=converter.background_sample, failure=converter.stage_failure)
                scene = SourcePresentation(gear, notes, judgements, effects, converter.fever_hud,
                                           converter.timing_hud, measure_line, decorations=decorations, **demo_assets)
            else:
                skin = (converter.prepare(selection, modes, preview=True, previous_preview=previous_preview,
                                          **export_options)
                        if any(selection.values()) else Skin())
            return preview_options, skin, combo, scene

        self.submit("preview", load)

    def preview_options(self):
        selection, _ = self.options()
        selection = {key: value for key, value in selection.items() if key not in SOUND_CATEGORIES}
        mode = self.preview_mode()
        source_mode = None if self.target_view.isChecked() else mode
        if source_mode is None:
            modes = (mode,)
            return selection, modes, self.export_options(modes), None, False
        return selection, (mode,), {}, source_mode, self.demo_resources_requested

    def export_options(self, modes):
        return dict(animate_sides=self.animate_sides.isChecked(), upscroll=self.osk_direction.currentData(),
                    hit_explosions=self.hit_explosions.isChecked(), stage_lights=self.stage_lights.isChecked(),
                    djmax_8k_lr=8 in modes and self.djmax_8k_lr.isChecked(),
                    native_health=self.native_health.isChecked(), note_design=self.note_design)

    def show_preview(self):
        self.stage.pending = False
        if self.stage.demo_clock.isValid():
            self.sound_player.close()
        _, (mode,), options, _, _ = self.skin_options
        self.stage.osk_upscroll = options.get("upscroll", False)
        self.stage.set_skin(self.skin, mode, self.combo, self.source_scene)
        if self.stage.demo_cues:
            self.stage.toggle_demo(self.demo.isChecked())
        else:
            self.demo.setChecked(False)
        if self.source_scene:
            missing = [DECORATION_SLOTS[slot] for slot,donor in self.source_scene.decorations.items()
                       if donor and not any(sprite.decoration_slot==slot for node in donor.nodes for sprite in node.art)]
            self.status.setText(f"源场景就绪 · 所选 Gear 无{'、'.join(missing)}饰件" if missing else "源场景就绪")
        else:
            self.status.setText("OSK 预览就绪")

    def cycle_fever(self):
        source = self.stage.source
        levels = (0,2,3,4,5)
        if source and any(clip.trigger==("fever_level",6) for scene in (source.gear,*source.decorations.values())
                          if scene is not None for clip in scene.clips):
            levels += (6,)
        current = levels.index(self.stage.fever_level)
        level = levels[(current+1) % len(levels)]
        self.stage.set_fever_level(level)
        self.update_controls()

    def save(self):
        selection, modes = self.options()
        if not any(selection.values()) or not modes or self.converter is None or self.job is not None:
            return
        name = self.skin_name.text().strip() or automatic_skin_name(selection)
        downloads = QStandardPaths.writableLocation(QStandardPaths.StandardLocation.DownloadLocation)
        folder = Path(downloads) if downloads and Path(downloads).is_dir() else Path.home()
        target, _ = QFileDialog.getSaveFileName(
            self, "导出 osu!mania 皮肤", str(folder / skin_filename(name)), "osu! 皮肤包 (*.osk)",
            options=QFileDialog.Option.DontConfirmOverwrite,
        )
        if not target:
            return
        export_options = self.export_options(modes)
        sounds = tuple(preset for category in SOUND_CATEGORIES if (preset := self.selected_sound(category)))

        def export():
            skin = self.converter.prepare(selection, modes, self.messages.put, **export_options)
            self.messages.put("正在写入 .osk")
            return write_skin(skin, target, name, sound_presets=sounds), skin.warnings

        self.submit("export", export)

    def submit(self, kind, run_job):
        self.job_kind = kind
        self.job = self.worker.submit(run_job)
        self.poller.start()
        self.update_controls()

    def poll(self):
        try:
            while True:
                self.status.setText(self.messages.get_nowait())
        except Empty:
            pass
        if not self.job.done():
            return
        self.poller.stop()
        job, kind, self.job, self.job_kind = self.job, self.job_kind, None, None
        try:
            result = job.result()
        except Exception as error:
            if kind == "preview":
                if self.stage.pending and not self.preview_pending:
                    self.stage.pending_message = "预览加载失败"
                    self.stage.placeholder = self.stage.pending_message
                    self.stage.update()
                    self.status.setText(str(error))
            else:
                self.status.setText(str(error))
            if kind == "scan" and self.converter is None:
                self.source.setText("尚未找到游戏")
                self.stage.placeholder = "选择 DJMAX RESPECT V 的安装目录"
                self.stage.update()
            if kind == "export":
                QMessageBox.warning(self, "导出失败", str(error))
        else:
            if kind == "scan":
                self.connected(*result)
            elif kind == "preview":
                if result[0] == self.preview_options():
                    self.skin_options, self.skin, self.combo, self.source_scene = result
                    self.preview_pending = False
                    self.scheduled.stop()
                    self.show_preview()
            else:
                path, warnings = result
                self.status.setText("  ".join((f"已导出 {path}", *warnings)))
        self.update_controls()
        if self.preview_pending and not self.scheduled.isActive():
            self.begin_preview()

    def update_controls(self):
        blocked = self.job_kind in ("scan", "export")
        ready = self.converter is not None
        selection, modes = self.options()
        self.scan.setEnabled(self.job is None)
        self.browse.setEnabled(self.job is None)
        self.audition.setEnabled(ready and not blocked and self.selected_sound(self.category) is not None)
        for widget in (*self.tabs.values(), *self.step_buttons, self.search, self.library, *self.preview_buttons.values(), self.target_view,
                       self.osk_mode, self.osk_direction, self.skin_name, *self.export_modes.values(), self.unbind_decorations,
                       self.unbind_note_effect, self.animate_sides, self.hit_explosions, self.stage_lights,
                       self.native_health, self.djmax_8k_lr, self.note_palette,
                       *self.decorations.values()):
            widget.setEnabled(ready and not blocked)
        self.note_scale.setEnabled(ready and not blocked and bool(selection.get("note")))
        if selection.get("note") == CUSTOM_NOTE:
            self.target_view.setEnabled(False)
            self.target_view.setToolTip("自定义音符在 OSK 预览中显示。")
        else:
            self.target_view.setToolTip("")
        self.export.setText("导出 .osk…" if modes else "请选择导出键数")
        self.export.setEnabled(ready and self.job is None and bool(any(selection.values()) and modes))
        can_demo = ready and not self.stage.pending and bool(self.stage.demo_cues)
        self.demo.setEnabled(can_demo)
        self.scroll_speed.setEnabled(can_demo)
        demonstrating = self.demo.isChecked()
        osk_view = self.target_view.isChecked()
        practicing = self.stage.practice_audio is not None
        can_practice = (osk_view and ready and not blocked and not self.stage.pending and self.stage.skin is not None
                        and self.stage.mode in self.stage.skin.notes)
        self.osk_practice.setEnabled(can_practice)
        self.osk_practice.setText("结束试玩" if practicing else "重新试玩" if self.stage.practice is not None else "试玩")
        self.osk_reference.setEnabled(can_practice and not practicing)
        self.osk_speed.setEnabled(can_practice)
        self.effect.setVisible(not demonstrating and not practicing)
        self.demo_profile.setVisible(demonstrating)
        self.demo_profile.setEnabled(can_demo)
        self.effect.setEnabled(ready and not demonstrating and not self.stage.pending and self.stage.skin is not None
                               and bool(self.stage.source or self.stage.skin.coolbomb or self.stage.skin.combo_digits
                                        or self.stage.skin.judgement_animations))
        self.fever.setEnabled(ready and not demonstrating and not self.stage.pending and bool(self.stage.source))
        self.fever.setVisible(not demonstrating and not osk_view)
        self.pause_demo.setVisible(demonstrating)
        resuming = self.stage.resume_clock.isValid()
        finish = self.stage.demo_finished
        opening = self.stage.demo_opening
        self.pause_demo.setEnabled(can_demo and not resuming and not opening and (self.stage.demo_result is None or finish))
        caption = ("重播" if finish else "开场中" if opening else "收尾中" if self.stage.demo_result else
                   "继续中" if resuming else "继续" if self.stage.pause_at is not None else "暂停")
        self.pause_demo.setText(caption)
        level = self.stage.fever_level
        caption = {0:"Fever",6:"Fever ×5 闪烁"}.get(level,f"Fever ×{level}")
        if self.demo.isChecked() and not level:
            caption = "Fever 自动"
        self.fever.setText(caption)
        self.fever.setChecked(bool(level))
        self.source_display.setEnabled(ready and bool(self.stage.source))
        self.key_beam.setEnabled(ready and bool(self.stage.source))
        has_timing = bool(self.stage.source and self.stage.source.timing_hud)
        self.timing_controls.setEnabled(ready and has_timing)
        self.background_controls.setVisible(bool(self.stage.source))
        self.bga_level.setEnabled(can_demo and (not self.demo_resources_requested or bool(self.stage.source.background)))
        self.gear_opacity.setEnabled(ready and bool(self.stage.source and self.stage.source.gear))
        self.update_hud_controls()
        self.key_guide.setEnabled(can_demo and (not self.demo_resources_requested
                                              or bool(self.stage.source.opening and self.stage.source.opening.key_guide)))
        self.fog.setEnabled(ready and not self.stage.pending and bool(self.stage.source and self.stage.source.gear
                                                                     and self.stage.source.gear.fog))

    def closeEvent(self, event):
        if self.job is not None and not self.job.done():
            self.status.setText("当前操作即将完成。")
            event.ignore()
            return
        self.scheduled.stop()
        self.poller.stop()
        self.thumbnail_timer.stop()
        if self.thumbnail_reader is not None:
            self.thumbnail_worker.submit(self.thumbnail_reader.close)
        self.thumbnail_worker.shutdown(wait=False)
        if self.job is not None and self.job_kind == "scan":
            try:
                _, unused, _ = self.job.result()
                unused.close()
            except Exception:
                pass
        if self.converter is not None:
            self.converter.close()
        self.stage.close_background_video()
        self.stage.close_failure_video()
        self.stage.stop_practice()
        self.sound_player.close()
        self.worker.shutdown(wait=False, cancel_futures=True)
        event.accept()


def run(path=None):
    app = QApplication([])
    app.setApplicationName("DJMAX Skin Studio")
    app.setApplicationVersion(VERSION)
    app.setStyle("Fusion")
    font = QFont()
    font.setFamilies(["Noto Sans CJK SC", "Microsoft YaHei UI", "Segoe UI", "sans-serif"])
    app.setFont(font)
    app.setStyleSheet(STYLE)
    window = Studio(path)
    window.show()
    return app.exec()
