"""Cross-platform skin library, live preview, and export window."""

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from queue import Empty, SimpleQueue

from PySide6.QtCore import QStandardPaths, Qt, QTimer
from PySide6.QtGui import QFont, QKeySequence, QShortcut
from PySide6.QtWidgets import (
    QApplication, QButtonGroup, QComboBox, QFileDialog, QFrame, QHBoxLayout, QLabel, QLineEdit,
    QListWidget, QListWidgetItem, QMainWindow, QMessageBox, QPushButton, QSizePolicy, QVBoxLayout, QWidget,
)

from app import DEFAULT_NAME
from catalog import CATEGORIES
from converter import DECORATION_SLOTS, DEFAULTS, FOLLOW_GEAR, MODES, Converter, write_skin
from stage import PreviewStage
from steam import manual_installation, steam_installation

NONE = "使用 osu! 默认"
NAME_PREFIXES = {"note": "Note", "gear": "Gear", "judgement": "Judgement", "coolbomb": "Coolbomb"}

STYLE = """
QMainWindow, QDialog { background: #0e121b; }
QWidget { color: #d9e4f6; font-size: 13px; }
QLabel#title { font-size: 29px; font-weight: 700; color: #f4f8ff; }
QLabel#subtle { color: #93a3bd; }
QLabel#section { font-size: 16px; font-weight: 650; color: #eff5ff; }
QLabel#caption { color: #91a0ba; font-size: 12px; }
QLabel#chosen { color: #def4f1; font-weight: 600; }
QLabel#sourcePath { color: #a4b3cd; font-size: 12px; }
QLabel#sourceState { color: #7eedcc; font-weight: 650; }
QLabel#sourceState[connected=false] { color: #ffcb8b; }
QFrame#card { background: #151c2a; border: 1px solid #28334a; border-radius: 14px; }
QFrame#connection { background: #131c28; border: 1px solid #26364a; border-radius: 11px; }
QFrame#line { background: #28334a; min-height: 1px; max-height: 1px; }
QPushButton {
    background: #222e43; color: #dce7f9; border: 1px solid #33445e;
    padding: 7px 12px; border-radius: 7px; font-weight: 600; min-height: 16px;
}
QPushButton:hover { background: #2b3c55; border-color: #5a7393; }
QPushButton:focus { border-color: #7eedcc; }
QPushButton:disabled { background: #1a2231; border-color: #28364b; color: #75839c; }
QPushButton#compact { padding: 5px 8px; font-size: 12px; }
QPushButton:checked { color: #8df6d4; background: #243c3f; border-color: #4d847c; }
QPushButton#export {
    background: #7eedcc; color: #101e27; border: 1px solid #91f6d9;
    font-size: 14px; padding: 11px 12px;
}
QPushButton#export:hover { background: #a7f8df; }
QPushButton#export:disabled { background: #284049; color: #a0b4bc; border-color: #38585f; }
QLineEdit {
    background: #101724; color: #edf5ff; border: 1px solid #34435e;
    border-radius: 7px; padding: 9px; selection-background-color: #426065;
}
QLineEdit:focus { border-color: #76d7c3; }
QComboBox {
    background: #101724; border: 1px solid #34435e; border-radius: 7px; padding: 5px 8px;
    min-height: 18px;
}
QComboBox:hover, QComboBox:focus { border-color: #76d7c3; }
QComboBox QAbstractItemView { background: #151c2a; color: #edf5ff; selection-background-color: #253d42; }
QListWidget { background: #101724; border: 1px solid #28344b; border-radius: 8px; outline: 0; padding: 3px; }
QListWidget::item { padding: 8px 11px; border: 1px solid transparent; border-radius: 6px; }
QListWidget::item:hover { background: #1e2a3d; }
QListWidget::item:selected { background: #253d42; border-color: #447c75; color: #a3f7de; }
QScrollBar:vertical { background: transparent; width: 9px; margin: 3px 2px 3px 0; }
QScrollBar::handle:vertical { background: #405573; min-height: 24px; border-radius: 3px; }
QScrollBar::add-line, QScrollBar::sub-line { height: 0; }
QScrollBar::add-page, QScrollBar::sub-page { background: transparent; }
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
    if name is None:
        return NONE
    return name.removeprefix(NAME_PREFIXES[category]) or name


class Studio(QMainWindow):
    def __init__(self, path=None):
        super().__init__()
        self.setWindowTitle("DJMAX 皮肤工作台")
        self.resize(1312, 760)
        self.setMinimumSize(1020, 660)
        self.worker = ThreadPoolExecutor(max_workers=1)
        self.messages = SimpleQueue()
        self.job = None
        self.job_kind = None
        self.converter = None
        self.installation = None
        self.selection = {}
        self.category = "note"
        self.skin = None
        self.skin_options = None
        self.preview_pending = False

        self.scheduled = QTimer(self)
        self.scheduled.setSingleShot(True)
        self.scheduled.timeout.connect(self.begin_preview)
        self.poller = QTimer(self)
        self.poller.setInterval(55)
        self.poller.timeout.connect(self.poll)
        self.make_window()
        self.update_controls()
        QTimer.singleShot(0, lambda: self.locate(path))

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
        self.scan = QPushButton("自动定位")
        self.scan.clicked.connect(lambda: self.locate())
        self.browse = QPushButton("选择目录…")
        self.browse.clicked.connect(self.pick_directory)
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
        left = self.make_library()
        right = self.make_export()
        workspace.addWidget(left)
        workspace.addWidget(self.make_preview(), 1)
        workspace.addWidget(right)
        layout.addLayout(workspace, 1)
        self.status = label("正在读取 Steam 配置…", "caption")
        self.status.setWordWrap(True)
        layout.addWidget(self.status)
        self.find_shortcut = QShortcut(QKeySequence("Ctrl+F"), self)
        self.find_shortcut.activated.connect(self.search.setFocus)

    def make_library(self):
        panel = QFrame()
        panel.setObjectName("card")
        panel.setFixedWidth(256)
        column = QVBoxLayout(panel)
        column.setContentsMargins(13, 15, 13, 12)
        column.setSpacing(10)
        column.addWidget(label("皮肤库", "section"))
        tabs = QHBoxLayout()
        tabs.setSpacing(4)
        self.categories = QButtonGroup(self)
        self.tabs = {}
        for category, title in CATEGORIES.items():
            button = QPushButton(title)
            button.setObjectName("compact")
            button.setCheckable(True)
            button.toggled.connect(lambda checked, key=category: self.set_category(key) if checked else None)
            self.tabs[category] = button
            self.categories.addButton(button)
            tabs.addWidget(button)
        column.addLayout(tabs)

        self.search = QLineEdit()
        self.search.setPlaceholderText("搜索皮肤名称")
        self.search.setClearButtonEnabled(True)
        self.search.textChanged.connect(self.refresh_list)
        column.addWidget(self.search)
        self.library = QListWidget()
        self.library.setSpacing(2)
        self.library.currentItemChanged.connect(self.select_item)
        column.addWidget(self.library, 1)
        self.library_count = label("", "caption")
        column.addWidget(self.library_count)
        return panel

    def make_preview(self):
        panel = QFrame()
        panel.setObjectName("card")
        column = QVBoxLayout(panel)
        column.setContentsMargins(15, 15, 15, 14)
        column.setSpacing(10)
        title_row = QHBoxLayout()
        title_row.addWidget(label("素材预览", "section"))
        title_row.addStretch()
        self.stage = PreviewStage()
        self.effect = QPushButton("播放击键特效")
        self.effect.clicked.connect(self.stage.play)
        title_row.addWidget(self.effect)
        column.addLayout(title_row)

        modes = QHBoxLayout()
        self.preview_buttons = {}
        self.preview_modes = QButtonGroup(self)
        for mode in MODES:
            button = QPushButton(f"{mode}K")
            button.setObjectName("compact")
            button.setCheckable(True)
            button.toggled.connect(lambda checked, value=mode: self.set_preview_mode(value) if checked else None)
            modes.addWidget(button)
            self.preview_modes.addButton(button)
            self.preview_buttons[mode] = button
        self.preview_buttons[4].setChecked(True)
        modes.addStretch()
        column.addLayout(modes)
        column.addWidget(self.stage, 1)
        return panel

    def make_export(self):
        panel = QFrame()
        panel.setObjectName("card")
        panel.setFixedWidth(257)
        column = QVBoxLayout(panel)
        column.setContentsMargins(15, 15, 15, 14)
        column.setSpacing(10)
        column.addWidget(label("导出设置", "section"))
        self.summaries = {}
        for key, title in CATEGORIES.items():
            row = QHBoxLayout()
            row.addWidget(label(title, "caption"))
            row.addStretch()
            value = label(NONE, "chosen")
            self.summaries[key] = value
            row.addWidget(value)
            column.addLayout(row)
        column.addWidget(line())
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
        column.addWidget(line())
        column.addWidget(label("皮肤名称", "caption"))
        self.skin_name = QLineEdit(DEFAULT_NAME)
        self.skin_name.setMaxLength(90)
        column.addWidget(self.skin_name)
        column.addWidget(label("导出键数", "caption"))
        mode_row = QHBoxLayout()
        mode_row.setSpacing(5)
        self.export_modes = {}
        for mode in MODES:
            button = QPushButton(f"{mode}K")
            button.setObjectName("compact")
            button.setCheckable(True)
            button.setChecked(True)
            button.toggled.connect(self.queue_preview)
            mode_row.addWidget(button)
            self.export_modes[mode] = button
        column.addLayout(mode_row)
        self.export_note = label("", "caption")
        self.export_note.setWordWrap(True)
        column.addWidget(self.export_note)
        column.addStretch()
        self.export = QPushButton("导出 .osk…")
        self.export.setObjectName("export")
        self.export.clicked.connect(self.save)
        column.addWidget(self.export)
        self.save_shortcut = QShortcut(QKeySequence.StandardKey.Save, self)
        self.save_shortcut.activated.connect(lambda: self.save() if self.export.isEnabled() else None)
        return panel

    def locate(self, path=None):
        if self.job is not None:
            return
        self.scheduled.stop()
        self.status.setText("正在从 Steam 库配置和安装清单定位游戏…")

        def load():
            install = manual_installation(path) if path else steam_installation()
            if install is None:
                raise FileNotFoundError("Steam 配置里没有找到 DJMAX 的完整安装。请检查 Steam 库所在的磁盘，或选择游戏目录。")
            return install, Converter(install.aa)

        self.submit("scan", load)

    def pick_directory(self):
        current = str(self.installation.game_directory) if self.installation else str(Path.home())
        folder = QFileDialog.getExistingDirectory(self, "选择游戏、aa 资源或 Steam 安装目录", current)
        if folder:
            self.locate(folder)

    def connected(self, install, converter):
        if self.converter:
            self.converter.close()
        self.converter = converter
        self.installation = install
        self.skin = self.skin_options = None
        self.stage.set_skin(None, 4)
        self.stage.placeholder = "正在读取所选皮肤"
        self.source.setText("已通过 Steam 定位" if install.manifest else "已连接本地安装")
        self.source.setProperty("connected", True)
        self.source.style().unpolish(self.source)
        self.source.style().polish(self.source)
        self.install_path.setText(str(install.game_directory))
        self.install_path.setToolTip(str(install.game_directory) + "\n" + str(install.manifest or install.aa))
        self.selection = {
            category: next((item.name for item in items if item.name == DEFAULTS[category]),
                           items[0].name if items else None)
            for category, items in converter.catalog.items()
        }
        for choose in self.decorations.values():
            selected = choose.currentData() if choose.count() else FOLLOW_GEAR
            choose.blockSignals(True)
            choose.clear()
            choose.addItem("跟随 Gear", FOLLOW_GEAR)
            choose.addItem(NONE, None)
            for entry in converter.catalog["gear"]:
                choose.addItem(display_name("gear", entry.name), entry.name)
            choose.setCurrentIndex(max(0, choose.findData(selected)))
            choose.blockSignals(False)
        self.tabs[self.category].setChecked(True)
        self.refresh_list()
        self.queue_preview()

    def set_category(self, category):
        self.category = category
        self.search.clear()
        self.refresh_list()

    def refresh_list(self):
        if self.converter is None:
            return
        query = self.search.text().strip().casefold()
        options = self.converter.catalog[self.category]
        shown = [entry for entry in options if query in entry.name.casefold()]
        current = self.selection.get(self.category)
        self.library.blockSignals(True)
        self.library.clear()
        if not query or query in NONE.casefold():
            item = QListWidgetItem(NONE)
            self.library.addItem(item)
            if current is None:
                self.library.setCurrentItem(item)
        for entry in shown:
            item = QListWidgetItem(display_name(self.category, entry.name))
            item.setData(Qt.ItemDataRole.UserRole, entry.name)
            item.setToolTip(entry.address)
            self.library.addItem(item)
            if entry.name == current:
                self.library.setCurrentItem(item)
        if self.library.currentItem():
            self.library.scrollToItem(self.library.currentItem())
        self.library.blockSignals(False)
        self.library_count.setText(f"{len(shown)} / {len(options)} 个组件" if query else f"{len(options)} 个组件")

    def select_item(self, current, _previous):
        if current is None:
            return
        self.selection[self.category] = current.data(Qt.ItemDataRole.UserRole)
        self.queue_preview()

    def set_preview_mode(self, mode):
        self.stage.mode = mode
        self.stage.update()
        self.queue_preview()

    def toggle_decoration_binding(self, unbound):
        self.decoration_options.setVisible(unbound)
        self.queue_preview()

    def options(self):
        selection = {key: value for key, value in self.selection.items() if value}
        if self.unbind_decorations.isChecked():
            for slot, choice in self.decorations.items():
                value = choice.currentData()
                if value != FOLLOW_GEAR:
                    selection[slot] = value
        return selection, tuple(mode for mode, button in self.export_modes.items() if button.isChecked())

    def queue_preview(self):
        if self.converter is None:
            return
        for key, value in self.selection.items():
            summary = self.summaries[key]
            title = display_name(key, value)
            summary.setText(summary.fontMetrics().elidedText(title, Qt.TextElideMode.ElideRight, 138))
            summary.setToolTip(value or NONE)
        current, enabled = self.options()
        self.export_note.setText("" if enabled else "请至少选择一种键数")
        self.export_note.setVisible(not enabled)
        self.preview_pending = any(current.values())
        if self.preview_pending:
            self.stage.pending = True
            self.stage.update()
            self.scheduled.start(150)
        else:
            self.scheduled.stop()
            self.stage.set_skin(None, self.stage.mode)
            self.stage.placeholder = "从皮肤库选择组件"
            self.stage.pending = False
            self.status.setText("请选择至少一个要导出的组件。")
        self.update_controls()

    def begin_preview(self):
        if self.job is not None or not self.preview_pending or self.converter is None:
            return
        self.preview_pending = False
        preview_options = self.preview_options()
        if self.skin_options == preview_options:
            self.show_preview(self.skin)
            self.update_controls()
            return
        converter = self.converter
        self.submit("preview", lambda: (preview_options,
                    converter.prepare(*preview_options, self.messages.put)))

    def preview_options(self):
        selection, modes = self.options()
        return selection, tuple(sorted({self.stage.mode, *modes}))

    def show_preview(self, skin):
        self.stage.pending = False
        self.stage.set_skin(skin, self.stage.mode)
        self.status.setText(f"预览就绪 · {len(skin.images)} 张素材图")

    def save(self):
        selection, modes = self.options()
        if not any(selection.values()) or not modes or self.converter is None or self.job is not None:
            return
        name = self.skin_name.text().strip() or DEFAULT_NAME
        file_name = "".join("_" if char in '/\\:*?"<>|' else char for char in name).rstrip(". ") or DEFAULT_NAME
        downloads = QStandardPaths.writableLocation(QStandardPaths.StandardLocation.DownloadLocation)
        folder = Path(downloads) if downloads and Path(downloads).is_dir() else Path.home()
        target, _ = QFileDialog.getSaveFileName(
            self, "导出 osu!mania 皮肤", str(folder / (file_name + ".osk")), "osu! 皮肤包 (*.osk)",
            options=QFileDialog.Option.DontConfirmOverwrite,
        )
        if not target:
            return

        def export():
            skin = self.skin if self.skin_options == (selection, modes) else None
            if skin is None:
                skin = self.converter.prepare(selection, modes, self.messages.put)
            self.messages.put("正在写入 .osk")
            return write_skin(skin, target, name), skin.warnings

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
            self.stage.pending = False
            self.stage.update()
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
                self.skin_options, self.skin = result
                if self.skin_options == self.preview_options():
                    self.preview_pending = False
                    self.show_preview(self.skin)
            else:
                path, warnings = result
                self.status.setText("  ".join((f"已导出 {path}", *warnings)))
        self.update_controls()
        if self.preview_pending:
            self.scheduled.start(120)

    def update_controls(self):
        blocked = self.job_kind in ("scan", "export")
        ready = self.converter is not None
        selection, modes = self.options()
        self.scan.setEnabled(self.job is None)
        self.browse.setEnabled(self.job is None)
        for widget in (*self.tabs.values(), self.search, self.library, *self.preview_buttons.values(),
                       self.skin_name, *self.export_modes.values(), self.unbind_decorations,
                       *self.decorations.values()):
            widget.setEnabled(ready and not blocked)
        self.export.setEnabled(ready and self.job is None and bool(any(selection.values()) and modes))
        self.effect.setEnabled(ready and not self.stage.pending and self.stage.skin is not None
                               and self.stage.skin.coolbomb is not None)

    def closeEvent(self, event):
        if self.job is not None and not self.job.done():
            self.status.setText("当前操作即将完成。")
            event.ignore()
            return
        self.scheduled.stop()
        self.poller.stop()
        if self.job is not None and self.job_kind == "scan":
            try:
                _, unused = self.job.result()
                unused.close()
            except Exception:
                pass
        if self.converter is not None:
            self.converter.close()
        self.worker.shutdown(wait=False, cancel_futures=True)
        event.accept()


def run(path=None):
    app = QApplication([])
    app.setApplicationName("DJMAX Skin Studio")
    app.setStyle("Fusion")
    font = QFont()
    font.setFamilies(["Noto Sans CJK SC", "Microsoft YaHei UI", "Segoe UI", "sans-serif"])
    app.setFont(font)
    app.setStyleSheet(STYLE)
    window = Studio(path)
    window.show()
    return app.exec()
