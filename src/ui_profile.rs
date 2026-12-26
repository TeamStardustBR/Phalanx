//! Contas do jogador: o menu flutuante da tela inicial (e a tela Perfil, que desenha o mesmo).
use crate::accounts::{self, Kind};
use crate::msauth::{self, Login, LoginState};
use std::sync::{Arc, atomic::Ordering};
use crate::{App, Phase, accent_of, glass, save_config};
use eframe::egui::{self, Align2, Color32, RichText, Shape, Stroke, pos2, vec2};

/// Id do menu de contas.
pub(crate) const MENU: &str = "menu-perfil";

/// Trocar ou remover conta só fora de jogo/instalação (o nick é lido ao iniciar o jogo).
pub(crate) fn can_switch_account(busy: bool) -> bool {
    !busy
}

/// Estado do menu de contas.
#[derive(Default)]
pub(crate) struct ProfileState {
    add_name: String,
    add_error: Option<String>,
    /// erro de login, de gravação ou de remoção
    error: Option<String>,
    /// formulário da conta offline aberto
    adding: bool,
    focus_name: bool,
    was_open: bool,
    confirm_remove: Option<String>,
    login: Arc<Login>,
}

impl App {
    /// Grava as contas e mantém `cfg.nick` igual ao nome da conta em uso (o jogo e o modo terminal leem dele).
    fn accounts_changed(&mut self) {
        if let Err(e) = self.accounts.save_in(&accounts::accounts_path()) {
            self.profile.error = Some(format!("não consegui gravar as contas: {e}"));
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
        ui.add_space(8.0);
        ui.label(RichText::new("Perfil").size(24.0));
        ui.add_space(14.0);
        glass::material_card(ui, &bd, 26.0, 20, |ui| {
            ui.set_width(ui.available_width().min(420.0));
            self.accounts_menu(ui, f32::INFINITY);
        });
    }

    /// Termina o login Microsoft, mesmo que o menu esteja fechado; e esquece o formulário ao fechar o menu.
    pub(crate) fn poll_accounts(&mut self, ctx: &egui::Context) {
        let done = {
            let mut st = self.profile.login.state.lock().unwrap();
            if matches!(*st, LoginState::Done(_)) { std::mem::replace(&mut *st, LoginState::Idle) } else { LoginState::Idle }
        };
        if let LoginState::Done(r) = done {
            match r.and_then(|(uuid, name)| self.accounts.add_microsoft(&uuid, &name).map_err(|e| e.to_string())) {
                Ok(_) => {
                    self.profile.error = None;
                    self.accounts_changed();
                }
                Err(e) => self.profile.error = Some(e),
            }
            ctx.request_repaint();
        }
        let open = egui::Popup::is_id_open(ctx, egui::Id::unique(MENU));
        if self.profile.was_open && !open {
            self.profile.adding = false;
            self.profile.add_name.clear();
            self.profile.add_error = None;
            self.profile.confirm_remove = None;
            self.profile.error = None;
        }
        self.profile.was_open = open;
    }

    /// As contas: usar, remover e adicionar. `max_h` é a altura que o menu pode ocupar.
    pub(crate) fn accounts_menu(&mut self, ui: &mut egui::Ui, max_h: f32) {
        let bd = self.bd.clone();
        let accent = accent_of(&self.cfg);
        let busy = matches!(*self.phase.lock().unwrap(), Phase::Working | Phase::Playing);
        let can_switch = can_switch_account(busy);
        // copiado para não segurar a trava enquanto desenha
        let login = match &*self.profile.login.state.lock().unwrap() {
            LoginState::Idle | LoginState::Done(_) => None,
            LoginState::Working => Some(None),
            LoginState::Code { user_code, url } => Some(Some((user_code.clone(), url.clone()))),
        };
        let width = ui.available_width();
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut act = None;

        if !can_switch {
            note(ui, "Feche o jogo (ou espere a instalação) para trocar de conta.");
        }
        let active_id = self.accounts.active().id.clone();
        // a offline "Player" é o que sobra ao remover a última: sozinha, não há o que remover
        let only_player = matches!(self.accounts.list(), [a] if a.kind == Kind::Offline && a.name == "Player");
        // o que fica abaixo da lista, para ela rolar antes de o menu sair da janela
        let below = 9.0
            + match (&login, self.profile.adding) {
                (Some(_), _) => 160.0,
                (None, true) => 165.0,
                (None, false) => 90.0,
            }
            + if can_switch { 0.0 } else { 42.0 }
            + if self.profile.error.is_some() { 56.0 } else { 0.0 };
        egui::ScrollArea::vertical().id_salt("accounts").max_height((max_h - below).max(52.0)).auto_shrink([false, true]).show(ui, |ui| {
            for a in self.accounts.list() {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), egui::Sense::hover());
                if self.profile.confirm_remove.as_deref() == Some(a.id.as_str()) {
                    ui.painter().rect_filled(row, 12, Color32::from_white_alpha(15));
                    let inner = egui::UiBuilder::new().max_rect(row.shrink2(vec2(8.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center));
                    let mut child = ui.new_child(inner);
                    child.spacing_mut().item_spacing.x = 6.0;
                    if glass::button(&mut child, &bd, "Remover", vec2(76.0, 32.0), 12.0, Some(Color32::from_rgb(184, 60, 60)), can_switch).clicked() {
                        act = Some(Act::Remove(a.id.clone()));
                    }
                    if glass::button(&mut child, &bd, "Cancelar", vec2(76.0, 32.0), 12.0, None, true).clicked() {
                        act = Some(Act::Cancel);
                    }
                    let room = child.available_width() - 4.0;
                    glass::line(ui.painter(), row.left_center() + vec2(12.0, 0.0), &format!("Remover {}?", a.name), egui::FontId::proportional(13.0), Color32::WHITE, room);
                    continue;
                }
                let on = a.id == active_id;
                let main = row.with_max_x(row.right() - 46.0);
                let r = ui.interact(main, egui::Id::unique(("account", &a.id)), if can_switch { egui::Sense::click() } else { egui::Sense::hover() });
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, can_switch, on, &a.name));
                if on {
                    ui.painter().rect_filled(row, 12, accent);
                }
                if r.hovered() && can_switch {
                    ui.painter().rect_filled(row, 12, Color32::from_white_alpha(20));
                }
                let avatar = pos2(row.left() + 27.0, row.center().y);
                ui.painter().circle_filled(avatar, 17.0, Color32::from_white_alpha(41));
                ui.painter().text(avatar, Align2::CENTER_CENTER, accounts::initial(&a.name), glass::font("medium", 15.0), Color32::WHITE);
                let x = row.left() + 54.0;
                let room = main.right() - 26.0 - x;
                let kind = if a.kind == Kind::Microsoft { "Conta Microsoft" } else { "Conta offline" };
                glass::line(ui.painter(), pos2(x, row.center().y - 8.0), &a.name, glass::font("semibold", 13.0), Color32::WHITE, room);
                glass::line(ui.painter(), pos2(x, row.center().y + 10.0), kind, egui::FontId::proportional(11.0), Color32::from_white_alpha(217), room);
                if on {
                    let c = pos2(main.right() - 14.0, row.center().y);
                    ui.painter().add(Shape::line(vec![c + vec2(-6.0, 0.5), c + vec2(-2.0, 4.0), c + vec2(6.0, -4.0)], Stroke::new(2.0, Color32::WHITE)));
                }
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    act = Some(Act::Use(a.id.clone()));
                }
                if only_player {
                    continue;
                }
                let bin = egui::Rect::from_center_size(pos2(row.right() - 24.0, row.center().y), vec2(44.0, 44.0));
                let r = ui.interact(bin, egui::Id::unique(("account-remove", &a.id)), if can_switch { egui::Sense::click() } else { egui::Sense::hover() });
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can_switch, format!("Remover {}", a.name)));
                if r.hovered() && can_switch {
                    ui.painter().rect_filled(bin, 10, Color32::from_white_alpha(20));
                }
                trash(ui.painter(), bin.center(), Color32::from_white_alpha(if can_switch { 209 } else { 80 }));
                if r.on_hover_text("Remover conta").clicked() {
                    act = Some(Act::Ask(a.id.clone()));
                }
            }
        });

        let (sep, _) = ui.allocate_exact_size(vec2(width, 9.0), egui::Sense::hover());
        ui.painter().hline(sep.shrink2(vec2(10.0, 0.0)).x_range(), sep.center().y, Stroke::new(1.0, Color32::from_white_alpha(31)));
        match login {
            Some(state) => padded(ui, |ui| {
                match &state {
                    None => {
                        ui.label(RichText::new("Entrando…").size(13.0).color(Color32::WHITE));
                    }
                    Some((code, url)) => {
                        let page = url.trim_start_matches("https://").trim_start_matches("www.");
                        ui.add(egui::Label::new(RichText::new(format!("Abra {page} e digite o código:")).size(13.0).color(Color32::WHITE)).wrap());
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 14, Color32::from_black_alpha(90));
                        ui.painter().text(r.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, code, glass::font("semibold", 22.0), Color32::WHITE);
                        let at = egui::Rect::from_center_size(pos2(r.right() - 44.0, r.center().y), vec2(76.0, 36.0));
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
                        if glass::button(&mut child, &bd, "Copiar", at.size(), 12.0, None, true).clicked() {
                            ui.ctx().copy_text(code.clone());
                        }
                    }
                }
                buttons(ui, |ui| {
                    if let Some((_, url)) = &state {
                        if glass::button(ui, &bd, "Abrir página", vec2(110.0, 36.0), 13.0, Some(accent), true).clicked() {
                            let _ = std::process::Command::new(crate::ui_detail::opener_command(std::env::consts::OS)).arg(url).spawn();
                        }
                    }
                    if glass::button(ui, &bd, "Cancelar", vec2(90.0, 36.0), 13.0, None, true).clicked() {
                        act = Some(Act::CancelLogin);
                    }
                });
            }),
            None if self.profile.adding => padded(ui, |ui| {
                ui.label(RichText::new("Conta offline").font(glass::font("semibold", 13.0)).color(Color32::WHITE));
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), egui::Sense::hover());
                ui.painter().rect(r, 20, Color32::from_black_alpha(90), Stroke::new(1.0, Color32::from_white_alpha(102)), egui::StrokeKind::Inside);
                let edit = egui::TextEdit::singleline(&mut self.profile.add_name)
                    .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(14, 0)))
                    .hint_text(RichText::new("Nome do jogador").size(14.0).color(Color32::from_white_alpha(178)))
                    .font(egui::FontId::proportional(14.0))
                    .char_limit(16)
                    .align(Align2::LEFT_CENTER)
                    .min_size(r.size())
                    .desired_width(r.width() - 28.0);
                let field = ui.put(r, edit);
                if std::mem::take(&mut self.profile.focus_name) {
                    field.request_focus();
                }
                ui.label(RichText::new("3 a 16 letras, números ou _").size(12.0).color(Color32::from_white_alpha(191)));
                if let Some(e) = &self.profile.add_error {
                    error_text(ui, e);
                }
                let can = crate::launcher::valid_nick(self.profile.add_name.trim());
                if can && field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    act = Some(Act::Add);
                }
                buttons(ui, |ui| {
                    if glass::button(ui, &bd, "Adicionar", vec2(90.0, 36.0), 13.0, Some(accent), can).clicked() {
                        act = Some(Act::Add);
                    }
                    if glass::button(ui, &bd, "Cancelar", vec2(90.0, 36.0), 13.0, None, true).clicked() {
                        act = Some(Act::Cancel);
                    }
                });
            }),
            None => {
                if item(ui, "Adicionar conta offline", false) {
                    act = Some(Act::OpenForm);
                }
                if item(ui, "Entrar com Microsoft", true) {
                    act = Some(Act::StartLogin);
                }
            }
        }
        if let Some(e) = &self.profile.error {
            padded(ui, |ui| error_text(ui, e));
        }

        // ações (depois de desenhar, para não segurar empréstimos da interface)
        let Some(act) = act else { return };
        ui.ctx().request_repaint();
        match act {
            Act::Use(id) => {
                if can_switch && self.accounts.set_active(&id).is_ok() {
                    self.accounts_changed();
                    ui.close();
                }
            }
            Act::Ask(id) => self.profile.confirm_remove = Some(id),
            Act::Cancel => {
                self.profile.confirm_remove = None;
                self.profile.adding = false;
                self.profile.add_error = None;
            }
            Act::Remove(id) => {
                if !can_switch {
                    return;
                }
                self.profile.confirm_remove = None;
                match self.accounts.remove(&id) {
                    Ok(()) => {
                        if let Some(u) = id.strip_prefix("ms-") {
                            msauth::forget(u);
                        }
                        self.accounts_changed()
                    }
                    Err(e) => self.profile.error = Some(e.to_string()),
                }
            }
            Act::OpenForm => {
                self.profile.adding = true;
                self.profile.focus_name = true;
                self.profile.confirm_remove = None;
            }
            Act::Add => {
                let name = self.profile.add_name.trim().to_string();
                match self.accounts.add_offline(&name) {
                    Ok(_) => {
                        self.profile.add_name.clear();
                        self.profile.add_error = None;
                        self.profile.adding = false;
                        self.accounts_changed();
                    }
                    Err(e) => self.profile.add_error = Some(e.to_string()),
                }
            }
            Act::StartLogin => {
                self.profile.error = None;
                self.profile.confirm_remove = None;
                self.start_ms_login(ui.ctx());
            }
            Act::CancelLogin => {
                self.profile.login.cancel.store(true, Ordering::Relaxed);
                // a thread antiga fica falando sozinha: a tela volta na hora
                self.profile.login = Arc::default();
            }
        }
    }
}

enum Act {
    Use(String),
    Ask(String),
    Remove(String),
    Cancel,
    OpenForm,
    Add,
    StartLogin,
    CancelLogin,
}

fn note(ui: &mut egui::Ui, text: &str) {
    padded(ui, |ui| {
        ui.add(egui::Label::new(RichText::new(text).size(12.0).color(Color32::from_white_alpha(191))).wrap());
    });
}

fn error_text(ui: &mut egui::Ui, e: &str) {
    ui.add(egui::Label::new(RichText::new(e).size(12.0).color(Color32::from_rgb(255, 150, 150))).wrap());
}

fn padded(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.0;
        add(ui);
    });
}

/// Fileira de botões encostada à direita.
fn buttons(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 36.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        add(ui);
    });
}

/// Item do menu: o "+" (ou a seta de entrar, para a Microsoft) e o texto.
fn item(ui: &mut egui::Ui, text: &str, enter: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, 12, Color32::from_white_alpha(20));
    }
    let o = pos2(r.left() + 18.0, r.center().y - 9.0);
    let stroke = Stroke::new(1.7, Color32::WHITE);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| o + vec2(x, y)).collect(), stroke));
    };
    if enter {
        line(&[(7.0, 3.0), (3.5, 3.0), (3.5, 15.0), (7.0, 15.0)]);
        line(&[(7.5, 9.0), (16.0, 9.0)]);
        line(&[(12.5, 5.5), (16.0, 9.0), (12.5, 12.5)]);
    } else {
        line(&[(9.0, 3.0), (9.0, 15.0)]);
        line(&[(3.0, 9.0), (15.0, 9.0)]);
    }
    p.text(pos2(r.left() + 50.0, r.center().y), Align2::LEFT_CENTER, text, glass::font("medium", 13.0), Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Lixeira desenhada (16×16).
fn trash(p: &egui::Painter, c: egui::Pos2, color: Color32) {
    let o = c - vec2(8.0, 8.0);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| o + vec2(x, y)).collect(), Stroke::new(1.5, color)));
    };
    line(&[(2.5, 4.0), (13.5, 4.0)]);
    line(&[(6.0, 4.0), (6.0, 2.5), (10.0, 2.5), (10.0, 4.0)]);
    line(&[(4.0, 4.0), (4.7, 13.5), (11.3, 13.5), (12.0, 4.0)]);
    line(&[(6.6, 6.8), (6.6, 10.8)]);
    line(&[(9.4, 6.8), (9.4, 10.8)]);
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
