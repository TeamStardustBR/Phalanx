//! Tela inicial: os Ajustes no topo, o nome do modpack no meio e a barra inferior com o JOGAR.
use crate::accounts::{self, Kind};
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
            ui.set_min_height(44.0);
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(vec2(28.0, 28.0)));
            ui.label(RichText::new("Phalanx").font(glass::font("semibold", 15.0)).color(Color32::WHITE));
            ui.label(RichText::new(crate::update::VERSION).size(12.0).color(Color32::from_white_alpha(166)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if glass::gear_button(ui, &bd, "Ajustes").clicked() {
                    open = Some(Page::Settings);
                }
                let repo = "https://github.com/TeamStardustBR/Phalanx";
                let mut url = None;
                for (text, path) in [("Reportar bug", "/issues/new"), ("GitHub", "")] {
                    let font = FontId::proportional(14.0);
                    let w = ui.painter().layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE).size().x + 38.0;
                    if glass::btn(ui, &bd, text, vec2(w, 40.0), font, glass::CHROME, 41).clicked() {
                        url = Some(format!("{repo}{path}"));
                    }
                }
                if let crate::update::Status::Available(v, ..) = crate::update::status()
                    && glass::update_button(ui, &bd, accent, &format!("Atualizar para {v} e reiniciar")).clicked()
                {
                    crate::update::apply(&ctx);
                }
                if let Some(url) = url {
                    if let Err(e) = std::process::Command::new(crate::ui_detail::opener_command(std::env::consts::OS)).arg(&url).spawn() {
                        eprintln!("não consegui abrir {url}: {e}");
                    }
                }
            });
        });

        // de baixo para cima: a barra, o andamento e o banner com o que sobrar
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR_H), egui::Sense::hover());
            ui.painter().add(Shape::Vec(glass::panel(&bd, bar, 26.0, 41, true)));
            let y = bar.center().y;
            // à esquerda: a escolha do modpack, como o seletor de versão do launcher do Minecraft
            let side = (bar.width() - 200.0 - 48.0) / 2.0;
            let packs: Vec<_> = MODPACKS
                .into_iter()
                .map(|(s, n)| {
                    let url = self.metas.get(s).and_then(|m| m.icon_url.clone());
                    let version = self.instances.get(s).and_then(|i| i.as_ref()).map_or_else(|| "Não instalado".to_string(), |i| format!("Minecraft {}", i.mc));
                    (s, n, version, url.and_then(|u| self.icons.get(&u)))
                })
                .collect();
            let left = Rect::from_min_size(pos2(bar.left() + 12.0, y - 28.0), vec2((side - 52.0).min(240.0), 56.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(left));
            let mut chosen = slug;
            if matches!(phase, Phase::Working | Phase::Playing) {
                child.multiply_opacity(0.5);
            }
            child.add_enabled_ui(!matches!(phase, Phase::Working | Phase::Playing), |ui| {
                let (_, n, version, pic) = packs.iter().find(|p| p.0 == slug).expect("slug veio de MODPACKS");
                let button = pack_row(ui, left.width(), n, version, false, |ui, at| match pic {
                    Some(t) => egui::Image::new(t).corner_radius(8).paint_at(ui, at),
                    None => {
                        ui.painter().rect_filled(at, 8, Color32::from_white_alpha(31));
                    }
                });
                // a lista abre para cima: a barra fica no rodapé
                egui::Popup::menu(&button).frame(glass::menu_frame()).align(egui::RectAlign::TOP_START).gap(12.0).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (s, n, _, _) in &packs {
                        let fill = if *s == slug { accent } else { Color32::TRANSPARENT };
                        if pack_item(ui, left.width() - 14.0, n, fill).clicked() {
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

            let at = Rect::from_center_size(pos2(left.right() + 30.0, y), vec2(44.0, 44.0));
            if glass::console_button(&mut ui.new_child(egui::UiBuilder::new().max_rect(at)), &bd, "Console da JVM").clicked() {
                open = Some(Page::Console);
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
            let working = matches!(phase, Phase::Working).then(|| launcher::PROGRESS.lock().unwrap().clone());
            let bar_text = working.as_ref().map(|p| format!("{} — {:.0}%", p.text, launcher::overall_progress(p) * 100.0));
            let progress = working.as_ref().zip(bar_text.as_deref()).map(|(p, t)| (launcher::overall_progress(p), t));
            let size = vec2(200.0, 58.0);
            let at = Rect::from_center_size(bar.center(), size);
            // new_child não mexe no cursor do layout (scope_builder comeria o espaço acima da barra)
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
            if glass::play_button(&mut child, &bd, label, size, if label.len() > 6 { 15.0 } else { 20.0 }, tint, tint == accent, enabled, progress).clicked() {
                if !playing {
                    self.play(&ctx, slug);
                } else if self.kill_asked.is_some() {
                    launcher::STOP_GAME.store(true, std::sync::atomic::Ordering::Relaxed);
                } else {
                    self.kill_asked = Some(std::time::Instant::now());
                }
            }

            // à direita: a conta em uso, que abre o menu de contas (sem Perfil, o campo do nick)
            let w = side.min(210.0);
            let right = Rect::from_min_size(pos2(bar.right() - 12.0 - w, y - 29.0), vec2(w, 58.0));
            if PROFILE {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(right.left(), y - 28.0), vec2(w, 56.0))));
                self.profile_button(&mut child, w, bar.top());
            } else {
                let field = Rect::from_min_max(pos2(right.left(), right.bottom() - 40.0), right.max);
                ui.painter().text(right.min + vec2(2.0, 0.0), Align2::LEFT_TOP, "Jogando como", glass::font("medium", 11.0), Color32::from_white_alpha(184));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field));
                ui.painter().rect(field, 20, Color32::from_black_alpha(90), egui::Stroke::new(1.0, Color32::from_white_alpha(61)), egui::StrokeKind::Inside);
                let edit = egui::TextEdit::singleline(&mut self.cfg.nick)
                    .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(14, 0)))
                    .hint_text(RichText::new("Seu nick").color(Color32::from_white_alpha(158)))
                    .font(FontId::proportional(14.0))
                    .char_limit(16)
                    .align(egui::Align2::LEFT_CENTER)
                    .min_size(vec2(0.0, 40.0))
                    .desired_width(w - 28.0);
                // grava ao sair do campo (Enter ou clique fora), não a cada tecla
                if child.add_enabled(!matches!(phase, Phase::Working | Phase::Playing), edit).lost_focus() {
                    save_config(&self.cfg);
                }
            }

            let update = crate::update::status();
            if let Some(m) = update.message().filter(|_| !matches!(update, crate::update::Status::Checked(_) | crate::update::Status::Available(..))) {
                ui.add_space(10.0);
                ui.add(egui::Label::new(RichText::new(m).size(13.0).color(Color32::from_white_alpha(178))).wrap().selectable(true));
            }
            match &phase {
                Phase::Error(e) => {
                    // altura fixa: erro comprido rola em vez de empurrar o banner para fora
                    ui.add_space(12.0);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), egui::Sense::hover());
                    ui.painter().rect(r, 18, Color32::from_rgba_unmultiplied(44, 20, 26, 224), egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 150, 150, 77)), egui::StrokeKind::Inside);
                    let inner = egui::UiBuilder::new().max_rect(r.shrink2(vec2(14.0, 10.0))).layout(egui::Layout::top_down(egui::Align::Min));
                    ui.scope_builder(inner, |ui| {
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(e).size(13.0).color(Color32::from_rgb(255, 150, 150))).wrap());
                        });
                    });
                }
                Phase::Playing if self.kill_asked.is_some() => {
                    ui.add_space(10.0);
                    ui.allocate_ui_with_layout(vec2(ui.available_width(), 16.0), egui::Layout::top_down(egui::Align::Center), |ui| ui.label(RichText::new("O que não foi salvo no jogo se perde. Clique em CONFIRMAR para fechar.").size(13.0).color(Color32::from_white_alpha(191))));
                }
                Phase::Idle | Phase::Working | Phase::Playing => {}
            }
            if !ok {
                ui.add_space(10.0);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 16.0), egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new("Nick: 3 a 16 letras, números ou _").size(13.0).color(Color32::from_white_alpha(191))));
            }

            // o modpack no canto inferior esquerdo, sobre o céu: ícone, nome e situação
            let (hero, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
            let installed = self.instances.get(slug).and_then(|i| i.as_ref()).map(|i| format!("Minecraft {}", i.mc));
            let status = match &phase {
                // com o jogo já instalado, conferir os arquivos não é "instalar": é preparar para abrir
                Phase::Working if installed.is_some() => ("Abrindo o jogo", Color32::from_rgb(251, 191, 36)),
                Phase::Working => ("Instalando", Color32::from_rgb(251, 191, 36)),
                Phase::Playing => ("Em jogo", Color32::from_rgb(74, 222, 128)),
                Phase::Error(_) => ("Algo deu errado", Color32::from_rgb(255, 150, 150)),
                Phase::Idle if installed.is_some() => ("Pronto para jogar", Color32::from_rgb(74, 222, 128)),
                Phase::Idle => ("Não instalado", Color32::from_rgb(156, 163, 175)),
            };
            let p = ui.painter();
            let mut x = hero.left() + 8.0;
            let chips_y = hero.bottom() - 22.0 - 30.0;
            let chips = installed.iter().map(|v| (v.as_str(), None)).chain([(status.0, Some(status.1))]);
            for (text, dot) in chips {
                let g = p.layout_no_wrap(text.to_string(), glass::font("medium", 13.0), Color32::WHITE);
                let lead = if dot.is_some() { 14.0 } else { 0.0 };
                let r = Rect::from_min_size(pos2(x, chips_y), vec2(g.size().x + lead + 28.0, 30.0));
                p.rect(r, 15, Color32::from_rgba_unmultiplied(24, 26, 34, 184), egui::Stroke::new(1.0, Color32::from_white_alpha(36)), egui::StrokeKind::Inside);
                if let Some(c) = dot {
                    p.circle_filled(pos2(r.left() + 17.5, r.center().y), 3.5, c);
                }
                p.galley(pos2(r.left() + 14.0 + lead, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
                x = r.right() + 8.0;
            }
            let title_box = Rect::from_min_size(pos2(hero.left() + 8.0, chips_y - 14.0 - 58.0), vec2(hero.width(), 58.0));
            let layout = |color: Color32| {
                let mut job = egui::text::LayoutJob::simple_singleline(title.clone(), glass::font("extrabold", 58.0), color);
                job.sections[0].format.extra_letter_spacing = -1.5;
                p.layout_job(job)
            };
            let g = layout(Color32::WHITE);
            let at = pos2(title_box.left(), title_box.center().y - g.size().y / 2.0);
            p.galley(at + vec2(0.0, 5.0), layout(Color32::from_black_alpha(90)), Color32::WHITE);
            p.galley(at, g, Color32::WHITE);
            let pic = Rect::from_min_size(pos2(title_box.left(), title_box.top() - 14.0 - 76.0), vec2(76.0, 76.0));
            let icon = self.metas.get(slug).and_then(|m| m.icon_url.clone()).and_then(|u| self.icons.get(&u));
            if let Some(t) = icon.filter(|_| pic.top() >= hero.top()) {
                p.add(egui::epaint::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(140) }.as_shape(pic, 20));
                egui::Image::new(&t).corner_radius(20).paint_at(ui, pic);
                ui.painter().rect_stroke(pic, 20, egui::Stroke::new(1.0, Color32::from_white_alpha(56)), egui::StrokeKind::Inside);
            }
            // o botão dos mods fecha a linha das etiquetas
            if let Some(v) = self.instances.get(slug).and_then(|i| i.as_ref()).map(|i| i.pack_version.clone()) {
                self.mods_button(ui, pos2(x, chips_y + 15.0), slug, &v);
            }
        });
        if let Some(page) = open {
            self.go(page);
        }
    }
}

/// Botão da barra (modpack e conta): figura de 36 px, nome, detalhe e a seta que abre a lista.
fn pack_row(ui: &mut egui::Ui, width: f32, name: &str, sub: &str, open: bool, picture: impl FnOnce(&mut egui::Ui, Rect)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 56.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), format!("{name}, {sub}")));
    ui.painter().rect_filled(rect, 16, Color32::from_white_alpha(if open { 41 } else if resp.hovered() { 28 } else { 18 }));
    let pic = Rect::from_center_size(pos2(rect.left() + 28.0, rect.center().y), vec2(36.0, 36.0));
    picture(ui, pic);
    let (x, y) = (pic.right() + 10.0, rect.center().y);
    let room = rect.right() - 30.0 - x;
    glass::line(ui.painter(), pos2(x, y - 8.0), name, glass::font("semibold", 13.0), Color32::WHITE, room);
    glass::line(ui.painter(), pos2(x, y + 10.0), sub, FontId::proportional(11.0), Color32::from_white_alpha(184), room);
    let c = pos2(rect.right() - 17.0, y);
    let up = vec![c + vec2(-5.0, 2.5), c + vec2(0.0, -2.5), c + vec2(5.0, 2.5)];
    ui.painter().add(Shape::line(up, egui::Stroke::new(1.8, Color32::WHITE)));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl App {
    /// A conta em uso na barra; o menu de contas abre acima dela.
    fn profile_button(&mut self, ui: &mut egui::Ui, width: f32, bar_top: f32) {
        let id = egui::Id::unique(crate::ui_profile::MENU);
        let a = self.accounts.active();
        let (name, initial) = (a.name.clone(), accounts::initial(&a.name).to_string());
        let kind = if a.kind == Kind::Microsoft { "Conta Microsoft" } else { "Conta offline" };
        let accent = accent_of(&self.cfg);
        let button = pack_row(ui, width, &name, kind, egui::Popup::is_id_open(ui.ctx(), id), |ui, at| {
            ui.painter().circle_filled(at.center(), 18.0, accent);
            ui.painter().text(at.center(), Align2::CENTER_CENTER, initial, glass::font("medium", 16.0), Color32::WHITE);
        });
        // canto de baixo à direita do menu: alinhado ao botão, 8 px acima da barra
        let at = pos2(button.rect.right(), bar_top - 8.0);
        let room = at.y - ui.ctx().content_rect().top() - 8.0;
        egui::Popup::from_toggle_button_response(&button)
            .id(id)
            .anchor(at)
            .align(egui::RectAlign::TOP_END)
            .align_alternatives(&[])
            .frame(glass::menu_frame())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                // 320 por fora: 6 de margem e 1 de borda de cada lado
                ui.set_width(306.0);
                self.accounts_menu(ui, room - 14.0);
            });
    }
}

/// Um modpack dentro da lista aberta; `fill` destaca o escolhido.
fn pack_item(ui: &mut egui::Ui, width: f32, name: &str, fill: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 48.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    ui.painter().rect_filled(rect, 12, fill);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 12, Color32::from_white_alpha(20));
    }
    ui.painter().with_clip_rect(rect).text(rect.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, name, glass::font("medium", 13.0), Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
