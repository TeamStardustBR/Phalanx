//! Página Biblioteca: o Stardust RP no topo e, abaixo, as cartas dos outros modpacks.
use crate::{App, Page, Phase, accent_of, glass, launcher, library, modrinth};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Shape, Stroke, pos2, vec2};
use std::sync::{Arc, Mutex};

const CARD_W: f32 = 164.0;
const CARD_H: f32 = 210.0;
const GAP: f32 = 16.0;
const PLAY_SIZE: f32 = 52.0;

/// Quantas cartas cabem na largura disponível (sempre pelo menos 1).
pub fn grid_columns(avail: f32, card_w: f32, gap: f32) -> usize {
    (((avail + gap) / (card_w + gap)).floor() as usize).max(1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardZone {
    /// O círculo de vidro ▶ no centro do ícone: joga.
    PlayIcon,
    /// O resto da carta: abre os detalhes.
    Body,
    Outside,
}

pub fn card_zone(card: Rect, play: Rect, pos: Pos2) -> CardZone {
    if play.contains(pos) {
        CardZone::PlayIcon
    } else if card.contains(pos) {
        CardZone::Body
    } else {
        CardZone::Outside
    }
}

/// Corta o texto em `max` caracteres, com reticências (sem partir um caractere no meio).
pub fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

pub(crate) fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Tudo que o botão "Adicionar" faz (numa thread): entende o que foi digitado, consulta o Modrinth,
/// confere se serve para o launcher e só então põe na biblioteca. O erro já vem em português.
pub(crate) fn add_modpack(text: &str, library: &Arc<Mutex<library::Library>>) -> Result<(String, modrinth::ProjectMeta), String> {
    let slug = modrinth::parse_input(text).map_err(|e| e.to_string())?;
    if library.lock().unwrap().get(&slug).is_some() {
        return Err(library::LibraryError::Duplicate.to_string());
    }
    let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    let (meta, versions) = rt
        .block_on(async {
            let client = launcher::http_client()?;
            let meta = modrinth::fetch_meta(&client, &slug).await?;
            let versions = modrinth::fetch_versions(&client, &meta.slug).await?;
            Ok::<_, anyhow::Error>((meta, versions))
        })
        .map_err(|e| {
            if e.downcast_ref::<reqwest::Error>().is_some() {
                "não consegui falar com o Modrinth (sem internet?)".to_string()
            } else {
                e.to_string()
            }
        })?;
    modrinth::check_compatible(&meta, &versions)?;
    let canonical = meta.slug.to_ascii_lowercase();
    {
        let mut lib = library.lock().unwrap();
        lib.add(&canonical, now_unix()).map_err(|e| e.to_string())?;
        lib.save(&library::library_path()).map_err(|e| e.to_string())?;
    }
    let _ = modrinth::save_meta(&meta);
    Ok((canonical, meta))
}

fn error_label(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(Color32::from_rgb(255, 150, 150))).wrap());
}

impl App {
    pub(crate) fn library_page(&mut self, ui: &mut egui::Ui) {
        let bd = self.bd.clone();
        ui.add_space(8.0);
        ui.label(RichText::new("Biblioteca").size(24.0));
        ui.add_space(14.0);

        self.stardust_card(ui, &bd);
        ui.add_space(22.0);

        ui.horizontal(|ui| {
            ui.label(RichText::new("Meus modpacks").size(18.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glass::button(ui, &bd, "Adicionar", vec2(120.0, 36.0), 15.0, None, true).clicked() {
                    self.add_open = !self.add_open;
                    self.add_error = None;
                }
            });
        });
        ui.add_space(10.0);
        if self.add_open {
            self.add_panel(ui, &bd);
            ui.add_space(12.0);
        }
        self.task_status(ui, &bd);
        self.cards_grid(ui, &bd);
    }

    /// O cartão fixo do Stardust RP (com o botão JOGAR e o progresso).
    fn stardust_card(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop) {
        let ctx = ui.ctx().clone();
        let phase = self.phase.lock().unwrap().clone();
        let busy = matches!(phase, Phase::Working | Phase::Playing);
        let task = self.active_slug.lock().unwrap().clone();
        let mine = task.as_deref().is_none_or(|t| t == library::DEFAULT_SLUG);
        let accent = accent_of(&self.cfg);

        let slug = library::DEFAULT_SLUG;
        let meta = self.metas.get(slug).cloned();
        let title = meta.as_ref().map_or_else(|| slug.to_string(), |m| m.title.clone());
        let mc_line = match self.instances.get(slug).and_then(|i| i.as_ref()) {
            Some(i) => format!("Fabric · Minecraft {}", i.mc),
            None => "Fabric · não instalado".to_string(),
        };
        let icon = meta.and_then(|m| m.icon_url).and_then(|u| self.icons.get(&u));

        // conteúdo = material padrão (não é vidro); só os controles por cima são vidro
        glass::material_card(ui, bd, 28.0, 20, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                match &icon {
                    Some(t) => {
                        ui.add(egui::Image::new(t).fit_to_exact_size(vec2(96.0, 96.0)).corner_radius(20));
                    }
                    None => {
                        let (r, _) = ui.allocate_exact_size(vec2(96.0, 96.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 20, Color32::from_white_alpha(20));
                    }
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    ui.label(RichText::new(&title).size(26.0));
                    ui.label(RichText::new(&mc_line).weak());
                });
            });

            ui.add_space(20.0);
            if mine {
                match &phase {
                    Phase::Working => {
                        let p = launcher::PROGRESS.lock().unwrap().clone();
                        let frac = launcher::overall_progress(&p);
                        glass::progress(ui, bd, frac, &format!("{} — {:.0}%", p.text, frac * 100.0), accent);
                        ui.add_space(14.0);
                    }
                    Phase::Playing => {
                        ui.label("Jogo aberto. Bom jogo!");
                        ui.add_space(14.0);
                    }
                    Phase::Error(e) => {
                        error_label(ui, e);
                        ui.add_space(14.0);
                    }
                    Phase::Idle => {}
                }
            }

            let ok = launcher::valid_nick(&self.cfg.nick);
            ui.horizontal(|ui| {
                if glass::button(ui, bd, "JOGAR", vec2(190.0, 48.0), 18.0, Some(accent), !busy && ok).clicked() {
                    self.play(&ctx, slug);
                }
                if !ok {
                    ui.weak("Nick: 3 a 16 letras, números ou _");
                }
            });
        });
    }

    /// Progresso, "jogando" ou erro da tarefa de um modpack que NÃO é o Stardust (o Stardust mostra no próprio cartão).
    fn task_status(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop) {
        let Some(slug) = self.active_slug.lock().unwrap().clone().filter(|s| s != library::DEFAULT_SLUG) else {
            return;
        };
        let phase = self.phase.lock().unwrap().clone();
        if matches!(phase, Phase::Idle) {
            return;
        }
        let name = self.metas.get(&slug).map_or_else(|| slug.clone(), |m| m.title.clone());
        let accent = accent_of(&self.cfg);
        glass::material_card(ui, bd, 24.0, 18, |ui| {
            ui.set_width(ui.available_width());
            match &phase {
                Phase::Working => {
                    let p = launcher::PROGRESS.lock().unwrap().clone();
                    let frac = launcher::overall_progress(&p);
                    ui.label(format!("Instalando {name}"));
                    ui.add_space(8.0);
                    glass::progress(ui, bd, frac, &format!("{} — {:.0}%", p.text, frac * 100.0), accent);
                }
                Phase::Playing => {
                    ui.label(format!("Jogando {name}…"));
                }
                Phase::Error(e) => error_label(ui, e),
                Phase::Idle => {}
            }
        });
        ui.add_space(12.0);
    }

    fn add_panel(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop) {
        let ctx = ui.ctx().clone();
        let accent = accent_of(&self.cfg);
        glass::material_card(ui, bd, 24.0, 18, |ui| {
            ui.set_width(ui.available_width());
            ui.label("Link ou slug do Modrinth");
            ui.add_space(6.0);
            let edit = egui::TextEdit::singleline(&mut self.add_text)
                .hint_text("https://modrinth.com/modpack/…")
                .margin(egui::Margin::symmetric(12, 9))
                .desired_width(f32::INFINITY);
            let r = ui.add_enabled(!self.add_busy, edit);
            if let Some(e) = &self.add_error {
                ui.add_space(6.0);
                error_label(ui, e);
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let can = !self.add_busy && !self.add_text.trim().is_empty();
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let label = if self.add_busy { "Adicionando…" } else { "Adicionar" };
                if glass::button(ui, bd, label, vec2(140.0, 38.0), 15.0, Some(accent), can).clicked() || (enter && can) {
                    self.submit_add(&ctx);
                }
                if glass::button(ui, bd, "Cancelar", vec2(110.0, 38.0), 15.0, None, !self.add_busy).clicked() {
                    self.add_open = false;
                    self.add_error = None;
                }
                // sem o link na mão: procura no Descobrir (o Instalar de lá adiciona e baixa)
                if glass::button(ui, bd, "Procurar no Descobrir", vec2(200.0, 38.0), 15.0, None, !self.add_busy).clicked() {
                    self.add_open = false;
                    self.add_error = None;
                    self.page = Page::Discover;
                }
            });
        });
    }

    /// Dispara o "Adicionar" numa thread; o resultado volta por `add_result` e a interface o recolhe.
    pub(crate) fn submit_add(&mut self, ctx: &egui::Context) {
        if self.add_busy {
            return;
        }
        self.add_busy = true;
        self.add_error = None;
        let (text, library, result, ctx) = (self.add_text.clone(), self.library.clone(), self.add_result.clone(), ctx.clone());
        std::thread::spawn(move || {
            *result.lock().unwrap() = Some(add_modpack(&text, &library));
            ctx.request_repaint();
        });
    }

    fn cards_grid(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop) {
        let others: Vec<String> = {
            let lib = self.library.lock().unwrap();
            lib.entries().iter().filter(|e| e.slug != library::DEFAULT_SLUG).map(|e| e.slug.clone()).collect()
        };
        if others.is_empty() {
            ui.weak("Você ainda não adicionou nenhum modpack. Use “Adicionar” e cole o link do Modrinth.");
            return;
        }
        let busy = matches!(*self.phase.lock().unwrap(), Phase::Working | Phase::Playing);
        // linhas montadas à mão (o egui::Grid dava largura de sobra à 1ª coluna): cada linha é um
        // `horizontal` com `grid_columns` cartas e o mesmo espaçamento entre linhas e colunas
        let cols = grid_columns(ui.available_width(), CARD_W, GAP);
        for row in others.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for slug in row {
                    self.card(ui, bd, slug, busy);
                }
            });
            ui.add_space(GAP);
        }
    }

    /// Uma carta: ícone, título e Minecraft (ou "Não instalado"). Ao passar o mouse aparece o ▶ de vidro
    /// sobre o ícone: clicar nele joga; clicar no resto da carta abre os detalhes.
    fn card(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop, slug: &str, busy: bool) {
        let ctx = ui.ctx().clone();
        let accent = accent_of(&self.cfg);
        let (rect, resp) = ui.allocate_exact_size(vec2(CARD_W, CARD_H), egui::Sense::click());
        let meta = self.metas.get(slug).cloned();
        let title = meta.as_ref().map_or_else(|| slug.to_string(), |m| m.title.clone());
        let sub = match self.instances.get(slug).and_then(|i| i.as_ref()) {
            Some(i) => format!("Fabric {}", i.mc),
            None => "Não instalado".to_string(),
        };
        let icon = meta.and_then(|m| m.icon_url).and_then(|u| self.icons.get(&u));

        let side = CARD_W - 32.0;
        let icon_rect = Rect::from_min_size(rect.min + vec2(16.0, 16.0), vec2(side, side));
        let play_full = Rect::from_center_size(icon_rect.center(), vec2(PLAY_SIZE, PLAY_SIZE));
        let hov = ctx.animate_bool_with_time(resp.id.with("hov"), resp.hovered(), bd.t(0.15));

        ui.painter().add(Shape::Vec(glass::material_shapes(bd, rect, 22.0)));
        match &icon {
            Some(t) => {
                // paint_at só desenha (ui.put moveria o cursor do layout para dentro da carta e comeria o espaçamento)
                egui::Image::new(t).corner_radius(18).paint_at(ui, icon_rect);
            }
            None => {
                ui.painter().rect_filled(icon_rect, 18, Color32::from_white_alpha(20));
            }
        }
        let p = ui.painter();
        p.text(
            pos2(rect.left() + 16.0, icon_rect.bottom() + 12.0),
            egui::Align2::LEFT_TOP,
            ellipsize(&title, 17),
            egui::FontId::proportional(16.0),
            Color32::WHITE,
        );
        p.text(
            pos2(rect.left() + 16.0, icon_rect.bottom() + 36.0),
            egui::Align2::LEFT_TOP,
            ellipsize(&sub, 22),
            egui::FontId::proportional(13.0),
            Color32::from_white_alpha(170),
        );
        if hov > 0.0 {
            p.rect_filled(icon_rect, 18, Color32::from_black_alpha((90.0 * hov) as u8));
            let s = PLAY_SIZE * hov;
            if s > 8.0 {
                let r = Rect::from_center_size(icon_rect.center(), vec2(s, s));
                let can_play = !busy && launcher::valid_nick(&self.cfg.nick);
                let glow = resp.hover_pos().filter(|p| can_play && r.contains(*p)).map(|p| (p, hov));
                p.add(Shape::Vec(glass::glass_shapes(
                    bd,
                    r,
                    s / 2.0,
                    glass::Glass { shadow: true, tint: can_play.then_some(accent), glow, ..Default::default() },
                )));
                let (c, k) = (r.center(), s / PLAY_SIZE);
                let tri = vec![c + vec2(-6.0 * k, -9.0 * k), c + vec2(-6.0 * k, 9.0 * k), c + vec2(9.0 * k, 0.0)];
                p.add(Shape::convex_polygon(tri, Color32::WHITE, Stroke::NONE));
            }
        }

        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                match card_zone(rect, play_full, pos) {
                    CardZone::PlayIcon if !busy && launcher::valid_nick(&self.cfg.nick) => self.play(&ctx, slug),
                    CardZone::PlayIcon | CardZone::Outside => {}
                    CardZone::Body => self.page = Page::Detail(slug.to_string()),
                }
            }
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Rect, pos2};

    #[test]
    fn grid_columns_fits_and_never_zero() {
        assert_eq!(grid_columns(560.0, 160.0, 16.0), 3);
        assert_eq!(grid_columns(352.0, 160.0, 16.0), 2);
        assert_eq!(grid_columns(100.0, 160.0, 16.0), 1);
        assert_eq!(grid_columns(0.0, 160.0, 16.0), 1);
        assert_eq!(grid_columns(f32::NAN, 160.0, 16.0), 1);
    }

    #[test]
    fn ellipsize_is_char_safe() {
        assert_eq!(ellipsize("curto", 10), "curto");
        assert_eq!(ellipsize("Fabulously Optimized Mega", 10), "Fabulousl…", "o limite inclui a reticência");
        assert_eq!(ellipsize("ããããããã", 4), "ããã…", "sem partir caractere no meio");
        assert_eq!(ellipsize("", 3), "");
        assert_eq!(ellipsize("abc", 0), "…".to_string());
    }

    #[test]
    fn card_zone_play_icon_vs_body() {
        let card = Rect::from_min_max(pos2(0.0, 0.0), pos2(160.0, 200.0));
        let play = Rect::from_min_max(pos2(54.0, 54.0), pos2(106.0, 106.0));
        assert_eq!(card_zone(card, play, pos2(80.0, 80.0)), CardZone::PlayIcon);
        assert_eq!(card_zone(card, play, pos2(20.0, 20.0)), CardZone::Body, "dentro do ícone, fora do círculo ▶");
        assert_eq!(card_zone(card, play, pos2(10.0, 190.0)), CardZone::Body);
        assert_eq!(card_zone(card, play, pos2(-5.0, -5.0)), CardZone::Outside);
        assert_eq!(card_zone(card, play, pos2(161.0, 80.0)), CardZone::Outside);
    }
}
