import os
from unittest import TestCase

from PySide6.QtCore import QPoint, QRect
from PySide6.QtWidgets import QApplication, QPushButton, QWidget

from onboarding import GuideStep, Onboarding


class OnboardingTest(TestCase):
    @classmethod
    def setUpClass(cls):
        os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
        cls.app = QApplication.instance() or QApplication([])

    def test_navigation_keeps_the_callout_clear_of_each_highlight(self):
        host = QWidget()
        self.addCleanup(host.close)
        host.resize(1020, 660)
        targets = [QPushButton(str(index), host) for index in range(3)]
        for widget, position in zip(targets, ((890, 30), (24, 180), (860, 570))):
            widget.setGeometry(*position, 110, 30)
        steps = tuple(GuideStep(widget.text(), "操作说明", (widget,)) for widget in targets)
        guide = Onboarding(host, steps)
        completed = []
        guide.finished.connect(lambda: completed.append(True))
        host.show()
        self.app.processEvents()
        guide.start()

        for index, widget in enumerate(targets):
            with self.subTest(index=index):
                self.assertEqual(guide.target_rect, widget.geometry())
                self.assertFalse(guide.mask().contains(widget.geometry().center()))
                self.assertFalse(guide.card.geometry().intersects(widget.geometry()))
                self.assertEqual(guide.progress.text(), f"{index + 1} / {len(targets)}")
                self.assertEqual(guide.back.isEnabled(), bool(index))
                guide.advance()
        self.assertEqual(completed, [True])
        self.assertFalse(guide.isVisible())

        guide.start()
        guide.advance()
        targets[1].move(QPoint(80, 100))
        self.app.processEvents()
        self.assertEqual(guide.target_rect, QRect(80, 100, 110, 30))
        guide.previous()
        self.assertEqual(guide.target_rect, targets[0].geometry())
        guide.skip.click()
        self.assertFalse(guide.isVisible())
        self.assertEqual(completed, [True, True])
