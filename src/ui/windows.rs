//! Popout windows: tab groups shown in windows of their own, in the same
//! app (`workspace:open-in-new-window`, "Move to new window"). Closing a
//! window closes its tabs.

use super::Workspace;
use super::theme::Palette;

pub fn show(ctx: &egui::Context, ws: &mut Workspace, p: &Palette) {
    let mut close = vec![];
    let vault = ws.vault.root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    for g in ws.groups.windows.clone() {
        let title = ws.with_group(g, |ws| ws.active_view().title());
        let vid = egui::ViewportId::from_hash_of(("europium-window", g));
        let builder = egui::ViewportBuilder::default()
            .with_title(format!("{title} - {vault} - Europium"))
            .with_app_id("europium")
            .with_inner_size([800.0, 700.0])
            .with_min_inner_size([400.0, 300.0]);
        ctx.show_viewport_immediate(vid, builder, |ui, _class| {
            let vctx = ui.ctx().clone();
            if vctx.input(|i| i.viewport().close_requested()) {
                close.push(g);
            }
            egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg_primary)).show(ui, |ui| {
                let r = ui.max_rect();
                // A press in the window makes its group the one commands go to.
                if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(r) {
                    ws.focus_group(g);
                }
                ws.with_group(g, |ws| super::shell::group(ui, r, ws, p, 0.0, true, (false, false)));
            });
            // Its own keyboard: shortcuts typed here act on its tabs.
            if !vctx.embed_viewports() && ws.groups.focused == g {
                ws.handle_shortcuts(&vctx);
            }
        });
    }
    for g in close {
        ws.close_window(g);
    }
}
