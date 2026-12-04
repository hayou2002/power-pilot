use std::sync::mpsc::{channel, Receiver};
use std::thread;

use eframe::egui;
use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, RichText, Sense, Stroke, Vec2,
};

use crate::{config, install, win, VERSION};

const BG: Color32 = Color32::from_rgb(247, 248, 250);
const CARD: Color32 = Color32::from_rgb(255, 255, 255);
const NAVY: Color32 = Color32::from_rgb(15, 27, 45);
const TEAL: Color32 = Color32::from_rgb(20, 184, 166);
const BLUE: Color32 = Color32::from_rgb(37, 99, 235);
const GREEN: Color32 = Color32::from_rgb(22, 163, 74);
const RED: Color32 = Color32::from_rgb(220, 38, 38);
const TEXT: Color32 = Color32::from_rgb(30, 41, 59);
const MUTED: Color32 = Color32::from_rgb(100, 116, 139);
const BORDER: Color32 = Color32::from_rgb(226, 232, 240);

pub fn run() -> anyhow::Result<()> {
    if !win::is_admin() {
        if win::relaunch_as_admin(&["setup".to_string()]) {
            return Ok(());
        }
        anyhow::bail!("安装需要管理员权限");
    }
    unsafe {
        let _ = windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([560.0, 440.0])
            .with_min_inner_size([520.0, 410.0])
            .with_resizable(false)
            .with_title("安装 电源管家 PowerPilot"),
        ..Default::default()
    };
    eframe::run_native(
        "安装 电源管家 PowerPilot",
        options,
        Box::new(|cc| Ok(Box::new(SetupApp::new(cc)))),
    )
    .map_err(|err| anyhow::anyhow!(err.to_string()))
}

struct SetupApp {
    rx: Option<Receiver<std::result::Result<(), String>>>,
    installing: bool,
    done: bool,
    error: Option<String>,
    already: bool,
}

impl SetupApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::ui::install_fonts(&cc.egui_ctx);
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(14.0, 8.0);
        style.visuals = egui::Visuals::light();
        style.visuals.panel_fill = BG;
        style.visuals.window_fill = BG;
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.selection.bg_fill = Color32::from_rgb(219, 234, 254);
        cc.egui_ctx.set_style(style);
        win::set_light_titlebar("安装 电源管家 PowerPilot");
        Self {
            rx: None,
            installing: false,
            done: false,
            error: None,
            already: install::app_exe_path().exists(),
        }
    }

    fn start_install(&mut self) {
        if self.installing {
            return;
        }
        self.installing = true;
        self.error = None;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        thread::spawn(move || {
            let result = install::install(true).map_err(|err| format!("{err:#}"));
            let _ = tx.send(result);
        });
    }

    fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Ok(Ok(())) => {
                self.installing = false;
                self.done = true;
                self.already = true;
                self.rx = None;
            }
            Ok(Err(err)) => {
                self.installing = false;
                self.error = Some(err);
                self.rx = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.installing = false;
                self.error = Some("安装线程意外结束".to_string());
                self.rx = None;
            }
        }
    }
}

impl eframe::App for SetupApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let header = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), 118.0));
                ui.painter().rect_filled(header, 0.0, NAVY);
                draw_logo(ui.painter(), Pos2::new(rect.min.x + 52.0, rect.min.y + 59.0), 34.0);
                ui.painter().text(
                    Pos2::new(rect.min.x + 100.0, rect.min.y + 46.0),
                    Align2::LEFT_CENTER,
                    "电源管家 PowerPilot",
                    FontId::proportional(22.0),
                    Color32::WHITE,
                );
                ui.painter().text(
                    Pos2::new(rect.min.x + 100.0, rect.min.y + 74.0),
                    Align2::LEFT_CENTER,
                    format!("安装程序 · v{VERSION} · 本地运行，不上传数据"),
                    FontId::proportional(10.0),
                    Color32::from_rgb(148, 163, 184),
                );

                let body = egui::Rect::from_min_max(
                    Pos2::new(rect.min.x + 24.0, rect.min.y + 140.0),
                    Pos2::new(rect.max.x - 24.0, rect.max.y - 18.0),
                );
                let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body));
                body_ui.set_width(body.width());
                self.draw_body(&mut body_ui);
            });
    }
}

impl SetupApp {
    fn draw_body(&mut self, ui: &mut egui::Ui) {
        if self.done {
            ui.add_space(18.0);
            ui.label(RichText::new("✓").size(40.0).color(GREEN));
            ui.label(RichText::new("安装完成").size(22.0).strong());
            ui.label(
                RichText::new("已创建开机自启、后台保活、桌面快捷方式和 AI 连接说明。")
                    .size(11.0)
                    .color(MUTED),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new("AI 连接：开始菜单 → 电源管家 → AI 连接说明，整段复制给 Codex。")
                    .size(10.0)
                    .color(BLUE),
            );
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("打开电源管家").color(Color32::WHITE).strong(),
                        )
                        .fill(BLUE)
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(150.0, 36.0)),
                    )
                    .clicked()
                {
                    let _ = crate::win::command(install::app_exe_path())
                        .arg("--show")
                        .spawn();
                }
                if ui
                    .add(
                        egui::Button::new("关闭")
                            .corner_radius(CornerRadius::same(8))
                            .min_size(Vec2::new(90.0, 36.0)),
                    )
                    .clicked()
                {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            return;
        }

        Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.label(RichText::new(if self.already { "修复 / 重新安装" } else { "准备安装" }).size(16.0).strong());
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!("安装位置：{}", config::data_dir().display()))
                        .size(9.5)
                        .color(MUTED),
                );
                ui.add_space(8.0);
                for line in [
                    "创建独立电源方案，并按负载 / 时间 / 程序自动切换",
                    "不关机、不睡眠，保持 Codex 与 Codex Host 运行",
                    "开机自启 + 看门狗保活，桌面和开始菜单快捷方式",
                    "安装 AI 调教技能，可让 Codex 直接管理电源方案",
                ] {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                        ui.painter().circle_filled(rect.center(), 3.0, TEAL);
                        ui.label(RichText::new(line).size(10.0));
                    });
                }
            });

        if self.installing {
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("正在安装，请稍候…").size(11.0).color(BLUE));
            });
            ui.label(
                RichText::new("会先停止正在运行的托盘程序，再复制文件、创建任务和快捷方式。")
                    .size(9.0)
                    .color(MUTED),
            );
        } else {
            if let Some(err) = &self.error {
                ui.add_space(8.0);
                ui.label(RichText::new(format!("安装失败：{err}")).size(9.5).color(RED));
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(if self.already { "重新安装" } else { "开始安装" })
                                .color(Color32::WHITE)
                                .strong(),
                        )
                        .fill(BLUE)
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(150.0, 38.0)),
                    )
                    .clicked()
                {
                    self.start_install();
                }
                ui.label(
                    RichText::new("安装需要管理员权限")
                        .size(9.0)
                        .color(MUTED),
                );
            });
        }
    }
}

fn draw_logo(painter: &egui::Painter, center: Pos2, size: f32) {
    painter.circle_filled(center, size * 0.5, Color32::from_rgb(23, 37, 58));
    let radius = size * 0.33;
    let start = -2.7f32;
    let end = 2.7f32;
    let points: Vec<Pos2> = (0..=40)
        .map(|i| {
            let a = start + (end - start) * i as f32 / 40.0;
            center + Vec2::new(a.cos() * radius, a.sin() * radius)
        })
        .collect();
    painter.add(egui::Shape::line(points, Stroke::new(2.4, TEAL)));
    let bolt = [
        center + Vec2::new(3.0, -13.0),
        center + Vec2::new(-8.0, 2.0),
        center + Vec2::new(0.0, 2.0),
        center + Vec2::new(-3.0, 13.0),
        center + Vec2::new(8.0, -3.0),
        center + Vec2::new(1.0, -3.0),
    ];
    painter.add(egui::Shape::convex_polygon(
        bolt.to_vec(),
        Color32::WHITE,
        Stroke::NONE,
    ));
}
