//! O botão "Mods" da tela inicial e o menu que liga e desliga os mods do modpack.
use crate::mod_toggle::{self, ModEntry};
use crate::{App, Phase, accent_of, glass};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, pos2, vec2};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Id do menu de mods.
pub(crate) const MENU: &str = "menu-mods";
const ROW_H: f32 = 50.0;
const HEAD_H: f32 = 61.0;

/// (slug, versão do pack)
type Key = (String, String);

#[derive(Default)]
pub(crate) struct ModsState {
    /// de qual instalação é a lista em memória
    key: Option<Key>,
    list: Vec<ModEntry>,
    icons: HashMap<String, egui::TextureHandle>,
    loading: bool,
    reload: bool,
    /// renomeando: novos cliques são ignorados
    pending: bool,
    search: String,
    /// mod que o jogador pediu para desligar e do qual outros dependem
    ask: Option<String>,
    notice: Option<String>,
    error: Option<String>,
    was_open: bool,
    was_working: bool,
    incoming: Arc<Mutex<Option<(Key, Vec<ModEntry>)>>>,
    written: Arc<Mutex<Option<Result<(), String>>>>,
}

impl ModsState {
    pub(crate) fn pending(&self) -> bool {
        self.pending
    }
}

/// Onde o menu abre: à direita do botão, alinhado por baixo; sem largura para isso, acima dele, mais baixo.
fn menu_rect(win: Rect, button: Rect) -> Rect {
    const W: f32 = 424.0;
    const H: f32 = 408.0;
    const GAP: f32 = 8.0;
    let room = win.shrink(8.0);
    if button.right() + GAP + W <= room.right() {
        let h = H.min(room.height());
        let top = (button.bottom() + GAP - h).max(room.top());
        Rect::from_min_size(pos2(button.right() + GAP, top), vec2(W, h))
    } else {
        let bottom = button.top() - GAP;
        let h = H.min(bottom - room.top());
        let left = button.left().min(room.right() - W).max(room.left());
        Rect::from_min_size(pos2(left, bottom - h), vec2(W, h))
    }
}

fn join(names: &[&str]) -> String {
    match names {
        [rest @ .., last] if !rest.is_empty() => format!("{} e {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// "Iris precisa do Sodium.", para o rodapé.
fn need_text(dependents: &[&str], name: &str) -> String {
    match dependents {
        [one] => format!("{one} precisa do {name}."),
        [a, b] => format!("{a} e {b} precisam do {name}."),
        [a, rest @ ..] => format!("{a} e mais {} precisam do {name}.", rest.len()),
        [] => String::new(),
    }
}

impl App {
    /// Recebe o que as threads terminaram; roda em todo quadro, com o menu aberto ou não.
    pub(crate) fn poll_mods(&mut self, ctx: &egui::Context) {
        let working = matches!(*self.phase.lock().unwrap(), Phase::Working);
        if std::mem::replace(&mut self.mods.was_working, working) && !working {
            // a instalação terminou: os jars podem ter mudado
            self.mods.reload = true;
            self.instances_checked = -10.0;
            ctx.request_repaint();
        }
        let written = self.mods.written.lock().unwrap().take();
        if let Some(r) = written {
            self.mods.pending = false;
            if let Err(e) = r {
                self.mods.error = Some(e);
                self.mods.notice = None;
                self.mods.reload = true;
            }
            ctx.request_repaint();
        }
        let loaded = self.mods.incoming.lock().unwrap().take();
        if let Some((key, mut list)) = loaded {
            self.mods.loading = false;
            // um pedido mais novo (ou uma troca em andamento) deixa este resultado velho
            if key.0 == self.cfg.modpack && !self.mods.reload && !self.mods.pending {
                self.mods.icons = list
                    .iter_mut()
                    .filter_map(|m| Some((m.id.clone(), ctx.load_texture(format!("mod:{}", m.id), m.icon.take()?, egui::TextureOptions::LINEAR))))
                    .collect();
                self.mods.list = list;
                self.mods.key = Some(key);
            }
            ctx.request_repaint();
        }
        self.mods.was_open &= egui::Popup::is_id_open(ctx, egui::Id::unique(MENU));
    }

    fn load_mods(&mut self, ctx: &egui::Context, key: Key) {
        self.mods.loading = true;
        self.mods.reload = false;
        let (slot, ctx) = (self.mods.incoming.clone(), ctx.clone());
        std::thread::spawn(move || {
            let list = std::panic::catch_unwind(|| mod_toggle::list_in(&crate::paths::data_dir(), &key.0)).unwrap_or_default();
            *slot.lock().unwrap() = Some((key, list));
            ctx.request_repaint();
        });
    }

    /// Liga/desliga na lista na hora e renomeia os arquivos em segundo plano.
    fn switch_mods(&mut self, ctx: &egui::Context, ids: &[String], on: bool) {
        let Some((slug, _)) = self.mods.key.clone() else { return };
        let mut changes = Vec::new();
        for m in self.mods.list.iter_mut().filter(|m| ids.contains(&m.id)) {
            m.on = on;
            changes.push((m.id.clone(), m.file.clone(), on));
        }
        self.mods.pending = true;
        self.mods.error = None;
        self.mods.reload |= self.mods.loading;
        let (slot, ctx) = (self.mods.written.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(|| mod_toggle::set_in(&crate::paths::data_dir(), &slug, &changes))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("erro interno ao mexer nos mods")));
            *slot.lock().unwrap() = Some(r.map_err(|e| format!("{e:#}")));
            ctx.request_repaint();
        });
    }

    /// O botão "Mods 36/37 ›" e o menu dele. `at` é o meio da borda esquerda do botão.
    pub(crate) fn mods_button(&mut self, ui: &mut egui::Ui, at: Pos2, slug: &str, pack_version: &str) {
        let ctx = ui.ctx().clone();
        let key = (slug.to_string(), pack_version.to_string());
        if self.mods.key.as_ref().is_some_and(|k| k.0 != slug) {
            (self.mods.ask, self.mods.notice, self.mods.error) = (None, None, None);
        }
        if !self.mods.loading && !self.mods.pending && (self.mods.reload || self.mods.key.as_ref() != Some(&key)) {
            self.load_mods(&ctx, key);
        }
        let ready = self.mods.key.as_ref().is_some_and(|k| k.0 == slug);
        let count = if ready { format!("{}/{}", self.mods.list.iter().filter(|m| m.on).count(), self.mods.list.len()) } else { String::new() };

        let id = egui::Id::unique(MENU);
        let p = ui.painter();
        let name = p.layout_no_wrap("Mods".to_string(), glass::font("semibold", 13.0), Color32::WHITE);
        let num = p.layout_no_wrap(count.clone(), FontId::proportional(13.0), Color32::from_white_alpha(199));
        let gap = if count.is_empty() { 0.0 } else { 8.0 };
        let w = 14.0 + 16.0 + 8.0 + name.size().x + gap + num.size().x + 8.0 + 8.0 + 14.0;
        let r = Rect::from_min_size(pos2(at.x, at.y - 20.0), vec2(w, 40.0));
        let button = ui.interact(r, id.with("button"), egui::Sense::click());
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Mods {count}")));
        let open = egui::Popup::is_id_open(&ctx, id);
        let fill = if open { Color32::from_rgb(58, 62, 76) } else { Color32::from_rgba_unmultiplied(24, 26, 34, 184) };
        let p = ui.painter();
        p.rect(r, 20, fill, Stroke::new(1.0, Color32::from_white_alpha(if open || button.hovered() { 89 } else { 51 })), egui::StrokeKind::Inside);
        let stroke = Stroke::new(1.6, Color32::WHITE);
        let o = pos2(r.left() + 14.0, r.center().y - 8.0);
        let path = |pts: &[(f32, f32)]| pts.iter().map(|&(x, y)| o + vec2(x, y)).collect::<Vec<_>>();
        // o cubo: contorno, a face de cima e a aresta da frente
        p.add(Shape::closed_line(path(&[(8.0, 1.5), (14.0, 4.7), (14.0, 11.3), (8.0, 14.5), (2.0, 11.3), (2.0, 4.7)]), stroke));
        p.add(Shape::line(path(&[(2.0, 4.7), (8.0, 7.9), (14.0, 4.7)]), stroke));
        p.add(Shape::line(path(&[(8.0, 7.9), (8.0, 14.5)]), stroke));
        let mut x = r.left() + 38.0;
        for g in [name, num] {
            let width = g.size().x;
            p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
            x += width + gap;
        }
        let c = pos2(r.right() - 18.0, r.center().y);
        p.add(Shape::line(vec![c + vec2(-2.0, -4.0), c + vec2(2.0, 0.0), c + vec2(-2.0, 4.0)], Stroke::new(1.8, Color32::WHITE)));
        let button = button.on_hover_cursor(egui::CursorIcon::PointingHand);

        let area = menu_rect(ctx.content_rect(), r);
        egui::Popup::from_toggle_button_response(&button)
            .id(id)
            .anchor(area.min)
            .align(egui::RectAlign::BOTTOM_START)
            .align_alternatives(&[])
            .frame(glass::menu_frame())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                // 6 de margem e 1 de borda de cada lado
                let (rect, _) = ui.allocate_exact_size(area.size() - vec2(14.0, 14.0), egui::Sense::hover());
                self.mods_menu(ui, rect, ready);
            });
        let open = egui::Popup::is_id_open(&ctx, id);
        if open && !self.mods.was_open {
            self.mods.search.clear();
            (self.mods.ask, self.mods.notice) = (None, None);
            // uma leitura já em andamento serve: pedir outra jogaria o resultado dela fora
            self.mods.reload |= !self.mods.loading;
            ctx.request_repaint();
        }
        self.mods.was_open = open;
    }

    fn mods_menu(&mut self, ui: &mut egui::Ui, rect: Rect, ready: bool) {
        let bd = self.bd.clone();
        let accent = accent_of(&self.cfg);
        let phase = self.phase.lock().unwrap().clone();
        let busy = matches!(phase, Phase::Working | Phase::Playing);
        let list: &[ModEntry] = if ready { &self.mods.list } else { &[] };
        let soft = Color32::from_white_alpha(191);

        // cabeçalho
        let p = ui.painter();
        p.text(rect.min + vec2(10.0, 16.0), Align2::LEFT_CENTER, "Mods do modpack", glass::font("semibold", 15.0), Color32::WHITE);
        let total = if ready { format!("{} de {} ligados", list.iter().filter(|m| m.on).count(), list.len()) } else { "Carregando…".to_string() };
        p.text(rect.min + vec2(10.0, 36.0), Align2::LEFT_CENTER, total, FontId::proportional(12.0), soft);
        let field = Rect::from_min_size(pos2(rect.right() - 190.0, rect.top() + 8.0), vec2(180.0, 36.0));
        p.rect(field, 18, Color32::from_black_alpha(90), Stroke::new(1.0, Color32::from_white_alpha(77)), egui::StrokeKind::Inside);
        let edit = egui::TextEdit::singleline(&mut self.mods.search)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(14, 0)))
            .hint_text(egui::RichText::new("Buscar mod").size(13.0).color(soft))
            .font(FontId::proportional(13.0))
            .align(Align2::LEFT_CENTER)
            .min_size(field.size())
            .desired_width(field.width() - 28.0);
        ui.put(field, edit);
        let edge = Stroke::new(1.0, Color32::from_white_alpha(26));
        let wide = rect.x_range().expand(6.0);
        let list_top = rect.top() + HEAD_H - 6.0;
        ui.painter().hline(wide, list_top, edge);

        // rodapé: a altura depende do texto
        let asking = self.mods.ask.as_ref().filter(|_| !busy).and_then(|id| list.iter().find(|m| &m.id == id)).map(|m| {
            let ids = mod_toggle::dependents(list, &m.id);
            let names: Vec<&str> = ids.iter().filter_map(|d| list.iter().find(|x| &x.id == d)).map(|x| x.name.as_str()).collect();
            (need_text(&names, &m.name), m.id.clone(), ids)
        });
        // depois de recarregar, pode não haver mais quem dependa dele
        let asking = asking.filter(|a| !a.2.is_empty());
        let (text, color) = match (&phase, &asking, &self.mods.error, &self.mods.notice) {
            (Phase::Playing, ..) => ("Feche o jogo para ligar ou desligar mods.".to_string(), None),
            (Phase::Working, ..) => ("Espere a instalação terminar para mexer nos mods.".to_string(), None),
            (_, Some(a), ..) => (a.0.clone(), None),
            (_, _, Some(e), _) => (e.clone(), Some(Color32::from_rgb(255, 150, 150))),
            (_, _, _, Some(n)) => (n.clone(), None),
            _ => ("As mudanças valem na próxima vez que você abrir o jogo.".to_string(), None),
        };
        let off_label = asking.as_ref().map(|a| if a.2.len() > 1 { "Desligar todos" } else { "Desligar os dois" });
        let buttons_w = if off_label.is_some() { 78.0 + 8.0 + 116.0 + 8.0 } else { 0.0 };
        let galley = ui.painter().layout(text, FontId::proportional(12.0), color.unwrap_or(Color32::from_white_alpha(217)), rect.width() - 20.0 - buttons_w);
        let foot_h = (galley.size().y + 16.0).clamp(42.0, 80.0);
        let foot = rect.with_min_y(rect.bottom() - foot_h);
        let full = Rect::from_x_y_ranges(wide, egui::Rangef::new(foot.top(), rect.bottom() + 6.0));
        if asking.is_some() {
            ui.painter().rect_filled(full, egui::CornerRadius { nw: 0, ne: 0, sw: 17, se: 17 }, Color32::from_rgb(40, 43, 55));
        }
        ui.painter().hline(wide, foot.top(), edge);
        ui.painter().with_clip_rect(full).galley(pos2(foot.left() + 10.0, full.center().y - (galley.size().y / 2.0).min(full.height() / 2.0 - 4.0)), galley, Color32::WHITE);
        let (mut cancel, mut confirm) = (false, false);
        if let Some(label) = off_label {
            let at = Rect::from_min_size(pos2(foot.right() - 202.0, full.center().y - 16.0), vec2(202.0, 32.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::left_to_right(egui::Align::Center)));
            child.spacing_mut().item_spacing.x = 8.0;
            cancel = glass::button(&mut child, &bd, "Cancelar", vec2(78.0, 32.0), 12.0, None, true).clicked();
            confirm = glass::button(&mut child, &bd, label, vec2(116.0, 32.0), 12.0, Some(accent), !self.mods.pending).clicked();
        }

        // lista
        let needle = self.mods.search.trim().to_lowercase();
        let shown: Vec<&ModEntry> = list.iter().filter(|m| m.name.to_lowercase().contains(&needle)).collect();
        let area = Rect::from_min_max(pos2(rect.left(), list_top + 1.0), pos2(rect.right(), foot.top()));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        child.set_clip_rect(area.intersect(ui.clip_rect()));
        child.spacing_mut().item_spacing.y = 0.0;
        let mut clicked = None;
        if shown.is_empty() && ready {
            let text = if list.is_empty() { "Este modpack não tem mods." } else { "Nenhum mod com esse nome." };
            ui.painter().with_clip_rect(area).text(area.center_top() + vec2(0.0, 40.0), Align2::CENTER_CENTER, text, FontId::proportional(13.0), soft);
        }
        egui::ScrollArea::vertical().id_salt("mods").auto_shrink([false, false]).show_rows(&mut child, ROW_H, shown.len(), |ui, range| {
            for &m in &shown[range] {
                let locked = mod_toggle::locked(&m.id) && m.on;
                let enabled = !busy && !locked;
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), egui::Sense::hover());
                let r = ui.interact(row, egui::Id::unique(("mod-row", &m.id)), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, m.on, &m.name));
                let asked = asking.as_ref().is_some_and(|a| a.1 == m.id);
                if asked || (enabled && r.hovered()) {
                    ui.painter().rect_filled(row, 12, Color32::from_white_alpha(20));
                }
                let pic = Rect::from_center_size(pos2(row.left() + 26.0, row.center().y), vec2(32.0, 32.0));
                let dim = if m.on { 1.0 } else { 0.5 };
                match self.mods.icons.get(&m.id) {
                    Some(t) => egui::Image::new(t).corner_radius(8).tint(Color32::WHITE.gamma_multiply(dim)).paint_at(ui, pic),
                    None => {
                        ui.painter().rect_filled(pic, 8, Color32::from_white_alpha(26).gamma_multiply(dim));
                        ui.painter().text(pic.center(), Align2::CENTER_CENTER, crate::accounts::initial(&m.name), glass::font("semibold", 14.0), Color32::WHITE.gamma_multiply(dim));
                    }
                }
                let x = pic.right() + 12.0;
                let room = row.right() - 72.0 - x;
                let name_color = Color32::from_white_alpha(if m.on { 255 } else { 184 });
                glass::line(ui.painter(), pos2(x, row.center().y - 8.0), &m.name, glass::font("medium", 13.0), name_color, room);
                let sub = if locked { "Os outros mods precisam dele" } else { &m.version };
                glass::line(ui.painter(), pos2(x, row.center().y + 10.0), sub, FontId::proportional(11.0), Color32::from_white_alpha(173), room);
                let track = Rect::from_min_size(pos2(row.right() - 62.0, row.center().y - 15.0), vec2(52.0, 30.0));
                if locked {
                    padlock(ui.painter(), track.center());
                } else {
                    let before = ui.opacity();
                    if busy {
                        ui.multiply_opacity(0.45);
                    }
                    glass::switch(ui, &bd, accent, &r, track, m.on);
                    ui.set_opacity(before);
                }
                if enabled && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    clicked = Some(m.id.clone());
                }
            }
        });

        // ações (depois de desenhar)
        let ctx = ui.ctx().clone();
        if cancel {
            self.mods.ask = None;
            ctx.request_repaint();
        }
        if confirm && !self.mods.pending {
            if let Some((_, id, mut ids)) = asking {
                ids.push(id);
                self.mods.ask = None;
                self.mods.notice = None;
                self.switch_mods(&ctx, &ids, false);
            }
        }
        let Some(id) = clicked.filter(|_| !self.mods.pending) else { return };
        ctx.request_repaint();
        let Some(m) = self.mods.list.iter().find(|m| m.id == id) else { return };
        let (on, name) = (m.on, m.name.clone());
        (self.mods.ask, self.mods.notice) = (None, None);
        if on {
            if mod_toggle::dependents(&self.mods.list, &id).is_empty() {
                self.switch_mods(&ctx, &[id], false);
            } else {
                self.mods.ask = Some(id);
            }
            return;
        }
        let mut ids = mod_toggle::missing_deps(&self.mods.list, &id);
        if !ids.is_empty() {
            let names: Vec<&str> = ids.iter().filter_map(|d| self.mods.list.iter().find(|x| &x.id == d)).map(|x| x.name.as_str()).collect();
            self.mods.notice = Some(format!("Ligado junto: {}. {name} precisa disso.", join(&names)));
        }
        ids.push(id);
        self.switch_mods(&ctx, &ids, true);
    }
}

/// Cadeado (14×16) no lugar do interruptor do mod que não pode ser desligado.
fn padlock(p: &egui::Painter, c: Pos2) {
    let o = c - vec2(7.0, 8.0);
    let stroke = Stroke::new(1.6, Color32::from_white_alpha(204));
    let path = |pts: &[(f32, f32)]| pts.iter().map(|&(x, y)| o + vec2(x, y)).collect::<Vec<_>>();
    p.add(Shape::closed_line(path(&[(2.0, 7.0), (12.0, 7.0), (12.0, 14.5), (2.0, 14.5)]), stroke));
    p.add(Shape::line(path(&[(4.0, 7.0), (4.0, 4.5), (5.0, 2.4), (7.0, 1.5), (9.0, 2.4), (10.0, 4.5), (10.0, 7.0)]), stroke));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_stays_inside_the_window() {
        let win = |w, h| Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
        let button = |x, y| Rect::from_min_size(pos2(x, y), vec2(130.0, 40.0));
        let big = menu_rect(win(940.0, 600.0), button(346.0, 436.0));
        assert_eq!(big, Rect::from_min_size(pos2(484.0, 76.0), vec2(424.0, 408.0)));
        // janela mínima: acima do botão; e com o aviso de erro empurrando o botão para cima
        for (w, h, b) in [(760.0, 460.0, button(346.0, 296.0)), (760.0, 460.0, button(346.0, 222.0)), (940.0, 600.0, button(346.0, 362.0))] {
            let r = menu_rect(win(w, h), b);
            assert!(win(w, h).contains_rect(r), "{r:?}");
            assert!(!r.intersects(b), "{r:?} cobre o botão");
        }
    }

    #[test]
    fn footer_names_who_needs_the_mod() {
        assert_eq!(need_text(&["Iris"], "Sodium"), "Iris precisa do Sodium.");
        assert_eq!(need_text(&["X", "Y"], "Z"), "X e Y precisam do Z.");
        assert_eq!(need_text(&["X", "Y", "W", "V"], "Z"), "X e mais 3 precisam do Z.");
        assert_eq!(join(&["A", "B", "C"]), "A, B e C");
    }
}
