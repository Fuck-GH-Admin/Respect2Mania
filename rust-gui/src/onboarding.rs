use crate::{locale::tr, theme};
use eframe::egui::{
    self, Color32, Context, Id, Key, LayerId, Modifiers, Order, Pos2, Rect, Response, Stroke,
    StrokeKind, Vec2,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Locate,
    Library,
    Preview,
    Modes,
    Export,
}

impl Step {
    const ALL: [Self; 5] = [
        Self::Locate,
        Self::Library,
        Self::Preview,
        Self::Modes,
        Self::Export,
    ];

    fn copy(self) -> (&'static str, &'static str) {
        match self {
            Self::Locate => (
                tr("Find DJMAX", "定位 DJMAX"),
                tr(
                    "Check the detected DJMAX folder. Use Auto detect to look again, or Choose folder to select the DJMAX, aa or Steam directory.",
                    "确认检测到的游戏目录。点「自动定位」重新查找，或点「选择目录」手动选择 DJMAX、aa 或 Steam 目录。",
                ),
            ),
            Self::Library => (
                tr("Choose skin components", "挑选皮肤组件"),
                tr(
                    "Open Notes, Gear, Judgement or Combo. Click a thumbnail to use its artwork.",
                    "切换音符、Gear、判定或连击列表，点击想要的缩略图即可换用这套素材。",
                ),
            ),
            Self::Preview => (
                tr("Check the layout", "查看预览"),
                tr(
                    "Switch between OSK preview for osu!mania and DJMAX preview for the original artwork.",
                    "点「OSK 预览」检查 osu!mania 的布局，点「DJMAX 原版预览」查看原版舞台。",
                ),
            ),
            Self::Modes => (
                tr("Choose key counts", "选择导出键数"),
                tr(
                    "Tick the key counts that the exported skin should support. You can include more than one.",
                    "勾选皮肤要支持的键数，可以同时选择多个。",
                ),
            ),
            Self::Export => (
                tr("Save the skin", "保存皮肤"),
                tr(
                    "Click Export skin .osk, choose a destination and save. Open the saved .osk in osu!.",
                    "点「导出皮肤 .osk」，选择保存位置。完成后用 osu! 打开生成的文件。",
                ),
            ),
        }
    }
}

pub fn allows(current: Option<Step>, target: Step) -> bool {
    current.is_none_or(|step| step == target)
}

pub struct Anchors {
    pub locate: Rect,
    pub library: Rect,
    pub preview: Option<Rect>,
    pub modes: Rect,
    pub export: Rect,
}

impl Anchors {
    fn target(&self, step: Step) -> Option<Rect> {
        match step {
            Step::Locate => Some(self.locate),
            Step::Library => Some(self.library),
            Step::Preview => self.preview,
            Step::Modes => Some(self.modes),
            Step::Export => Some(self.export),
        }
    }
}

pub struct Guide {
    marker: Option<PathBuf>,
    index: Option<usize>,
    focus_next: bool,
    restore_focus: bool,
    card_height: f32,
}

impl Guide {
    pub fn new(enabled: bool) -> Self {
        let marker = enabled.then(config_marker).flatten();
        let show = enabled && marker.as_ref().is_none_or(|path| !path.is_file());
        Self {
            marker,
            index: show.then_some(0),
            focus_next: show,
            restore_focus: false,
            card_height: 178.0,
        }
    }

    pub fn step(&self) -> Option<Step> {
        self.index.map(|index| Step::ALL[index])
    }

    pub fn start(&mut self, ctx: &Context) {
        self.index = Some(0);
        self.focus_next = true;
        ctx.memory_mut(|memory| memory.close_popup());
        ctx.request_repaint();
    }

    pub fn keyboard(&mut self, ctx: &Context) -> Option<io::Result<()>> {
        if self.index.is_some()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            Some(self.finish(ctx))
        } else {
            None
        }
    }

    pub fn restore_focus(&mut self, button: &Response) {
        if std::mem::take(&mut self.restore_focus) {
            button.request_focus();
        }
    }

    pub fn show(&mut self, ctx: &Context, anchors: Anchors) -> Option<io::Result<()>> {
        let index = self.index?;
        let step = Step::ALL[index];
        let screen = ctx.screen_rect();
        let target = anchors
            .target(step)
            .map_or(Rect::NOTHING, |bounds| bounds.expand(4.0).intersect(screen));
        let scrim = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("guide scrim")));
        for rect in outside(screen, target) {
            scrim.rect_filled(rect, 0.0, Color32::from_black_alpha(145));
        }
        if target.is_positive() {
            scrim.rect_stroke(
                target,
                8.0,
                Stroke::new(2.0_f32, theme::PRIMARY),
                StrokeKind::Inside,
            );
        }

        let bounds = screen.shrink(14.0);
        let size = egui::vec2(360.0_f32.min(bounds.width()), self.card_height);
        let position = card_position(bounds, target, size);
        let (title, copy) = step.copy();
        let last = index + 1 == Step::ALL.len();
        let focused = ctx.memory(|memory| memory.focused());
        let tab = ctx.input_mut(|input| {
            if input.consume_key(Modifiers::SHIFT, Key::Tab) {
                Some(-1)
            } else {
                input.consume_key(Modifiers::NONE, Key::Tab).then_some(1)
            }
        });
        let card = egui::Area::new(Id::new("first-run guide card"))
            .order(Order::Tooltip)
            .movable(false)
            .fade_in(false)
            .fixed_pos(position)
            .default_size(size)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::SURFACE_CONTAINER)
                    .stroke(Stroke::new(1.0_f32, theme::OUTLINE))
                    .corner_radius(20)
                    .inner_margin(16)
                    .show(ui, |ui| {
                        ui.set_width(size.x - 34.0);
                        ui.small(format!("{} / {}", index + 1, Step::ALL.len()));
                        ui.heading(title);
                        ui.label(copy);
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let skip = ui.button(tr("Skip", "跳过"));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let next = ui.add(theme::action(if last {
                                    tr("Finish", "完成")
                                } else {
                                    tr("Next", "下一步")
                                }));
                                let previous = ui.add_enabled(
                                    index > 0,
                                    egui::Button::new(tr("Back", "上一步")),
                                );
                                (skip, previous, next)
                            })
                            .inner
                        })
                        .inner
                    })
                    .inner
            });
        let (skip, previous, next) = card.inner;
        if (self.card_height - card.response.rect.height()).abs() > 0.5 {
            self.card_height = card.response.rect.height();
            ctx.request_repaint();
        }
        let buttons: Vec<_> = [&skip, &previous, &next]
            .into_iter()
            .filter(|button| button.enabled())
            .collect();
        if std::mem::take(&mut self.focus_next) {
            next.request_focus();
        } else if let Some(increment) = tab {
            let selected = buttons.iter().position(|button| Some(button.id) == focused);
            let index = selected.map_or_else(
                || if increment == 1 { 0 } else { buttons.len() - 1 },
                |index| (index as i32 + increment).rem_euclid(buttons.len() as i32) as usize,
            );
            buttons[index].request_focus();
        }
        for button in buttons {
            ctx.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    button.id,
                    egui::EventFilter {
                        tab: true,
                        escape: true,
                        ..Default::default()
                    },
                )
            });
            if button.has_focus() {
                ctx.layer_painter(card.response.layer_id).rect_stroke(
                    button.rect.expand(2.0),
                    14.0,
                    Stroke::new(1.0_f32, theme::ON_SURFACE),
                    StrokeKind::Outside,
                );
            }
        }

        if skip.clicked() || (next.clicked() && last) {
            return Some(self.finish(ctx));
        }
        if next.clicked() || previous.clicked() {
            self.index = Some(if previous.clicked() {
                index - 1
            } else {
                index + 1
            });
            self.focus_next = true;
            ctx.request_repaint();
        }
        None
    }

    fn finish(&mut self, ctx: &Context) -> io::Result<()> {
        self.index = None;
        self.restore_focus = true;
        ctx.request_repaint();
        self.marker.as_deref().map_or(Ok(()), save_marker)
    }
}

fn config_marker() -> Option<PathBuf> {
    let absolute_env = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = if cfg!(windows) {
        absolute_env("APPDATA").or_else(|| absolute_env("LOCALAPPDATA"))
    } else if cfg!(target_os = "macos") {
        absolute_env("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        absolute_env("XDG_CONFIG_HOME")
            .or_else(|| absolute_env("HOME").map(|home| home.join(".config")))
    };
    base.map(|base| base.join("Respect2Mania/onboarding-seen"))
}

fn save_marker(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_file() => Ok(()),
        Err(error) => Err(error),
    }
}

fn outside(screen: Rect, target: Rect) -> Vec<Rect> {
    if !target.is_positive() {
        return vec![screen];
    }
    let middle_left = egui::pos2(screen.left(), target.top());
    let middle_right = egui::pos2(screen.right(), target.bottom());
    [
        Rect::from_min_max(screen.min, egui::pos2(screen.right(), target.top())),
        Rect::from_min_max(egui::pos2(screen.left(), target.bottom()), screen.max),
        Rect::from_min_max(middle_left, egui::pos2(target.left(), target.bottom())),
        Rect::from_min_max(egui::pos2(target.right(), target.top()), middle_right),
    ]
    .into_iter()
    .filter(Rect::is_positive)
    .collect()
}

fn card_position(bounds: Rect, target: Rect, size: Vec2) -> Pos2 {
    if !target.is_positive() {
        return bounds.center() - size / 2.0;
    }
    let gap = 18.0;
    let center = target.center() - size / 2.0;
    [
        egui::pos2(target.right() + gap, center.y),
        egui::pos2(target.left() - gap - size.x, center.y),
        egui::pos2(center.x, target.bottom() + gap),
        egui::pos2(center.x, target.top() - gap - size.y),
    ]
    .into_iter()
    .map(|position| position.clamp(bounds.min, (bounds.max - size).max(bounds.min)))
    .min_by(|&a, &b| {
        let overlap = |position| {
            let size = Rect::from_min_size(position, size)
                .intersect(target)
                .size()
                .max(Vec2::ZERO);
            size.x * size.y
        };
        overlap(a).total_cmp(&overlap(b))
    })
    .unwrap_or(bounds.min)
}
