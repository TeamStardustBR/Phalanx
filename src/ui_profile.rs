//! Tela Perfil: contas do jogador.
use crate::accounts::{self, Kind};
use crate::msauth::{self, Login, LoginState};
use std::sync::{Arc, atomic::Ordering};
use crate::{App, Phase, accent_of, glass, save_config};
use eframe::egui::{self, Color32, RichText, vec2};

/// Trocar ou remover conta só fora de jogo/instalação (o nick é lido ao iniciar o jogo).
pub(crate) fn can_switch_account(busy: bool) -> bool {
    !busy
}

/// Estado da tela Perfil.
#[derive(Default)]
pub(crate) struct ProfileState {
    add_name: String,
    add_error: Option<String>,
    confirm_remove: Option<String>,
    login: Arc<Login>,
}

impl App {
    /// Grava as contas e mantém `cfg.nick` igual ao nome da conta em uso (o jogo e o modo terminal leem dele).
    fn accounts_changed(&mut self) {
        if let Err(e) = self.accounts.save_in(&accounts::accounts_path()) {
            self.profile.add_error = Some(format!("não consegui gravar as contas: {e}"));
        }
        self.cfg.nick = self.accounts.active().name.clone();
        save_config(&self.cfg);
    }

    /// Login Microsoft em segundo plano; a interface lê `profile.login.state`.
    fn start_ms_login(&mut self, ctx: &egui::Context) {
        let login = self.profile.login.clone();
        login.cancel.store(false, Ordering::Relaxed);
        *login.state.lock().unwrap() = LoginState::Working;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let run = || -> anyhow::Result<(String, String)> {
                let rt = tokio::runtime::Runtime::new()?;
                let c = crate::launcher::http_client()?;
                rt.block_on(msauth::login(
                    &c,
                    |d| {
                        *login.state.lock().unwrap() = LoginState::Code { user_code: d.user_code.clone(), url: d.url.clone() };
                        ctx.request_repaint();
                    },
                    &login.cancel,
                ))
            };
            let r = run().map_err(|e| format!("{e:#}"));
            *login.state.lock().unwrap() = LoginState::Done(r);
            ctx.request_repaint();
        });
    }

    pub(crate) fn profile_page(&mut self, ui: &mut egui::Ui) {
        let bd = self.bd.clone();
        let accent = accent_of(&self.cfg);
        let busy = matches!(*self.phase.lock().unwrap(), Phase::Working | Phase::Playing);
        let can_switch = can_switch_account(busy);
        ui.add_space(8.0);
        ui.label(RichText::new("Perfil").size(24.0));
        ui.add_space(14.0);

        let mut use_id: Option<String> = None;
        let mut ask_id: Option<String> = None;
        let mut remove_id: Option<String> = None;
        let mut cancel = false;
        let active_id = self.accounts.active().id.clone();
        // a offline "Player" é o que sobra ao remover a última: sozinha, não há o que remover
        let only_player = matches!(self.accounts.list(), [a] if a.kind == Kind::Offline && a.name == "Player");
        glass::material_card(ui, &bd, 26.0, 20, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Contas").size(18.0));
            if !can_switch {
                ui.label(RichText::new("Feche o jogo (ou espere a instalação) para trocar de conta.").size(12.0).weak());
            }
            ui.add_space(10.0);
            for a in self.accounts.list() {
                ui.horizontal(|ui| {
                    let (rc, _) = ui.allocate_exact_size(vec2(40.0, 40.0), egui::Sense::hover());
                    let on = a.id == active_id;
                    ui.painter().circle_filled(rc.center(), 20.0, if on { accent } else { Color32::from_white_alpha(30) });
                    ui.painter().text(rc.center(), egui::Align2::CENTER_CENTER, accounts::initial(&a.name).to_string(), egui::FontId::proportional(18.0), Color32::WHITE);
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(RichText::new(&a.name).size(16.0)).truncate());
                        let kind = match a.kind {
                            Kind::Offline => "Conta offline",
                            Kind::Microsoft => "Conta Microsoft",
                        };
                        ui.label(RichText::new(kind).size(12.0).weak());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.profile.confirm_remove.as_deref() == Some(a.id.as_str()) {
                            if glass::button(ui, &bd, "Cancelar", vec2(90.0, 30.0), 13.0, None, true).clicked() {
                                cancel = true;
                            }
                            if glass::button(ui, &bd, "Remover mesmo", vec2(130.0, 30.0), 13.0, Some(Color32::from_rgb(200, 70, 70)), can_switch).clicked() {
                                remove_id = Some(a.id.clone());
                            }
                        } else {
                            if glass::button(ui, &bd, "Remover…", vec2(100.0, 30.0), 13.0, None, can_switch && !only_player).clicked() {
                                ask_id = Some(a.id.clone());
                            }
                            if on {
                                ui.label(RichText::new("Em uso").size(13.0).color(Color32::from_white_alpha(200)));
                            } else if glass::button(ui, &bd, "Usar", vec2(80.0, 30.0), 13.0, Some(accent), can_switch).clicked() {
                                use_id = Some(a.id.clone());
                            }
                        }
                    });
                });
                ui.add_space(8.0);
            }
        });
        ui.add_space(14.0);

        let mut add = false;
        let (mut start_ms, mut cancel_ms) = (false, false);
        glass::material_card(ui, &bd, 26.0, 20, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Adicionar conta").size(18.0));
            ui.add_space(8.0);
            ui.label("Conta offline (nick de 3 a 16 letras, números ou _)");
            ui.add_space(4.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.profile.add_name)
                    .hint_text("Nome do jogador")
                    .margin(egui::Margin::symmetric(12, 9))
                    .desired_width(f32::INFINITY),
            );
            if let Some(e) = &self.profile.add_error {
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(e).color(Color32::from_rgb(255, 150, 150))).wrap());
            }
            ui.add_space(8.0);
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let can = !self.profile.add_name.trim().is_empty();
            if glass::button(ui, &bd, "Adicionar conta offline", vec2(240.0, 38.0), 14.0, Some(accent), can).clicked() || (enter && can) {
                add = true;
            }
            ui.add_space(14.0);
            ui.separator();
            ui.add_space(10.0);
            match &*self.profile.login.state.lock().unwrap() {
                LoginState::Idle | LoginState::Done(_) => {
                    if glass::button(ui, &bd, "Entrar com Microsoft", vec2(240.0, 38.0), 14.0, None, true).clicked() {
                        start_ms = true;
                    }
                }
                LoginState::Working => {
                    ui.label("Entrando…");
                }
                LoginState::Code { user_code, url } => {
                    ui.label(format!("Abra {url} e digite o código:"));
                    ui.add_space(4.0);
                    ui.label(RichText::new(user_code).size(26.0).strong());
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if glass::button(ui, &bd, "Abrir página", vec2(130.0, 32.0), 13.0, Some(accent), true).clicked() {
                            let _ = std::process::Command::new(crate::ui_detail::opener_command(std::env::consts::OS)).arg(url).spawn();
                        }
                        if glass::button(ui, &bd, "Copiar código", vec2(130.0, 32.0), 13.0, None, true).clicked() {
                            ui.ctx().copy_text(user_code.clone());
                        }
                        if glass::button(ui, &bd, "Cancelar", vec2(100.0, 32.0), 13.0, None, true).clicked() {
                            cancel_ms = true;
                        }
                    });
                }
            }
        });

        // ações (depois de desenhar, para não segurar empréstimos da interface)
        if cancel {
            self.profile.confirm_remove = None;
        }
        if let Some(id) = ask_id {
            self.profile.confirm_remove = Some(id);
        }
        if let Some(id) = use_id.filter(|_| can_switch) {
            if self.accounts.set_active(&id).is_ok() {
                self.accounts_changed();
            }
        }
        if let Some(id) = remove_id.filter(|_| can_switch) {
            self.profile.confirm_remove = None;
            match self.accounts.remove(&id) {
                Ok(()) => {
                    if let Some(u) = id.strip_prefix("ms-") {
                        msauth::forget(u);
                    }
                    self.accounts_changed()
                }
                Err(e) => self.profile.add_error = Some(e.to_string()),
            }
        }
        if cancel_ms {
            self.profile.login.cancel.store(true, Ordering::Relaxed);
        }
        if start_ms {
            self.start_ms_login(ui.ctx());
        }
        let done = {
            let mut st = self.profile.login.state.lock().unwrap();
            if matches!(*st, LoginState::Done(_)) { std::mem::replace(&mut *st, LoginState::Idle) } else { LoginState::Idle }
        };
        if let LoginState::Done(r) = done {
            match r.and_then(|(uuid, name)| self.accounts.add_microsoft(&uuid, &name).map_err(|e| e.to_string())) {
                Ok(_) => {
                    self.profile.add_error = None;
                    self.accounts_changed();
                }
                Err(e) => self.profile.add_error = Some(e),
            }
        }
        if add {
            let name = self.profile.add_name.trim().to_string();
            match self.accounts.add_offline(&name) {
                Ok(_) => {
                    self.profile.add_name.clear();
                    self.profile.add_error = None;
                    self.accounts_changed();
                }
                Err(e) => self.profile.add_error = Some(e.to_string()),
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_switch_account_blocked_while_busy() {
        assert!(can_switch_account(false));
        assert!(!can_switch_account(true));
    }
}
