//! Tela do console da JVM: a saída do Java (`game.log`), que pega o que não chega ao `latest.log`.
use crate::{App, Page, Phase, glass};
use eframe::egui::{self, Color32, FontId, RichText, Shape, vec2};

/// Chave do console no cache de logs; nenhum modpack tem slug vazio.
pub(crate) const LOG_KEY: &str = "";

fn line_color(line: &str) -> Color32 {
    let has = |s: &str| line.contains(s);
    if has("/ERROR]") || has("/FATAL]") || has("Exception") || has("java.lang.") || line.trim_start().starts_with("at ") || line.starts_with("Caused by") {
        Color32::from_rgb(255, 150, 150)
    } else if has("/WARN]") || line.starts_with("WARNING") {
        Color32::from_rgb(251, 191, 36)
    } else {
        Color32::from_white_alpha(215)
    }
}

impl App {
    pub(crate) fn console_page(&mut self, ui: &mut egui::Ui) {
        let bd = self.bd.clone();
        let ctx = ui.ctx().clone();
        let phase = self.phase.lock().unwrap().clone();
        let path = crate::root().join("game.log");
        let text = self.polled_log(&ctx, LOG_KEY, path, matches!(phase, Phase::Playing));
        let shown = text.as_ref().and_then(|t| t.as_deref()).filter(|t| !t.is_empty());

        let chrome = |ui: &mut egui::Ui, text: &str, width: f32| glass::btn(ui, &bd, text, vec2(width, 44.0), FontId::proportional(14.0), glass::CHROME, 41).clicked();
        let (mut back, mut open) = (false, false);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            back = chrome(ui, "‹ Voltar", 98.0);
            ui.label(RichText::new("Console da JVM").font(glass::font("semibold", 26.0)).color(Color32::WHITE));
            let status = match phase {
                Phase::Playing => Some(("Em jogo", Color32::from_rgb(74, 222, 128))),
                Phase::Error(_) => Some(("Algo deu errado", Color32::from_rgb(255, 150, 150))),
                _ => None,
            };
            if let Some((label, dot)) = status {
                let g = ui.painter().layout_no_wrap(label.to_string(), glass::font("medium", 13.0), Color32::WHITE);
                let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 42.0, 30.0), egui::Sense::hover());
                let p = ui.painter();
                p.rect(r, 15, Color32::from_rgba_unmultiplied(24, 26, 34, 184), egui::Stroke::new(1.0, Color32::from_white_alpha(36)), egui::StrokeKind::Inside);
                p.circle_filled(egui::pos2(r.left() + 17.5, r.center().y), 3.5, dot);
                p.galley(egui::pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                open = chrome(ui, "Abrir pasta", 118.0);
                if let Some(t) = shown
                    && chrome(ui, "Copiar tudo", 118.0)
                {
                    ctx.copy_text(t.to_string());
                }
            });
        });
        ui.add_space(20.0 - ui.spacing().item_spacing.y);

        let (panel, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        ui.painter().add(Shape::Vec(glass::panel(&bd, panel, 26.0, 41, true)));
        let field = egui::Rect::from_min_max(panel.min + vec2(16.0, 16.0), panel.max - vec2(16.0, 40.0));
        ui.painter().rect_filled(field, 14, Color32::from_black_alpha(108));
        ui.painter().text(
            egui::pos2(field.left() + 6.0, panel.bottom() - 20.0),
            egui::Align2::LEFT_CENTER,
            "Saída da última partida, salva em game.log.",
            FontId::proportional(12.0),
            Color32::from_white_alpha(168),
        );
        let mut log = ui.new_child(egui::UiBuilder::new().max_rect(field.shrink2(vec2(14.0, 12.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        match shown {
            Some(t) => {
                let lines: Vec<&str> = t.lines().collect();
                log.spacing_mut().item_spacing.y = 2.0;
                egui::ScrollArea::both().id_salt("console").stick_to_bottom(true).auto_shrink([false, false]).show_rows(&mut log, 16.0, lines.len(), |ui, range| {
                    for l in &lines[range] {
                        let l = l.replace('\t', "    ");
                        ui.add(egui::Label::new(RichText::new(&l).monospace().size(12.0).color(line_color(&l))).extend());
                    }
                });
            }
            None => {
                log.weak(if text.is_none() { "Carregando…" } else { "Nada ainda. Clique em JOGAR para ver a saída do Java aqui." });
            }
        }

        if open {
            let dir = crate::root();
            if let Err(e) = std::process::Command::new(crate::ui_detail::opener_command(std::env::consts::OS)).arg(&dir).spawn() {
                eprintln!("não consegui abrir {}: {e}", dir.display());
            }
        }
        if back {
            self.go(Page::Library);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_and_warnings_stand_out() {
        let normal = line_color("[12:00:00] [main/INFO]: Loading Minecraft");
        for l in ["[1] [Render thread/ERROR]: x", "java.lang.OutOfMemoryError: Java heap space", "\tat net.minecraft.A.b(A.java:1)", "Exception in thread \"main\""] {
            assert_eq!(line_color(l), Color32::from_rgb(255, 150, 150), "{l}");
        }
        assert_eq!(line_color("[1] [main/WARN]: y"), Color32::from_rgb(251, 191, 36));
        assert_eq!(normal, Color32::from_white_alpha(215));
    }
}
