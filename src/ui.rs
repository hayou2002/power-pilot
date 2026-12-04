use std::fs;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Layout, Margin, Pos2, Rect, RichText, Sense, Shape, Stroke, Vec2,
};
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::ai;
use crate::config::{self, Config, PROFILE_KEYS};
use crate::engine::{Command, EngineHandle, Snapshot};
use crate::install;
use crate::rules;
use crate::win;

const NAVY: Color32 = Color32::from_rgb(14, 26, 43);
const BG: Color32 = Color32::from_rgb(244, 246, 248);
const CARD: Color32 = Color32::WHITE;
const BORDER: Color32 = Color32::from_rgb(226, 232, 240);
const TEXT: Color32 = Color32::from_rgb(15, 23, 42);
const MUTED: Color32 = Color32::from_rgb(100, 116, 139);
const SIDE_TEXT: Color32 = Color32::from_rgb(231, 238, 247);
const SIDE_MUTED: Color32 = Color32::from_rgb(143, 163, 186);
const TEAL: Color32 = Color32::from_rgb(45, 212, 191);
const BLUE: Color32 = Color32::from_rgb(37, 99, 235);
const GREEN: Color32 = Color32::from_rgb(14, 159, 110);
const ORANGE: Color32 = Color32::from_rgb(249, 115, 22);
const SOFT_GREEN: Color32 = Color32::from_rgb(230, 246, 240);
const TRACK: Color32 = Color32::from_rgb(232, 238, 246);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Modes,
    Auto,
    Scenes,
    Files,
    Ai,
}

#[derive(Clone, Copy)]
enum NavIcon {
    Home,
    Sliders,
    Gear,
    Clock,
    Folder,
    Spark,
}

struct MenuHandles {
    status: MenuItem,
    auto: CheckMenuItem,
    eco: CheckMenuItem,
    balanced: CheckMenuItem,
    performance: CheckMenuItem,
    lock30: MenuId,
    lock60: MenuId,
    lock120: MenuId,
    pause: CheckMenuItem,
    startup: CheckMenuItem,
    exit: MenuId,
}

struct App {
    engine: EngineHandle,
    snapshot: Snapshot,
    draft: Config,
    dirty: bool,
    tab: Tab,
    tray: TrayIcon,
    menu: MenuHandles,
    allow_exit: bool,
    last_icon: String,
    pending_export: Option<Receiver<std::result::Result<Vec<String>, String>>>,
    pending_recal: Option<Receiver<std::result::Result<(), String>>>,
    pending_import: Option<Receiver<std::result::Result<String, String>>>,
    toast: Option<(String, Instant)>,
    startup_enabled: bool,
    startup_checked_at: Instant,
    import_slot: String,
    ai_text: String,
    ai_message: Option<(String, bool)>,
    editing_profile: Option<String>,
}

fn profile_color(key: &str) -> Color32 {
    match key {
        "eco" => GREEN,
        "balanced" => BLUE,
        "performance" => ORANGE,
        _ => Color32::from_rgb(148, 163, 184),
    }
}

fn boost_label(value: u32) -> &'static str {
    match value {
        0 => "关闭",
        1 => "开启",
        2 => "激进",
        3 => "高效开启",
        _ => "高效激进",
    }
}

fn cooling_label(value: u32) -> &'static str {
    if value == 0 { "被动（更安静）" } else { "主动（更凉）" }
}

fn tab_title(tab: Tab) -> &'static str {
    match tab {
        Tab::Overview => "概览",
        Tab::Modes => "方案",
        Tab::Auto => "自动规则",
        Tab::Scenes => "场景与时间",
        Tab::Files => "方案库",
        Tab::Ai => "AI 调教",
    }
}

pub(crate) fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for path in [
        r"C:\Windows\Fonts\Deng.ttf",
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
    ] {
        if let Ok(bytes) = fs::read(path) {
            fonts.font_data.insert(
                "cjk".to_string(),
                Arc::new(FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "cjk".to_string());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("cjk".to_string());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context) {
    install_fonts(ctx);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(7.0, 7.0);
    style.spacing.button_padding = Vec2::new(11.0, 6.0);
    style.visuals = egui::Visuals::light();
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = BG;
    style.visuals.extreme_bg_color = CARD;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    style.visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    style.visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    style.visuals.widgets.active.corner_radius = CornerRadius::same(8);
    style.visuals.selection.bg_fill = Color32::from_rgb(219, 234, 254);
    style.visuals.selection.stroke = Stroke::new(1.0, BLUE);
    ctx.set_style(style);
}

fn draw_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_deg: f32,
    end_deg: f32,
    color: Color32,
    width: f32,
) {
    let segments = 28;
    let points: Vec<Pos2> = (0..=segments)
        .map(|i| {
            let t = i as f32 / segments as f32;
            let angle = (start_deg + (end_deg - start_deg) * t).to_radians();
            center + Vec2::new(angle.cos() * radius, angle.sin() * radius)
        })
        .collect();
    painter.add(Shape::line(points, Stroke::new(width, color)));
}

fn draw_logo(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same((size * 0.24) as u8), NAVY);
    let center = rect.center();
    let radius = size * 0.30;
    draw_arc(painter, center, radius, -170.0, -12.0, TEAL, size * 0.085);
    draw_arc(painter, center, radius, 12.0, 170.0, Color32::from_rgb(96, 165, 250), size * 0.085);
    let bolt = vec![
        Pos2::new(rect.min.x + size * 0.56, rect.min.y + size * 0.17),
        Pos2::new(rect.min.x + size * 0.37, rect.min.y + size * 0.54),
        Pos2::new(rect.min.x + size * 0.50, rect.min.y + size * 0.54),
        Pos2::new(rect.min.x + size * 0.44, rect.min.y + size * 0.83),
        Pos2::new(rect.min.x + size * 0.65, rect.min.y + size * 0.42),
        Pos2::new(rect.min.x + size * 0.52, rect.min.y + size * 0.42),
    ];
    painter.add(Shape::convex_polygon(bolt, Color32::WHITE, Stroke::NONE));
}

fn paint_nav_icon(painter: &egui::Painter, rect: Rect, icon: NavIcon, color: Color32) {
    let s = Stroke::new(1.4, color);
    let c = rect.center();
    match icon {
        NavIcon::Home => {
            painter.add(Shape::line(
                vec![
                    Pos2::new(rect.left(), rect.center().y),
                    Pos2::new(c.x, rect.top()),
                    Pos2::new(rect.right(), rect.center().y),
                ],
                s,
            ));
            painter.add(Shape::line(
                vec![
                    Pos2::new(rect.left() + 2.0, rect.center().y),
                    Pos2::new(rect.left() + 2.0, rect.bottom()),
                    Pos2::new(rect.right() - 2.0, rect.bottom()),
                    Pos2::new(rect.right() - 2.0, rect.center().y),
                ],
                s,
            ));
        }
        NavIcon::Sliders => {
            for (i, y) in [0.25, 0.5, 0.75].iter().enumerate() {
                let y = rect.top() + rect.height() * *y as f32;
                painter.line_segment(
                    [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                    s,
                );
                let x = rect.left() + rect.width() * if i % 2 == 0 { 0.35 } else { 0.65 };
                painter.circle_filled(Pos2::new(x, y), 1.8, color);
            }
        }
        NavIcon::Gear => {
            painter.circle_stroke(c, rect.width() * 0.26, s);
            for i in 0..6 {
                let angle = (i as f32) * std::f32::consts::TAU / 6.0;
                let inner = c + Vec2::new(angle.cos(), angle.sin()) * (rect.width() * 0.30);
                let outer = c + Vec2::new(angle.cos(), angle.sin()) * (rect.width() * 0.44);
                painter.line_segment([inner, outer], s);
            }
        }
        NavIcon::Clock => {
            painter.circle_stroke(c, rect.width() * 0.42, s);
            painter.line_segment([c, Pos2::new(c.x, c.y - rect.height() * 0.24)], s);
            painter.line_segment([c, Pos2::new(c.x + rect.width() * 0.22, c.y)], s);
        }
        NavIcon::Folder => {
            painter.add(Shape::line(
                vec![
                    Pos2::new(rect.left(), rect.bottom()),
                    Pos2::new(rect.left(), rect.top() + 2.0),
                    Pos2::new(rect.left() + rect.width() * 0.38, rect.top() + 2.0),
                    Pos2::new(rect.left() + rect.width() * 0.5, rect.top() + 4.0),
                    Pos2::new(rect.right(), rect.top() + 4.0),
                    Pos2::new(rect.right(), rect.bottom()),
                    Pos2::new(rect.left(), rect.bottom()),
                ],
                s,
            ));
        }
        NavIcon::Spark => {
            painter.circle_stroke(c, rect.width() * 0.14, s);
            for i in 0..8 {
                let angle = (i as f32) * std::f32::consts::TAU / 8.0;
                let inner = c + Vec2::new(angle.cos(), angle.sin()) * (rect.width() * 0.24);
                let outer = c + Vec2::new(angle.cos(), angle.sin()) * (rect.width() * 0.46);
                painter.line_segment([inner, outer], s);
            }
        }
    }
}

fn nav_item(ui: &mut egui::Ui, label: &str, active: bool, icon: NavIcon) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    let painter = ui.painter();
    if active {
        painter.rect_filled(
            rect,
            CornerRadius::same(8),
            Color32::from_rgba_unmultiplied(255, 255, 255, 23),
        );
        painter.rect_filled(
            Rect::from_min_size(rect.min + Vec2::new(0.0, 8.0), Vec2::new(3.0, 18.0)),
            CornerRadius::same(2),
            TEAL,
        );
    }
    let icon_rect = Rect::from_min_size(rect.min + Vec2::new(14.0, 10.0), Vec2::splat(14.0));
    paint_nav_icon(
        painter,
        icon_rect,
        icon,
        if active { Color32::WHITE } else { SIDE_MUTED },
    );
    painter.text(
        Pos2::new(rect.min.x + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(11.5),
        if active { Color32::WHITE } else { SIDE_MUTED },
    );
    response.clicked()
}

fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
        .show(ui, add)
        .inner
}

fn pill(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(9.5).strong().color(fg));
        });
}

fn ring_gauge(ui: &mut egui::Ui, percent: f32, color: Color32) {
    let size = 78.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    let center = rect.center();
    let radius = size * 0.40;
    painter.circle_stroke(center, radius, Stroke::new(7.0, TRACK));
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = std::f32::consts::TAU * (percent.clamp(0.0, 100.0) / 100.0);
    let points: Vec<Pos2> = (0..=48)
        .map(|i| {
            let angle = start + sweep * (i as f32 / 48.0);
            center + Vec2::new(angle.cos() * radius, angle.sin() * radius)
        })
        .collect();
    painter.add(Shape::line(points, Stroke::new(7.0, color)));
    painter.text(
        center - Vec2::new(0.0, 4.0),
        Align2::CENTER_CENTER,
        format!("{percent:.0}%"),
        FontId::proportional(15.0),
        TEXT,
    );
    painter.text(
        center + Vec2::new(0.0, 11.0),
        Align2::CENTER_CENTER,
        "CPU",
        FontId::proportional(7.0),
        MUTED,
    );
}

fn switch(ui: &mut egui::Ui, on: &mut bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(34.0, 18.0), Sense::click());
    if response.clicked() {
        *on = !*on;
    }
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same(9),
        if *on { GREEN } else { Color32::from_rgb(203, 213, 225) },
    );
    let x = if *on { rect.right() - 9.0 } else { rect.left() + 9.0 };
    painter.circle_filled(Pos2::new(x, rect.center().y), 6.5, Color32::WHITE);
    response.clicked()
}

fn toggle_card(ui: &mut egui::Ui, width: f32, label: &str, on: &mut bool) -> bool {
    let mut changed = false;
    let mut value = *on;
    ui.allocate_ui(Vec2::new(width, 50.0), |ui| {
        Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_min_width(width - 24.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).size(9.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if switch(ui, &mut value) {
                            changed = true;
                        }
                    });
                });
            });
    });
    if changed {
        *on = value;
    }
    changed
}

fn dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.0, color);
}

fn make_rgba(size: u32, status: Option<Color32>) -> Vec<u8> {
    let scale = 4u32;
    let big = size * scale;
    let mut src = vec![0u8; (big * big * 4) as usize];
    let bolt = [
        (0.56, 0.17),
        (0.37, 0.54),
        (0.50, 0.54),
        (0.44, 0.83),
        (0.65, 0.42),
        (0.52, 0.42),
    ];
    for y in 0..big {
        for x in 0..big {
            let fx = x as f32 / big as f32;
            let fy = y as f32 / big as f32;
            let index = ((y * big + x) * 4) as usize;
            let in_round = {
                let margin = 0.04;
                let radius = 0.24;
                let x0 = fx - margin;
                let y0 = fy - margin;
                let x1 = 1.0 - margin - fx;
                let y1 = 1.0 - margin - fy;
                if x0 < 0.0 || y0 < 0.0 || x1 < 0.0 || y1 < 0.0 {
                    false
                } else if x0 < radius && y0 < radius {
                    (x0 - radius).powi(2) + (y0 - radius).powi(2) <= radius * radius
                } else if x1 < radius && y0 < radius {
                    (x1 - radius).powi(2) + (y0 - radius).powi(2) <= radius * radius
                } else if x0 < radius && y1 < radius {
                    (x0 - radius).powi(2) + (y1 - radius).powi(2) <= radius * radius
                } else if x1 < radius && y1 < radius {
                    (x1 - radius).powi(2) + (y1 - radius).powi(2) <= radius * radius
                } else {
                    true
                }
            };
            if !in_round {
                continue;
            }
            let dx = fx - 0.5;
            let dy = fy - 0.5;
            let dist = (dx * dx + dy * dy).sqrt();
            let in_ring = (dist - 0.31).abs() < 0.045;
            let angle = dy.atan2(dx).to_degrees();
            let ring_color = if (angle > -170.0 && angle < -12.0) || (angle > 190.0 && angle < 348.0) {
                TEAL
            } else {
                Color32::from_rgb(96, 165, 250)
            };
            let in_bolt = point_in_polygon(fx, fy, &bolt);
            let in_badge = status
                .map(|_| ((fx - 0.80).powi(2) + (fy - 0.80).powi(2)).sqrt() < 0.13)
                .unwrap_or(false);
            let color = if in_bolt {
                Color32::WHITE
            } else if in_badge {
                status.unwrap_or(NAVY)
            } else if in_ring {
                ring_color
            } else {
                NAVY
            };
            src[index] = color.r();
            src[index + 1] = color.g();
            src[index + 2] = color.b();
            src[index + 3] = 255;
        }
    }
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0u32; 4];
            for sy in 0..scale {
                for sx in 0..scale {
                    let i = (((y * scale + sy) * big + (x * scale + sx)) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += src[i + c] as u32;
                    }
                }
            }
            let i = ((y * size + x) * 4) as usize;
            for c in 0..4 {
                rgba[i + c] = (sum[c] / (scale * scale)) as u8;
            }
        }
    }
    rgba
}

fn make_icon(key: &str) -> Icon {
    let status = profile_color(key);
    Icon::from_rgba(make_rgba(64, Some(status)), 64, 64).expect("icon")
}

fn point_in_polygon(x: f32, y: f32, points: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (xi, yi) = points[i];
        let (xj, yj) = points[j];
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn build_tray(cfg: &Config) -> Result<(TrayIcon, MenuHandles)> {
    let menu = Menu::new();
    let status = MenuItem::new("电源管家", false, None);
    menu.append(&status)?;
    menu.append(&PredefinedMenuItem::separator())?;
    let auto = CheckMenuItem::new("自动模式", true, cfg.settings.auto, None);
    menu.append(&auto)?;
    let eco = CheckMenuItem::new(
        cfg.profiles.get("eco").map(|p| p.label.as_str()).unwrap_or("节能"),
        true,
        cfg.state.active_profile == "eco",
        None,
    );
    let balanced = CheckMenuItem::new(
        cfg.profiles.get("balanced").map(|p| p.label.as_str()).unwrap_or("均衡"),
        true,
        cfg.state.active_profile == "balanced",
        None,
    );
    let performance = CheckMenuItem::new(
        cfg.profiles.get("performance").map(|p| p.label.as_str()).unwrap_or("高性能"),
        true,
        cfg.state.active_profile == "performance",
        None,
    );
    menu.append(&eco)?;
    menu.append(&balanced)?;
    menu.append(&performance)?;
    let lock = Submenu::new("锁定当前方案", true);
    let lock30 = MenuItem::new("30 分钟", true, None);
    let lock60 = MenuItem::new("60 分钟", true, None);
    let lock120 = MenuItem::new("120 分钟", true, None);
    lock.append(&lock30)?;
    lock.append(&lock60)?;
    lock.append(&lock120)?;
    menu.append(&lock)?;
    let pause = CheckMenuItem::new("暂停自动 1 小时", true, false, None);
    menu.append(&pause)?;
    menu.append(&PredefinedMenuItem::separator())?;
    let open = MenuItem::new("打开设置", true, None);
    menu.append(&open)?;
    let startup = CheckMenuItem::new("开机自启", true, install::is_autostart_enabled(), None);
    menu.append(&startup)?;
    menu.append(&PredefinedMenuItem::separator())?;
    let exit = MenuItem::new("退出", true, None);
    menu.append(&exit)?;
    let tray = TrayIconBuilder::new()
        .with_id("powerpilot-tray")
        .with_menu(Box::new(menu))
        .with_tooltip(format!(
            "电源管家 PowerPilot · {}",
            config::profile_label(cfg, &cfg.state.active_profile)
        ))
        .with_icon(make_icon("balanced"))
        .build()?;
    Ok((
        tray,
        MenuHandles {
            status,
            auto,
            eco,
            balanced,
            performance,
            lock30: lock30.id().clone(),
            lock60: lock60.id().clone(),
            lock120: lock120.id().clone(),
            pause,
            startup,
            exit: exit.id().clone(),
        },
    ))
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, engine: EngineHandle) -> Self {
        setup_style(&cc.egui_ctx);
        let snapshot = engine.snapshot();
        let (tray, menu) = build_tray(&snapshot.config).expect("tray");
        win::set_light_titlebar("电源管家 PowerPilot");
        let ctx = cc.egui_ctx.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_millis(500));
            ctx.request_repaint();
        });
        let startup_enabled = install::is_autostart_enabled();
        Self {
            draft: snapshot.config.clone(),
            snapshot,
            engine,
            dirty: false,
            tab: Tab::Overview,
            tray,
            menu,
            allow_exit: false,
            last_icon: "balanced".to_string(),
            pending_export: None,
            pending_recal: None,
            pending_import: None,
            toast: None,
            startup_enabled,
            startup_checked_at: Instant::now(),
            import_slot: "balanced".to_string(),
            ai_text: String::new(),
            ai_message: None,
            editing_profile: None,
        }
    }

    fn show_window(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    fn poll_tray(&mut self, ctx: &egui::Context) {
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            match event {
                TrayIconEvent::DoubleClick { .. } => self.show_window(ctx),
                TrayIconEvent::Click { button, .. }
                    if button == tray_icon::MouseButton::Left =>
                {
                    self.show_window(ctx)
                }
                _ => {}
            }
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            let id = &event.id;
            if id == self.menu.auto.id() {
                self.engine
                    .send(Command::SetAuto(!self.snapshot.config.settings.auto));
            } else if id == self.menu.eco.id() {
                self.engine.send(Command::SetProfile {
                    key: "eco".to_string(),
                    minutes: 60,
                });
            } else if id == self.menu.balanced.id() {
                self.engine.send(Command::SetProfile {
                    key: "balanced".to_string(),
                    minutes: 60,
                });
            } else if id == self.menu.performance.id() {
                self.engine.send(Command::SetProfile {
                    key: "performance".to_string(),
                    minutes: 60,
                });
            } else if id == &self.menu.lock30 || id == &self.menu.lock60 || id == &self.menu.lock120 {
                let minutes = if id == &self.menu.lock30 {
                    30
                } else if id == &self.menu.lock60 {
                    60
                } else {
                    120
                };
                self.engine.send(Command::SetProfile {
                    key: self.snapshot.config.state.active_profile.clone(),
                    minutes,
                });
            } else if id == self.menu.pause.id() {
                let paused = config::parse_time(&self.snapshot.config.state.paused_until)
                    .map(|t| t > chrono::Local::now())
                    .unwrap_or(false);
                self.engine.send(Command::Pause(if paused { 0 } else { 60 }));
            } else if id == self.menu.startup.id() {
                let enabled = install::is_autostart_enabled();
                if let Err(err) = install::set_autostart(!enabled) {
                    win::message_box(&format!("开机自启设置失败：{err}"), "电源管家");
                }
            } else if id == &self.menu.exit {
                self.engine.send(Command::Shutdown);
                self.allow_exit = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if id == self.menu.status.id() {
                self.show_window(ctx);
            }
        }
    }

    fn poll_pending(&mut self) {
        if let Some(rx) = self.pending_export.take() {
            match rx.try_recv() {
                Ok(Ok(paths)) => self.toast(format!("已导出 {} 个方案文件", paths.len())),
                Ok(Err(err)) => self.toast(format!("导出失败：{err}")),
                Err(std::sync::mpsc::TryRecvError::Empty) => self.pending_export = Some(rx),
                Err(_) => self.toast("导出中断"),
            }
        }
        if let Some(rx) = self.pending_recal.take() {
            match rx.try_recv() {
                Ok(Ok(())) => self.toast("已按当前硬件重新调校"),
                Ok(Err(err)) => self.toast(format!("调校失败：{err}")),
                Err(std::sync::mpsc::TryRecvError::Empty) => self.pending_recal = Some(rx),
                Err(_) => self.toast("调校中断"),
            }
        }
        if let Some(rx) = self.pending_import.take() {
            match rx.try_recv() {
                Ok(Ok(guid)) => self.toast(format!("导入成功：{guid}")),
                Ok(Err(err)) => self.toast(format!("导入失败：{err}")),
                Err(std::sync::mpsc::TryRecvError::Empty) => self.pending_import = Some(rx),
                Err(_) => self.toast("导入中断"),
            }
        }
    }

    fn sync_tray(&mut self) {
        let cfg = &self.snapshot.config;
        let paused = config::parse_time(&cfg.state.paused_until)
            .map(|t| t > chrono::Local::now())
            .unwrap_or(false);
        let key = if paused { "paused" } else { cfg.state.active_profile.as_str() };
        if key != self.last_icon {
            let _ = self.tray.set_icon(Some(make_icon(key)));
            self.last_icon = key.to_string();
        }
        let label = config::profile_label(cfg, &cfg.state.active_profile);
        let tooltip = if paused {
            format!("电源管家 · 已暂停 · CPU {:.0}%", self.snapshot.cpu)
        } else {
            format!("电源管家 · {label} · CPU {:.0}%", self.snapshot.cpu)
        };
        let _ = self.tray.set_tooltip(Some(&tooltip));
        self.menu.status.set_text(if paused {
            "电源管家 · 已暂停".to_string()
        } else {
            format!("电源管家 · {label}")
        });
        self.menu.auto.set_checked(cfg.settings.auto);
        self.menu.eco.set_checked(cfg.state.active_profile == "eco");
        self.menu.balanced.set_checked(cfg.state.active_profile == "balanced");
        self.menu.performance.set_checked(cfg.state.active_profile == "performance");
        self.menu.pause.set_checked(paused);
        if self.startup_checked_at.elapsed() > Duration::from_secs(30) {
            self.startup_enabled = install::is_autostart_enabled();
            self.startup_checked_at = Instant::now();
        }
        self.menu.startup.set_checked(self.startup_enabled);
    }

    fn apply_draft(&mut self) {
        self.draft.state = self.snapshot.config.state.clone();
        self.engine.send(Command::ApplyConfig(Box::new(self.draft.clone())));
        self.dirty = false;
        self.toast("设置已保存，正在应用");
    }

    fn draw_sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("nav")
            .exact_width(168.0)
            .resizable(false)
            .frame(Frame::new().fill(NAVY).inner_margin(Margin::symmetric(10, 14)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    draw_logo(ui, 34.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("电源管家").size(11.5).strong().color(SIDE_TEXT));
                        ui.label(RichText::new("PowerPilot").size(7.5).color(SIDE_MUTED));
                    });
                });
                ui.add_space(20.0);
                for (tab, label, icon) in [
                    (Tab::Overview, "概览", NavIcon::Home),
                    (Tab::Modes, "方案", NavIcon::Sliders),
                    (Tab::Auto, "自动规则", NavIcon::Gear),
                    (Tab::Scenes, "场景与时间", NavIcon::Clock),
                    (Tab::Files, "方案库", NavIcon::Folder),
                    (Tab::Ai, "AI 调教", NavIcon::Spark),
                ] {
                    if nav_item(ui, label, self.tab == tab, icon) {
                        self.tab = tab;
                    }
                }
                ui.add_space(22.0);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 3.0, GREEN);
                    ui.label(RichText::new("后台运行中").size(9.0).color(SIDE_MUTED));
                });
                ui.label(
                    RichText::new(format!("v{} · Rust", crate::VERSION))
                        .size(7.5)
                        .color(SIDE_MUTED),
                );
            });
    }

    fn draw_topbar(&mut self, ctx: &egui::Context) {
        let cfg = &self.snapshot.config;
        let label = config::profile_label(cfg, &cfg.state.active_profile);
        let color = profile_color(&cfg.state.active_profile);
        egui::TopBottomPanel::top("topbar")
            .exact_height(52.0)
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(20, 9)))
            .show(ctx, |ui| {
                let drag = ui.interact(
                    ui.max_rect(),
                    ui.id().with("topbar_drag"),
                    egui::Sense::drag(),
                );
                if drag.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tab_title(self.tab)).size(15.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("CPU {:.0}%", self.snapshot.cpu))
                                .size(9.5)
                                .color(MUTED),
                        );
                        pill(
                            ui,
                            &format!("● 自动 · {label}"),
                            if cfg.state.active_profile == "performance" {
                                ORANGE
                            } else {
                                color
                            },
                            if cfg.state.active_profile == "performance" {
                                Color32::from_rgb(255, 237, 213)
                            } else {
                                SOFT_GREEN
                            },
                        );
                    });
                });
                let rect = ui.max_rect();
                ui.painter().hline(
                    rect.x_range(),
                    rect.bottom(),
                    Stroke::new(1.0, BORDER),
                );
            });
    }

    fn draw_footer(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("footer")
            .exact_height(20.0)
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(18, 2)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("数据：{}", config::data_dir().display()))
                            .size(8.0)
                            .color(MUTED),
                    );
                    if let Some((text, at)) = &self.toast {
                        if at.elapsed() < Duration::from_secs(6) {
                            ui.label(RichText::new(text).size(8.5).color(GREEN));
                        }
                    }
                });
            });
    }

    fn draw_overview(&mut self, ui: &mut egui::Ui) {
        let snapshot = self.snapshot.clone();
        let cfg = snapshot.config.clone();
        let key = cfg.state.active_profile.clone();
        let color = profile_color(&key);
        let label = config::profile_label(&cfg, &key);
        let paused = config::parse_time(&cfg.state.paused_until)
            .map(|t| t > chrono::Local::now())
            .unwrap_or(false);
        let locked = config::parse_time(&cfg.state.manual_lock_until)
            .map(|t| t > chrono::Local::now())
            .unwrap_or(false);

        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("当前方案").size(8.5).color(MUTED));
                    ui.label(RichText::new(&label).size(30.0).strong().color(color));
                    let reason = if paused {
                        "自动切换已暂停，当前方案保持不变".to_string()
                    } else if locked {
                        let remain = config::parse_time(&cfg.state.manual_lock_until)
                            .map(|t| (t - chrono::Local::now()).num_minutes().max(0))
                            .unwrap_or(0);
                        format!("手动锁定，{remain} 分钟后恢复自动")
                    } else {
                        rules::reason_text(&cfg.state.last_reason)
                    };
                    ui.label(RichText::new(reason).size(9.5).color(MUTED));
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(format!(
                            "插电最高 {}% · 电池最高 {}% · 每 {} 秒检查",
                            cfg.profiles[&key].max_state_ac,
                            cfg.profiles[&key].max_state_dc,
                            cfg.settings.sample_seconds
                        ))
                        .size(8.5)
                        .color(MUTED),
                    );
                    if let Some(err) = &snapshot.last_error {
                        let text = if err.contains("权限") || err.contains("permission") {
                            "权限不足：请通过开机自启任务启动，或右键以管理员身份运行。".to_string()
                        } else {
                            err.chars().take(90).collect()
                        };
                        ui.label(RichText::new(text).size(8.0).color(ORANGE));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ring_gauge(ui, snapshot.cpu as f32, color);
                });
            });
        });

        ui.add_space(8.0);
        Frame::new()
            .fill(Color32::from_rgb(238, 242, 247))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let width = (ui.available_width() - 8.0) / 3.0;
                ui.horizontal(|ui| {
                    for (k, text) in [("eco", "节能"), ("balanced", "均衡"), ("performance", "高性能")] {
                        let active = k == key;
                        let btn = egui::Button::new(
                            RichText::new(text)
                                .size(10.0)
                                .strong()
                                .color(if active { profile_color(k) } else { MUTED }),
                        )
                        .fill(if active { CARD } else { Color32::TRANSPARENT })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(7))
                        .min_size(Vec2::new(width, 28.0));
                        if ui.add(btn).clicked() {
                            self.engine.send(Command::SetProfile {
                                key: k.to_string(),
                                minutes: 60,
                            });
                            self.toast(format!("已切到{text}，锁定 1 小时"));
                        }
                    }
                });
            });

        ui.add_space(8.0);
        let gap = 10.0;
        let cell = (ui.available_width() - gap) / 2.0;
        let mut auto = cfg.settings.auto;
        let mut awake = cfg.settings.keep_awake;
        let mut sleep = cfg.settings.prevent_sleep;
        let mut startup = self.startup_enabled;
        ui.horizontal(|ui| {
            if toggle_card(ui, cell, "自动模式", &mut auto) {
                self.engine.send(Command::SetAuto(auto));
            }
            ui.add_space(gap - ui.spacing().item_spacing.x);
            if toggle_card(ui, cell, "保持唤醒", &mut awake) {
                self.engine.send(Command::SetKeepAwake(awake));
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if toggle_card(ui, cell, "禁止睡眠", &mut sleep) {
                self.engine.send(Command::SetPreventSleep(sleep));
            }
            ui.add_space(gap - ui.spacing().item_spacing.x);
            if toggle_card(ui, cell, "开机自启", &mut startup) {
                if let Err(err) = install::set_autostart(startup) {
                    self.toast(format!("设置失败：{err}"));
                } else {
                    self.startup_enabled = startup;
                    self.startup_checked_at = Instant::now();
                }
            }
        });

        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(RichText::new("最近切换").size(8.5).color(MUTED));
            if snapshot.recent.is_empty() {
                ui.label(RichText::new("还没有切换记录。").size(9.0).color(MUTED));
            } else {
                for line in snapshot.recent.iter().take(4) {
                    ui.horizontal(|ui| {
                        dot(ui, if line.contains("节能") { GREEN } else if line.contains("高性能") { ORANGE } else { BLUE });
                        ui.label(RichText::new(line).size(9.0).color(MUTED));
                    });
                }
            }
        });
    }

    fn draw_modes(&mut self, ui: &mut egui::Ui) {
        let cfg = self.snapshot.config.clone();
        ui.label(
            RichText::new("节能、均衡、高性能是目标；每个目标下保存一套可编辑的方案，切换时应用的就是这套参数。")
                .size(9.0)
                .color(MUTED),
        );
        ui.add_space(6.0);
        ui.columns(3, |cols| {
            for (index, key) in PROFILE_KEYS.iter().enumerate() {
                let Some(profile) = cfg.profiles.get(*key) else { continue };
                let color = profile_color(key);
                let active = cfg.state.active_profile == *key;
                Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(if active { 2.0 } else { 1.0 }, if active { color } else { BORDER }))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14))
                    .show(&mut cols[index], |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&profile.label).size(19.0).strong().color(color));
                            if active {
                                pill(ui, "使用中", color, Color32::from_rgb(240, 245, 255));
                            }
                        });
                        let goal = if profile.goal.trim().is_empty() {
                            config::default_goal(key)
                        } else {
                            profile.goal.as_str()
                        };
                        ui.label(RichText::new(format!("目标 · {goal}")).size(8.5).color(color));
                        ui.label(RichText::new(&profile.description).size(9.0).color(MUTED));
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("插电 {}% · 电池 {}%", profile.max_state_ac, profile.max_state_dc)).size(9.0));
                        ui.label(RichText::new(format!(
                            "能效偏好 {} · {}",
                            profile.epp_ac,
                            if profile.cooling_ac == 0 { "被动散热" } else { "主动散热" }
                        )).size(8.5).color(MUTED));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.add(egui::Button::new(RichText::new(if active { "重新锁定 1 小时" } else { "立即使用" }).color(Color32::WHITE).strong()).fill(color).corner_radius(CornerRadius::same(7)).min_size(Vec2::new(120.0, 30.0))).clicked() {
                                self.engine.send(Command::SetProfile { key: key.to_string(), minutes: 60 });
                                self.toast(format!("已切到{}", profile.label));
                            }
                            if ui.add(egui::Button::new(RichText::new("编辑").color(MUTED)).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0, BORDER)).corner_radius(CornerRadius::same(7)).min_size(Vec2::new(46.0, 30.0))).clicked() {
                                self.draft = cfg.clone();
                                self.dirty = true;
                                self.editing_profile = Some(key.to_string());
                            }
                        });
                    });
            }
        });

        if let Some(key) = self.editing_profile.clone() {
            ui.add_space(10.0);
            self.draw_plan_editor(ui, &key);
        }
    }

    fn draw_plan_editor(&mut self, ui: &mut egui::Ui, key: &str) {
        let Some(mut profile) = self.draft.profiles.get(key).cloned() else {
            self.editing_profile = None;
            return;
        };
        if profile.goal.trim().is_empty() {
            profile.goal = config::default_goal(key).to_string();
        }
        let mut changed = false;
        let mut save = false;
        let mut cancel = false;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("编辑方案 · {}", profile.label)).size(12.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("收起").clicked() {
                        cancel = true;
                    }
                });
            });
            ui.label(RichText::new("改动只影响这套方案；保存后立即写入 Windows 并切换。").size(8.5).color(MUTED));
            ui.add_space(6.0);
            egui::Grid::new("plan_editor_meta").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                ui.label("方案名称");
                if ui.add(egui::TextEdit::singleline(&mut profile.label).desired_width(240.0)).changed() { changed = true; }
                ui.end_row();
                ui.label("目标效果");
                let goals = ["节能", "均衡", "高性能"];
                let current = goals.iter().position(|g| *g == profile.goal).unwrap_or(1);
                let mut selected = current;
                egui::ComboBox::from_id_salt("plan_goal").selected_text(&profile.goal).show_ui(ui, |ui| {
                    for (i, goal) in goals.iter().enumerate() {
                        ui.selectable_value(&mut selected, i, *goal);
                    }
                });
                if selected != current {
                    profile.goal = goals[selected].to_string();
                    changed = true;
                }
                ui.end_row();
                ui.label("方案说明");
                if ui.add(egui::TextEdit::singleline(&mut profile.description).desired_width(420.0)).changed() { changed = true; }
                ui.end_row();
            });
            ui.add_space(6.0);
            egui::Grid::new("plan_editor_values").num_columns(4).spacing([10.0, 7.0]).show(ui, |ui| {
                ui.label("插电最高 %");
                if ui.add(egui::DragValue::new(&mut profile.max_state_ac).range(10..=100)).changed() { changed = true; }
                ui.label("电池最高 %");
                if ui.add(egui::DragValue::new(&mut profile.max_state_dc).range(10..=100)).changed() { changed = true; }
                ui.end_row();
                ui.label("插电最低 %");
                if ui.add(egui::DragValue::new(&mut profile.min_state_ac).range(0..=95)).changed() { changed = true; }
                ui.label("电池最低 %");
                if ui.add(egui::DragValue::new(&mut profile.min_state_dc).range(0..=95)).changed() { changed = true; }
                ui.end_row();
                ui.label("能效偏好 · 插电");
                if ui.add(egui::DragValue::new(&mut profile.epp_ac).range(0..=100)).changed() { changed = true; }
                ui.label("能效偏好 · 电池");
                if ui.add(egui::DragValue::new(&mut profile.epp_dc).range(0..=100)).changed() { changed = true; }
                ui.end_row();
                ui.label("睿频 · 插电");
                egui::ComboBox::from_id_salt("boost_ac").selected_text(boost_label(profile.boost_mode_ac)).show_ui(ui, |ui| {
                    for value in 0..=4 {
                        if ui.selectable_value(&mut profile.boost_mode_ac, value, boost_label(value)).changed() { changed = true; }
                    }
                });
                ui.label("睿频 · 电池");
                egui::ComboBox::from_id_salt("boost_dc").selected_text(boost_label(profile.boost_mode_dc)).show_ui(ui, |ui| {
                    for value in 0..=4 {
                        if ui.selectable_value(&mut profile.boost_mode_dc, value, boost_label(value)).changed() { changed = true; }
                    }
                });
                ui.end_row();
                ui.label("散热 · 插电");
                egui::ComboBox::from_id_salt("cooling_ac").selected_text(cooling_label(profile.cooling_ac)).show_ui(ui, |ui| {
                    for value in 0..=1 {
                        if ui.selectable_value(&mut profile.cooling_ac, value, cooling_label(value)).changed() { changed = true; }
                    }
                });
                ui.label("散热 · 电池");
                egui::ComboBox::from_id_salt("cooling_dc").selected_text(cooling_label(profile.cooling_dc)).show_ui(ui, |ui| {
                    for value in 0..=1 {
                        if ui.selectable_value(&mut profile.cooling_dc, value, cooling_label(value)).changed() { changed = true; }
                    }
                });
                ui.end_row();
                ui.label("Windows 方案名");
                if ui.add(egui::TextEdit::singleline(&mut profile.plan_name).desired_width(240.0)).changed() { changed = true; }
                ui.label("采样间隔");
                ui.label(RichText::new(format!("{} 秒（在自动规则里改）", self.draft.settings.sample_seconds)).size(8.5).color(MUTED));
                ui.end_row();
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new("保存并应用").color(Color32::WHITE).strong()).fill(profile_color(key)).corner_radius(CornerRadius::same(7)).min_size(Vec2::new(110.0, 30.0))).clicked() {
                    save = true;
                }
                if ui.button("取消").clicked() {
                    cancel = true;
                }
                ui.label(RichText::new("最低值必须小于最高值").size(8.0).color(MUTED));
            });
        });
        if changed {
            self.dirty = true;
        }
        if let Some(slot) = self.draft.profiles.get_mut(key) {
            *slot = profile.clone();
        }
        if cancel {
            self.draft = self.snapshot.config.clone();
            self.dirty = false;
            self.editing_profile = None;
        }
        if save {
            if profile.label.trim().is_empty() {
                self.toast("方案名称不能为空");
            } else if profile.min_state_ac >= profile.max_state_ac
                || profile.min_state_dc >= profile.max_state_dc
            {
                self.toast("最低性能必须小于最高性能");
            } else {
                self.draft.state = self.snapshot.config.state.clone();
                self.engine
                    .send(Command::ApplyConfig(Box::new(self.draft.clone())));
                self.dirty = false;
                self.editing_profile = None;
                self.toast("方案已保存，正在写入 Windows");
            }
        }
    }

    fn draw_auto(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            egui::Grid::new("auto_grid").num_columns(4).spacing([16.0, 9.0]).show(ui, |ui| {
                ui.label("高负载阈值（%）");
                if ui.add(egui::DragValue::new(&mut self.draft.settings.high_cpu).range(5..=100)).changed() { self.dirty = true; }
                ui.label("低负载阈值（%）");
                if ui.add(egui::DragValue::new(&mut self.draft.settings.low_cpu).range(1..=90)).changed() { self.dirty = true; }
                ui.end_row();
                ui.label("切换风格");
                let mut bias = match self.draft.settings.bias.as_str() { "smart" => 1, "performance" => 2, _ => 0 };
                egui::ComboBox::from_id_salt("bias").selected_text(["安静优先", "智能平衡", "性能优先"][bias]).show_ui(ui, |ui| {
                    ui.selectable_value(&mut bias, 0, "安静优先");
                    ui.selectable_value(&mut bias, 1, "智能平衡");
                    ui.selectable_value(&mut bias, 2, "性能优先");
                });
                if bias != match self.draft.settings.bias.as_str() { "smart" => 1, "performance" => 2, _ => 0 } {
                    self.draft.settings.bias = ["quiet", "smart", "performance"][bias].to_string();
                    self.dirty = true;
                }
                ui.label("最短保持（秒）");
                if ui.add(egui::DragValue::new(&mut self.draft.settings.min_dwell_seconds).range(10..=600)).changed() { self.dirty = true; }
                ui.end_row();
                ui.label("空闲多久切省电（分钟）");
                if ui.add(egui::DragValue::new(&mut self.draft.settings.idle_minutes_for_eco).range(1..=120)).changed() { self.dirty = true; }
                ui.label("");
                ui.label("");
                ui.end_row();
            });
            ui.label(RichText::new("安静优先：高负载也只到均衡，不主动开高性能。切换会经过观察和最短保持。").size(8.5).color(MUTED));
            ui.add_space(8.0);
            if ui.button("保存自动规则").clicked() {
                if self.draft.settings.high_cpu <= self.draft.settings.low_cpu {
                    self.toast("高负载阈值必须大于低负载阈值");
                } else {
                    self.apply_draft();
                }
            }
        });
    }

    fn draw_scenes(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.label(RichText::new("时间段规则").size(10.5).strong());
            ui.label(RichText::new("命中时间后切到对应方案；高负载时仍优先保证流畅。").size(8.5).color(MUTED));
            let mut remove = None;
            for (index, rule) in self.draft.rules.time_rules.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut rule.enabled, "").changed() { self.dirty = true; }
                    if ui.add(egui::TextEdit::singleline(&mut rule.start).desired_width(44.0)).changed() { self.dirty = true; }
                    ui.label("→");
                    if ui.add(egui::TextEdit::singleline(&mut rule.end).desired_width(44.0)).changed() { self.dirty = true; }
                    let mut choice = match rule.profile.as_str() { "eco" => 0, "performance" => 2, _ => 1 };
                    egui::ComboBox::from_id_salt(("time_profile", index)).selected_text(["节能", "均衡", "高性能"][choice]).show_ui(ui, |ui| {
                        ui.selectable_value(&mut choice, 0, "节能");
                        ui.selectable_value(&mut choice, 1, "均衡");
                        ui.selectable_value(&mut choice, 2, "高性能");
                    });
                    let new_profile = ["eco", "balanced", "performance"][choice].to_string();
                    if new_profile != rule.profile { rule.profile = new_profile; self.dirty = true; }
                    if ui.add(egui::TextEdit::singleline(&mut rule.label).desired_width(110.0)).changed() { self.dirty = true; }
                    if ui.small_button("删除").clicked() { remove = Some(index); }
                });
            }
            if let Some(index) = remove { self.draft.rules.time_rules.remove(index); self.dirty = true; }
            if ui.button("添加时段").clicked() {
                self.draft.rules.time_rules.push(config::TimeRule {
                    id: format!("custom{}", self.draft.rules.time_rules.len() + 1),
                    label: "自定义时段".to_string(),
                    start: "22:00".to_string(),
                    end: "08:00".to_string(),
                    profile: "eco".to_string(),
                    enabled: true,
                });
                self.dirty = true;
            }
        });
        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(RichText::new("程序规则").size(10.5).strong());
            ui.label(RichText::new("打开指定程序时切到对应方案（进程名可不带 .exe）。").size(8.5).color(MUTED));
            let mut remove = None;
            for (index, rule) in self.draft.rules.process_rules.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    if ui.add(egui::TextEdit::singleline(&mut rule.process).desired_width(150.0)).changed() { self.dirty = true; }
                    let mut choice = match rule.profile.as_str() { "eco" => 0, "performance" => 2, _ => 1 };
                    egui::ComboBox::from_id_salt(("proc_profile", index)).selected_text(["节能", "均衡", "高性能"][choice]).show_ui(ui, |ui| {
                        ui.selectable_value(&mut choice, 0, "节能");
                        ui.selectable_value(&mut choice, 1, "均衡");
                        ui.selectable_value(&mut choice, 2, "高性能");
                    });
                    let new_profile = ["eco", "balanced", "performance"][choice].to_string();
                    if new_profile != rule.profile { rule.profile = new_profile; self.dirty = true; }
                    if ui.checkbox(&mut rule.enabled, "启用").changed() { self.dirty = true; }
                    if ui.small_button("删除").clicked() { remove = Some(index); }
                });
            }
            if let Some(index) = remove { self.draft.rules.process_rules.remove(index); self.dirty = true; }
            if ui.button("添加程序").clicked() {
                self.draft.rules.process_rules.push(config::ProcessRule { process: String::new(), profile: "performance".to_string(), enabled: true });
                self.dirty = true;
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("保存场景规则").clicked() { self.apply_draft(); }
            if self.dirty { ui.label(RichText::new("有未保存的修改").size(8.5).color(ORANGE)); }
        });
    }

    fn draw_ai(&mut self, ui: &mut egui::Ui) {
        let cfg = self.snapshot.config.clone();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("AI 调教").size(12.0).strong());
                pill(
                    ui,
                    "本地协议 · 不上传",
                    BLUE,
                    Color32::from_rgb(239, 246, 255),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("先校验，再应用；每次自动备份")
                            .size(8.5)
                            .color(MUTED),
                    );
                });
            });
            ui.label(
                RichText::new(
                    "让 Codex 读取机器与当前参数，生成一个只包含改动的 JSON。应用前会列出改了什么，失败可一键恢复。",
                )
                .size(9.0)
                .color(MUTED),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("复制 AI 连接指令").clicked() {
                    ui.ctx().copy_text(ai::connect_prompt());
                    self.toast("连接指令已复制，整段粘贴给 Codex 即可");
                }
                if ui.button("打开 AI 文件夹").clicked() {
                    let _ = crate::win::command("explorer.exe")
                        .arg(config::data_dir().join("ai"))
                        .spawn();
                }
                if ui.button("复制 AI 上下文").clicked() {
                    let text = serde_json::to_string_pretty(&ai::context(&cfg)).unwrap_or_default();
                    ui.ctx().copy_text(text);
                    self.toast("AI 上下文已复制，粘贴给 Codex 即可");
                }
                if ui.button("填入示例").clicked() {
                    self.ai_text = ai::example_doc(&cfg);
                    self.ai_message = Some(("已填入示例，按需要修改后校验。".to_string(), true));
                }
                if ui.button("载入 JSON").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("PowerPilot 调教", &["json"])
                        .set_directory(ai::backup_dir())
                        .pick_file()
                    {
                        match fs::read_to_string(&path) {
                            Ok(text) => {
                                self.ai_text = text;
                                self.ai_message =
                                    Some((format!("已载入 {}", path.display()), true));
                            }
                            Err(err) => {
                                self.ai_message = Some((format!("读取失败：{err}"), false));
                            }
                        }
                    }
                }
                if ui.button("保存 JSON").clicked() {
                    if self.ai_text.trim().is_empty() {
                        self.ai_message = Some(("先填入或载入方案。".to_string(), false));
                    } else if let Some(path) = rfd::FileDialog::new()
                        .add_filter("PowerPilot 调教", &["json"])
                        .set_file_name("powerpilot-tuning.json")
                        .save_file()
                    {
                        match fs::write(&path, &self.ai_text) {
                            Ok(()) => {
                                self.ai_message =
                                    Some((format!("已保存 {}", path.display()), true));
                            }
                            Err(err) => {
                                self.ai_message = Some((format!("保存失败：{err}"), false));
                            }
                        }
                    }
                }
            });
        });
        ui.add_space(8.0);

        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("调教方案 JSON").size(10.5).strong());
                ui.label(
                    RichText::new("只写要改的字段，其余保持当前值")
                        .size(8.5)
                        .color(MUTED),
                );
            });
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::multiline(&mut self.ai_text)
                    .font(egui::TextStyle::Monospace)
                    .desired_rows(14)
                    .desired_width(f32::INFINITY)
                    .hint_text("{\n  \"schema\": \"powerpilot.tuning/1\",\n  \"settings\": { ... }\n}"),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("校验方案").clicked() {
                    let text = self.ai_text.clone();
                    let base = self.snapshot.config.clone();
                    match ai::parse_tuning(&text, &base) {
                        Ok(outcome) => {
                            let mut text = format!("校验通过：{}", outcome.name);
                            text.push('\n');
                            text.push_str(&outcome.summary.join("\n"));
                            for warning in &outcome.warnings {
                                text.push_str("\n! ");
                                text.push_str(warning);
                            }
                            self.ai_message = Some((text, true));
                        }
                        Err(err) => {
                            self.ai_message = Some((format!("校验失败：{err:#}"), false));
                        }
                    }
                }
                if ui.button("应用方案").clicked() {
                    let text = self.ai_text.clone();
                    let base = self.snapshot.config.clone();
                    match ai::parse_tuning(&text, &base) {
                        Ok(outcome) => match ai::backup_current(&outcome.name) {
                            Ok(backup) => {
                                self.draft = outcome.config.clone();
                                self.dirty = false;
                                self.engine
                                    .send(Command::ApplyConfig(Box::new(outcome.config)));
                                self.ai_message = Some((
                                    format!(
                                        "已应用：{}\n备份：{}",
                                        outcome.name,
                                        backup.display()
                                    ),
                                    true,
                                ));
                                self.toast("AI 调教已应用");
                            }
                            Err(err) => {
                                self.ai_message = Some((format!("备份失败：{err:#}"), false));
                            }
                        },
                        Err(err) => {
                            self.ai_message = Some((format!("校验失败：{err:#}"), false));
                        }
                    }
                }
                if ui.button("恢复上一版").clicked() {
                    match ai::latest_backup() {
                        Ok(Some(path)) => match ai::read_config_file(&path) {
                            Ok(config) => {
                                let _ = ai::backup_current("before-rollback");
                                self.draft = config.clone();
                                self.dirty = false;
                                self.engine.send(Command::ApplyConfig(Box::new(config)));
                                self.ai_message = Some((
                                    format!("已恢复 {}", path.display()),
                                    true,
                                ));
                                self.toast("已恢复上一版调教");
                            }
                            Err(err) => {
                                self.ai_message = Some((format!("恢复失败：{err:#}"), false));
                            }
                        },
                        Ok(None) => {
                            self.ai_message = Some(("还没有可恢复的备份。".to_string(), false));
                        }
                        Err(err) => {
                            self.ai_message = Some((format!("读取备份失败：{err:#}"), false));
                        }
                    }
                }
                if ui.button("打开备份目录").clicked() {
                    let _ = fs::create_dir_all(ai::backup_dir());
                    let _ = crate::win::command("explorer.exe")
                        .arg(ai::backup_dir())
                        .spawn();
                }
                if ui.button("清空").clicked() {
                    self.ai_text.clear();
                    self.ai_message = None;
                }
            });
            if let Some((text, ok)) = &self.ai_message {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(text)
                        .size(9.0)
                        .color(if *ok { GREEN } else { ORANGE }),
                );
            }
        });
        ui.add_space(8.0);

        card(ui, |ui| {
            ui.label(RichText::new("给 AI / 命令行的入口").size(10.5).strong());
            ui.label(
                RichText::new(
                    "powerpilot ai context --out context.json\npowerpilot ai validate plan.json\npowerpilot ai apply plan.json\npowerpilot ai rollback",
                )
                .monospace()
                .size(8.5)
                .color(MUTED),
            );
            ui.add_space(6.0);
            if let Some(result) = ai::last_result() {
                ui.label(
                    RichText::new(format!(
                        "最近一次：{} · {} · {}",
                        result.name,
                        if result.ok { "成功" } else { "失败" },
                        result.at
                    ))
                    .size(8.5)
                    .color(if result.ok { GREEN } else { ORANGE }),
                );
                ui.label(RichText::new(result.message).size(8.5).color(MUTED));
            } else {
                ui.label(
                    RichText::new("还没有通过 AI 接口应用过方案。")
                        .size(8.5)
                        .color(MUTED),
                );
            }
        });
    }

    fn draw_files(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("导出全部方案").clicked() {
                let (tx, rx) = std::sync::mpsc::channel();
                self.engine.send(Command::Export(tx));
                self.pending_export = Some(rx);
                self.toast("正在导出方案文件");
            }
            if ui.button("导入方案文件").clicked() {
                if let Some(path) = rfd::FileDialog::new().add_filter("Windows 电源方案", &["pow"]).set_directory(config::plans_dir()).pick_file() {
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.engine.send(Command::Import { path: path.to_string_lossy().to_string(), key: self.import_slot.clone(), reply: tx });
                    self.pending_import = Some(rx);
                    self.toast("正在导入方案文件");
                }
            }
            ui.label("导入到：");
            egui::ComboBox::from_id_salt("import_slot").selected_text(match self.import_slot.as_str() { "eco" => "节能", "performance" => "高性能", _ => "均衡" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.import_slot, "eco".to_string(), "节能");
                ui.selectable_value(&mut self.import_slot, "balanced".to_string(), "均衡");
                ui.selectable_value(&mut self.import_slot, "performance".to_string(), "高性能");
            });
            if ui.button("打开方案文件夹").clicked() {
                let _ = crate::win::command("explorer.exe").arg(config::plans_dir()).spawn();
            }
        });
        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(RichText::new("方案文件").size(10.5).strong());
            let files = fs::read_dir(config::plans_dir()).map(|entries| entries.flatten().filter(|e| e.path().extension().map(|x| x == "pow").unwrap_or(false)).collect::<Vec<_>>()).unwrap_or_default();
            if files.is_empty() {
                ui.label(RichText::new("还没有导出方案文件。点击「导出全部方案」生成。").size(9.0).color(MUTED));
            } else {
                for entry in files {
                    let size = entry.metadata().map(|m| m.len() / 1024).unwrap_or(0);
                    ui.label(RichText::new(format!("{}    {size} KB", entry.file_name().to_string_lossy())).size(9.0));
                }
            }
            ui.add_space(6.0);
            ui.label(RichText::new("导出的 .pow 是 Windows 原生电源方案文件；profiles.json 记录可读参数。").size(8.5).color(MUTED));
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        self.snapshot = self.engine.snapshot();
        if !self.dirty {
            self.draft = self.snapshot.config.clone();
        }
        self.poll_tray(ctx);
        self.poll_pending();
        self.sync_tray();
        self.draw_sidebar(ctx);
        self.draw_topbar(ctx);
        self.draw_footer(ctx);
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(18, 10)))
            .show(ctx, |ui| {
                let content_width = (ctx.screen_rect().width() - 216.0).max(420.0);
                ui.set_width(content_width);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(content_width);
                        match self.tab {
                            Tab::Overview => self.draw_overview(ui),
                            Tab::Modes => self.draw_modes(ui),
                            Tab::Auto => self.draw_auto(ui),
                            Tab::Scenes => self.draw_scenes(ui),
                            Tab::Files => self.draw_files(ui),
                            Tab::Ai => self.draw_ai(ui),
                        }
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.engine.stop();
    }
}

pub fn run_from_env() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("watchdog") {
        install::watchdog();
        return Ok(());
    }
    if !win::is_elevated() {
        if win::relaunch_as_admin(&["--show".to_string()]) {
            return Ok(());
        }
        win::message_box(
            "电源管家需要管理员权限才能切换电源方案。请通过开机自启任务启动，或右键以管理员身份运行。",
            "电源管家",
        );
        return Ok(());
    }
    let _instance = match win::claim_single_instance("Local\\PowerPilot.SingleInstance") {
        Some(instance) => instance,
        None => return Ok(()),
    };
    let show = args.iter().any(|a| a == "--show");
    let cfg = config::load_or_init()?;
    let start_hidden = !show && cfg.settings.start_minimized;
    let engine = EngineHandle::start(cfg)?;
    unsafe {
        let _ = windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([880.0, 630.0])
            .with_min_inner_size([760.0, 540.0])
            .with_title("电源管家 PowerPilot")
            .with_icon(Arc::new(egui::IconData {
                rgba: make_rgba(64, None),
                width: 64,
                height: 64,
            }))
            .with_visible(!start_hidden),
        ..Default::default()
    };
    eframe::run_native(
        "电源管家 PowerPilot",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, engine)))),
    )
    .map_err(|err| anyhow::anyhow!(err.to_string()))
}
