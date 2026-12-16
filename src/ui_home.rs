//! Tela inicial: os Ajustes no topo, o nome do modpack no meio e a barra inferior com o JOGAR.
use crate::ui_library::ellipsize;
use crate::{App, MODPACKS, PROFILE, Page, Phase, accent_of, glass, launcher, save_config};
use eframe::egui::{self, Align2, Color32, FontId, Rect, RichText, Shape, pos2, vec2};

const BAR_H: f32 = 84.0;

impl App {
    pub(crate) fn home_page(&mut self, ui: &mut egui::Ui) {
        let bd = self.bd.clone();
        let ctx = ui.ctx().clone();
        let accent = accent_of(&self.cfg);
        // um slug que não está na lista (config editado à mão) volta para o padrão
        let (slug, name) = MODPACKS.into_iter().find(|(s, _)| *s == self.cfg.modpack).unwrap_or(MODPACKS[0]);
        let phase = self.phase.lock().unwrap().clone();
        let ok = launcher::valid_nick(&self.cfg.nick);
        let title = name.to_string();

        let mut open = None;
        ui.horizontal(|ui| {
            ui.weak(format!("Phalanx {}", crate::update::VERSION));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glass::gear_button(ui, &bd, "Ajustes").clicked() {
                    open = Some(Page::Settings);
                }
                let repo = "https://github.com/TeamStardustBR/Phalanx";
                let mut url = None;
                if glass::button(ui, &bd, "Reportar bug", vec2(130.0, 40.0), 14.0, None, true).clicked() {
                    url = Some(format!("{repo}/issues/new"));
                }
                if glass::button(ui, &bd, "GitHub", vec2(90.0, 40.0), 14.0, None, true).clicked() {
                    url = Some(repo.to_string());
                }
                if let Some(url) = url {
                    if let Err(e) = std::process::Command::new(crate::ui_detail::opener_command(std::env::consts::OS)).arg(&url).spawn() {
                        eprintln!("não consegui abrir {url}: {e}");
                    }
                }
            });
        });
        ui.add_space(10.0);

        // de baixo para cima: a barra, o andamento e o banner com o que sobrar
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR_H), egui::Sense::hover());
            let g = glass::Glass { shadow: true, ..Default::default() };
            ui.painter().add(Shape::Vec(glass::glass_shapes(&bd, bar, 26.0, g)));
            let y = bar.center().y;
            // à esquerda: a escolha do modpack, como o seletor de versão do launcher do Minecraft
            let packs: Vec<_> = MODPACKS
                .into_iter()
                .map(|(s, n)| {
                    let url = self.metas.get(s).and_then(|m| m.icon_url.clone());
                    let version = self.instances.get(s).and_then(|i| i.as_ref()).map_or_else(|| "Não instalado".to_string(), |i| format!("Minecraft {}", i.mc));
                    (s, n, version, url.and_then(|u| self.icons.get(&u)))
                })
                .collect();
            let left = Rect::from_min_size(pos2(bar.left() + 12.0, y - 28.0), vec2(224.0, 56.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(left));
            let mut chosen = slug;
            child.add_enabled_ui(!matches!(phase, Phase::Working | Phase::Playing), |ui| {
                let (_, n, version, pic) = packs.iter().find(|p| p.0 == slug).expect("slug veio de MODPACKS");
                let button = pack_row(ui, left.width(), n, version, pic.as_ref(), None, true);
                // a lista abre para cima: a barra fica no rodapé
                egui::Popup::menu(&button).align(egui::RectAlign::TOP_START).gap(6.0).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (s, n, version, pic) in &packs {
                        let fill = (*s == slug).then_some(accent);
                        if pack_row(ui, left.width(), n, version, pic.as_ref(), fill, false).clicked() {
                            chosen = s;
                        }
                    }
                });
            });
            if chosen != slug {
                self.cfg.modpack = chosen.to_string();
                save_config(&self.cfg);
                // o erro era do outro modpack
                let mut phase = self.phase.lock().unwrap();
                if matches!(*phase, Phase::Error(_)) {
                    *phase = Phase::Idle;
                }
            }

            // o segundo clique vale por 4 s; fora do jogo não há o que confirmar
            let playing = matches!(phase, Phase::Playing);
            self.kill_asked = self.kill_asked.filter(|t| playing && t.elapsed().as_secs() < 4);
            let (label, tint) = match phase {
                Phase::Working => ("INSTALANDO", accent),
                Phase::Playing if self.kill_asked.is_some() => ("CONFIRMAR", Color32::from_rgb(200, 60, 60)),
                Phase::Playing => ("FECHAR JOGO", Color32::from_rgb(160, 60, 60)),
                _ => ("JOGAR", accent),
            };
            let enabled = playing || (!matches!(phase, Phase::Working) && ok);
            let size = vec2(200.0, 52.0);
            let at = Rect::from_center_size(bar.center(), size);
            // new_child não mexe no cursor do layout (scope_builder comeria o espaço acima da barra)
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
            if glass::button(&mut child, &bd, label, size, 19.0, Some(tint), enabled).clicked() {
                if !playing {
                    self.play(&ctx, slug);
                } else if self.kill_asked.is_some() {
                    launcher::STOP_GAME.store(true, std::sync::atomic::Ordering::Relaxed);
                } else {
                    self.kill_asked = Some(std::time::Instant::now());
                }
            }

            // à direita: o nick (ou, com o Perfil ligado, a conta em uso, que abre o Perfil)
            let right = Rect::from_center_size(pos2(bar.right() - 112.0, y), vec2(192.0, 40.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(right));
            if PROFILE {
                let nick = ellipsize(&self.cfg.nick, 16);
                if glass::button(&mut child, &bd, &nick, right.size(), 14.0, None, true).on_hover_text("Trocar de conta").clicked() {
                    open = Some(Page::Profile);
                }
            } else {
                let edit = egui::TextEdit::singleline(&mut self.cfg.nick)
                    .hint_text("Seu nick")
                    .char_limit(16)
                    .margin(egui::Margin::symmetric(12, 10))
                    .desired_width(right.width() - 24.0);
                if child.add_enabled(!matches!(phase, Phase::Working | Phase::Playing), edit).changed() {
                    save_config(&self.cfg);
                }
            }

            ui.add_space(12.0);
            let update = crate::update::status();
            if let Some(m) = update.message().filter(|_| !matches!(update, crate::update::Status::Checked(_))) {
                ui.add(egui::Label::new(RichText::new(m).weak()).wrap().selectable(true));
                ui.add_space(8.0);
            }
            match &phase {
                Phase::Working => {
                    let p = launcher::PROGRESS.lock().unwrap().clone();
                    let frac = launcher::overall_progress(&p);
                    glass::progress(ui, &bd, frac, &format!("{} — {:.0}%", p.text, frac * 100.0), accent);
                    ui.add_space(12.0);
                }
                Phase::Error(e) => {
                    // altura fixa: erro comprido rola em vez de empurrar o banner para fora
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), egui::Sense::hover());
                    ui.painter().add(Shape::Vec(glass::material_shapes(&bd, r, 18.0)));
                    let inner = egui::UiBuilder::new().max_rect(r.shrink2(vec2(14.0, 10.0))).layout(egui::Layout::top_down(egui::Align::Min));
                    ui.scope_builder(inner, |ui| {
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(e).color(Color32::from_rgb(255, 150, 150))).wrap());
                        });
                    });
                    ui.add_space(12.0);
                }
                Phase::Playing if self.kill_asked.is_some() => {
                    ui.weak("O que não foi salvo no jogo se perde. Clique em CONFIRMAR para fechar.");
                    ui.add_space(8.0);
                }
                Phase::Idle | Phase::Playing => {}
            }
            if !ok {
                ui.weak("Nick: 3 a 16 letras, números ou _ (digite no campo à direita)");
                ui.add_space(8.0);
            }

            // sem cartão: o fundo (a arte) vai de ponta a ponta, só o nome por cima
            let (hero, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
            ui.painter().text(hero.center(), Align2::CENTER_CENTER, title, FontId::proportional(40.0), Color32::WHITE);
        });
        if let Some(page) = open {
            self.go(page);
        }
    }
}

/// Uma linha do seletor: ícone, nome e versão. `chevron` marca o botão que abre a lista;
/// `fill` destaca o item escolhido dentro dela.
fn pack_row(
    ui: &mut egui::Ui,
    width: f32,
    name: &str,
    version: &str,
    icon: Option<&egui::TextureHandle>,
    fill: Option<Color32>,
    chevron: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 56.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), format!("{name}, {version}")));
    let back = fill.or_else(|| resp.hovered().then(|| Color32::from_white_alpha(28)));
    if let Some(c) = back {
        ui.painter().rect_filled(rect, 12, c);
    }
    let pic = Rect::from_center_size(pos2(rect.left() + 28.0, rect.center().y), vec2(36.0, 36.0));
    match icon {
        Some(t) => egui::Image::new(t).corner_radius(8).paint_at(ui, pic),
        None => {
            ui.painter().rect_filled(pic, 8, Color32::from_white_alpha(20));
        }
    }
    let p = ui.painter();
    let (x, y) = (pic.right() + 10.0, rect.center().y);
    p.text(pos2(x, y - 9.0), Align2::LEFT_CENTER, name, FontId::proportional(14.0), Color32::WHITE);
    p.text(pos2(x, y + 10.0), Align2::LEFT_CENTER, version, FontId::proportional(12.0), Color32::from_white_alpha(200));
    if chevron {
        let c = pos2(rect.right() - 14.0, y);
        let up = vec![c + vec2(-5.0, 2.5), c + vec2(0.0, -2.5), c + vec2(5.0, 2.5)];
        p.add(Shape::line(up, egui::Stroke::new(1.8, Color32::from_white_alpha(220))));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
