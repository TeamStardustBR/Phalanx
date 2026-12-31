//! Tela de atualização, na própria janela: procurando, baixando e instalando.

use crate::{glass, update::Status};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Shape, pos2, vec2};

/// Título, detalhe e fração baixada (`None` = barra sem porcentagem). `None` = sem tela.
fn content(status: &Status) -> Option<(String, String, Option<f32>)> {
    Some(match status {
        Status::Checking => ("Procurando atualizações…".into(), String::new(), None),
        Status::Downloading(v, done, total) => {
            let mb = |b: u64| format!("{:.1}", b as f64 / 1_048_576.0).replace('.', ",");
            let frac = (*total > 0).then(|| (*done as f32 / *total as f32).min(1.0));
            let detail = match frac {
                Some(f) => format!("{:.0}% · {} de {} MB", f * 100.0, mb(*done), mb(*total)),
                None if *done > 0 => format!("{} MB", mb(*done)),
                None => String::new(),
            };
            (format!("Baixando atualização {v}"), detail, frac)
        }
        Status::Ready(..) | Status::Installing(_) | Status::Restart(_) => {
            ("Instalando atualização…".into(), "O launcher vai reabrir sozinho".into(), None)
        }
        _ => return None,
    })
}

/// Desenha a tela se houver atualização em andamento; devolve `false` para seguir com o launcher.
pub fn show(ui: &mut egui::Ui, bd: &glass::Backdrop, accent: Color32, status: &Status) -> bool {
    let Some((title, detail, frac)) = content(status) else {
        return false;
    };
    let c = ui.max_rect().center();
    let time = if bd.reduce_motion { 0.0 } else { ui.input(|i| i.time) };
    if !bd.reduce_motion {
        ui.ctx().request_repaint();
    }
    let p = ui.painter();
    let float = (time * std::f64::consts::TAU / 1.8).cos() as f32 * 5.0 - 5.0;
    glass::block(p, pos2(c.x, c.y - 90.0 + float), 140.0);
    p.text(pos2(c.x, c.y + 28.0), Align2::CENTER_CENTER, title, FontId::proportional(20.0), Color32::WHITE);

    let rail = Rect::from_center_size(pos2(c.x, c.y + 62.0), vec2(360.0, 8.0));
    p.add(Shape::Vec(glass::pill(rail, 4.0, Color32::from_black_alpha(130), 0.0)));
    let (from, to) = match frac {
        Some(f) => (0.0, f),
        // sem porcentagem: um trecho de 40% atravessando o trilho
        None if bd.reduce_motion => (0.3, 0.7),
        None => {
            let x = (time / 1.4).fract() as f32 * 1.4 - 0.4;
            (x.max(0.0), (x + 0.4).min(1.0))
        }
    };
    if to - from > 0.01 {
        let fill = Rect::from_x_y_ranges(rail.left() + from * rail.width()..=rail.left() + to * rail.width(), rail.y_range());
        p.add(Shape::Vec(glass::pill(fill, 4.0, accent, 0.0)));
    }
    p.text(pos2(c.x, c.y + 90.0), Align2::CENTER_CENTER, detail, FontId::proportional(13.0), Color32::from_gray(200));
    p.text(pos2(c.x, ui.max_rect().bottom() - 36.0), Align2::CENTER_CENTER, "Phalanx · Stardust RP", FontId::proportional(12.0), Color32::from_gray(170));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_only_while_updating() {
        let (_, detail, frac) = content(&Status::Downloading("1.2.0".into(), 1_048_576, 4_194_304)).unwrap();
        assert_eq!((detail.as_str(), frac), ("25% · 1,0 de 4,0 MB", Some(0.25)));
        assert_eq!(content(&Status::Downloading("1.2.0".into(), 0, 0)).unwrap().2, None);
        assert!(content(&Status::Checking).is_some());
        for s in [Status::Idle, Status::Checked(String::new()), Status::Failed(String::new()), Status::Manual(String::new())] {
            assert!(content(&s).is_none());
        }
    }
}
