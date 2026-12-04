use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([420.0, 320.0])
            .with_visible(true),
        ..Default::default()
    };
    eframe::run_native(
        "UITest",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            Ok(Box::new(Test))
        }),
    )
}

struct Test;

impl eframe::App for Test {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Hello 电源管家");
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(260.0, 120.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(rect, egui::CornerRadius::same(12), egui::Color32::RED);
        });
    }
}
