//! Página de detalhes de um modpack: cabeçalho, ações, abas e o conteúdo do pack.
use crate::{App, Page, Phase, accent_of, fmt, glass, instance, launcher, library, modrinth};
use eframe::egui::{self, Color32, RichText, vec2};
use library::Library;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Programa que abre uma pasta no gerenciador de arquivos de cada sistema.
pub fn opener_command(os: &str) -> &'static str {
    match os {
        "windows" => "explorer",
        "macos" => "open",
        _ => "xdg-open",
    }
}

/// "Fabric 1.21.4 · 33 h · jogado há 22 horas" (ou "Não instalado · nunca jogado").
pub fn header_line(installed_mc: Option<&str>, playtime_secs: u64, last_played: Option<u64>, now: u64) -> String {
    let mut parts = vec![match installed_mc {
        Some(mc) => format!("Fabric {mc}"),
        None => "Não instalado".to_string(),
    }];
    if playtime_secs > 0 {
        parts.push(fmt::playtime(playtime_secs));
    }
    parts.push(match last_played {
        Some(_) => format!("jogado {}", fmt::ago(now, last_played)),
        None => "nunca jogado".to_string(),
    });
    parts.join(" · ")
}

/// Remove o modpack: apaga a pasta da instância e a entrada da biblioteca (e grava). O Stardust RP
/// nunca é removido e nada é apagado se o slug não estiver na biblioteca. O erro vem em português.
pub fn remove_modpack(base: &Path, lib: &Mutex<Library>, lib_path: &Path, slug: &str) -> Result<(), String> {
    if slug == library::DEFAULT_SLUG {
        return Err(library::LibraryError::IsDefault.to_string());
    }
    if lib.lock().unwrap().get(slug).is_none() {
        return Err(library::LibraryError::NotFound.to_string());
    }
    // apagar a pasta pode demorar: sem segurar o cadeado da biblioteca
    instance::remove_in(base, slug).map_err(|e| format!("{e:#}"))?;
    let mut lib = lib.lock().unwrap();
    lib.remove(slug).map_err(|e| e.to_string())?;
    lib.save(lib_path).map_err(|e| format!("{e:#}"))?;
    Ok(())
}

fn error_label(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(Color32::from_rgb(255, 150, 150))).wrap());
}

impl App {
    pub(crate) fn leave_detail(&mut self) {
        self.page = Page::Library;
        self.detail_menu = false;
        self.confirm_remove = false;
        self.detail_error = None;
        self.detail_cache = None;
        self.mod_rows_error.clear(); // ao voltar à página, tenta de novo
        self.detail_tab = 0;
        self.tabs.reset();
    }

    /// Garante a lista de mods do pack: do cache em disco na hora; senão resolve pelo Modrinth numa thread.
    fn ensure_mod_rows(&mut self, ctx: &egui::Context, slug: &str, pack_version: &str) {
        if self.mod_rows.contains_key(slug) || self.mod_rows_loading.contains(slug) || self.mod_rows_error.contains_key(slug) {
            return;
        }
        if let Some(rows) = modrinth::load_cached_rows(slug, pack_version) {
            self.mod_rows.insert(slug.to_string(), Arc::new(rows));
            return;
        }
        let Some(index) = std::fs::read(instance::pack_index_path(slug)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else {
            self.mod_rows_error.insert(slug.to_string(), "sem índice do pack".to_string()); // não tenta de novo a cada quadro
            return;
        };
        let files = modrinth::index_files(&index);
        self.mod_rows_loading.insert(slug.to_string());
        let (slug, version, out, ctx) = (slug.to_string(), pack_version.to_string(), self.incoming_rows.clone(), ctx.clone());
        std::thread::spawn(move || {
            let res = tokio::runtime::Runtime::new().map_err(|e| e.to_string()).and_then(|rt| {
                rt.block_on(async { modrinth::resolve_mods(&launcher::http_client()?, &files).await }).map_err(|e| e.to_string())
            });
            if let Ok(rows) = &res {
                let _ = modrinth::save_rows(&slug, &version, rows);
            }
            out.lock().unwrap().push((slug, res));
            ctx.request_repaint();
        });
    }

    /// Quantos mods o pack tem para o cliente (lido do `pack-index.json` da instância, sem rede).
    fn mod_count(&mut self, slug: &str) -> Option<usize> {
        if self.detail_cache.as_ref().is_none_or(|(s, _)| s != slug) {
            let n = std::fs::read(instance::pack_index_path(slug))
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .map(|v| modrinth::index_files(&v).len());
            self.detail_cache = Some((slug.to_string(), n));
        }
        self.detail_cache.as_ref().and_then(|(_, n)| *n)
    }

    pub(crate) fn detail_page(&mut self, ui: &mut egui::Ui, slug: &str) {
        let bd = self.bd.clone();
        let ctx = ui.ctx().clone();
        let accent = accent_of(&self.cfg);
        let entry = self.library.lock().unwrap().get(slug).cloned();

        ui.add_space(8.0);
        if glass::button(ui, &bd, "‹ Biblioteca", vec2(132.0, 34.0), 14.0, None, true).clicked() {
            self.leave_detail();
            return;
        }
        ui.add_space(14.0);
        let Some(entry) = entry else {
            ui.label("Este modpack não está mais na biblioteca.");
            return;
        };

        let meta = self.metas.get(slug).cloned();
        let title = meta.as_ref().map_or_else(|| slug.to_string(), |m| m.title.clone());
        let icon = meta.and_then(|m| m.icon_url).and_then(|u| self.icons.get(&u));
        let info = self.instances.get(slug).cloned().flatten();
        let phase = self.phase.lock().unwrap().clone();
        let busy = matches!(phase, Phase::Working | Phase::Playing);
        let mine = self.active_slug.lock().unwrap().as_deref() == Some(slug);
        let ok_nick = launcher::valid_nick(&self.cfg.nick);
        let is_default = slug == library::DEFAULT_SLUG;
        let now = crate::ui_library::now_unix();
        let line = header_line(info.as_ref().map(|i| i.mc.as_str()), entry.playtime_secs, entry.last_played, now);

        // Jogar e o menu: à direita do cabeçalho; em janela estreita, numa linha própria logo abaixo
        let draw_actions = |ui: &mut egui::Ui, right_to_left: bool| -> (bool, bool) {
            let play_btn = |ui: &mut egui::Ui| {
                glass::button(ui, &bd, "Jogar", vec2(130.0, 44.0), 17.0, Some(accent), !busy && ok_nick).clicked()
            };
            let menu_btn = |ui: &mut egui::Ui| glass::button(ui, &bd, "···", vec2(44.0, 44.0), 20.0, None, true).clicked();
            if right_to_left {
                let menu = menu_btn(ui);
                (play_btn(ui), menu)
            } else {
                let play = play_btn(ui);
                (play, menu_btn(ui))
            }
        };
        let narrow = ui.available_width() < 500.0;
        let (mut play, mut toggle_menu) = (false, false);
        ui.horizontal(|ui| {
            match &icon {
                Some(t) => {
                    ui.add(egui::Image::new(t).fit_to_exact_size(vec2(72.0, 72.0)).corner_radius(16));
                }
                None => {
                    let (r, _) = ui.allocate_exact_size(vec2(72.0, 72.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 16, Color32::from_white_alpha(20));
                }
            }
            ui.add_space(8.0);
            // o bloco de texto não pode passar por baixo dos botões (Jogar 130 + menu 44 + espaços)
            let text_w = if narrow { ui.available_width() } else { (ui.available_width() - 210.0).max(140.0) };
            ui.vertical(|ui| {
                ui.set_max_width(text_w);
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(&title).size(26.0)).truncate());
                ui.label(RichText::new(&line).weak());
            });
            if !narrow {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    (play, toggle_menu) = draw_actions(ui, true);
                });
            }
        });
        if narrow {
            ui.add_space(8.0);
            ui.horizontal(|ui| (play, toggle_menu) = draw_actions(ui, false));
        }
        if toggle_menu {
            self.detail_menu = !self.detail_menu;
        }
        if !ok_nick {
            ui.weak("Nick: 3 a 16 letras, números ou _ (troque no painel da direita)");
        }

        // andamento / erro da tarefa deste modpack
        if mine {
            ui.add_space(10.0);
            match &phase {
                Phase::Working => {
                    let p = launcher::PROGRESS.lock().unwrap().clone();
                    let frac = launcher::overall_progress(&p);
                    glass::progress(ui, &bd, frac, &format!("{} — {:.0}%", p.text, frac * 100.0), accent);
                }
                Phase::Playing => {
                    ui.label("Jogo aberto. Bom jogo!");
                }
                Phase::Error(e) => error_label(ui, e),
                Phase::Idle => {}
            }
        }
        if let Some(e) = &self.detail_error {
            ui.add_space(8.0);
            error_label(ui, e);
        }

        // menu ···
        let (mut open_folder, mut reinstall, mut ask_remove) = (false, false, false);
        if self.detail_menu {
            ui.add_space(10.0);
            glass::material_card(ui, &bd, 22.0, 14, |ui| {
                ui.horizontal(|ui| {
                    let installed = info.is_some();
                    open_folder = glass::button(ui, &bd, "Abrir pasta", vec2(130.0, 36.0), 14.0, None, installed).clicked();
                    reinstall = glass::button(ui, &bd, "Reinstalar", vec2(120.0, 36.0), 14.0, None, installed && !busy).clicked();
                    if !is_default {
                        ask_remove = glass::button(ui, &bd, "Remover…", vec2(120.0, 36.0), 14.0, None, !busy).clicked();
                    }
                });
            });
        }
        // confirmação de remoção
        let mut do_remove = false;
        if self.confirm_remove && !is_default {
            ui.add_space(10.0);
            glass::material_card(ui, &bd, 22.0, 16, |ui| {
                ui.set_width(ui.available_width());
                ui.label(format!("Remover “{title}”?"));
                ui.weak("Isso apaga os mods, os mundos e as configurações desta instância. Não dá para desfazer.");
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    do_remove = glass::button(ui, &bd, "Remover", vec2(120.0, 38.0), 15.0, Some(Color32::from_rgb(220, 70, 70)), !busy).clicked();
                    if glass::button(ui, &bd, "Cancelar", vec2(110.0, 38.0), 15.0, None, true).clicked() {
                        self.confirm_remove = false;
                    }
                });
            });
        }

        // abas + conteúdo
        ui.add_space(14.0);
        glass::tabs(ui, &bd, accent, &crate::ui_tabs::TAB_LABELS, &mut self.detail_tab);
        ui.add_space(14.0);
        if self.detail_tab != 0 {
            self.other_tab(ui, slug);
        } else {
        let count = self.mod_count(slug);
        self.ensure_extras(slug);
        if let Some(i) = &info {
            // a versão instalada mudou (instalar/reinstalar/re-adicionar): descarta o que estava em memória
            if self.detail_ver.as_ref().is_none_or(|(s, v)| s != slug || *v != i.pack_version) {
                self.mod_rows.remove(slug);
                self.mod_rows_error.remove(slug);
                self.detail_cache = None;
                self.detail_ver = Some((slug.to_string(), i.pack_version.clone()));
            }
            self.ensure_mod_rows(&ctx, slug, &i.pack_version);
        }
        let rows = self.mod_rows.get(slug).cloned();
        let loading = self.mod_rows_loading.contains(slug);
        let failed = self.mod_rows_error.contains_key(slug);
        let mods_line = match (&info, count) {
            (Some(i), Some(n)) => format!("{n} mods · versão {}", i.pack_version),
            (Some(i), None) => format!("versão {}", i.pack_version),
            (None, _) => "Instale o modpack para ver o conteúdo".to_string(),
        };
        let mut remove_id: Option<String> = None;
        let mut ask_id: Option<String> = None;
        let confirming = self.confirm_extra_state().clone();
        let task_busy = matches!(*self.phase.lock().unwrap(), Phase::Working | Phase::Playing);
        glass::material_card(ui, &bd, 26.0, 20, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Conteúdo do modpack").size(18.0));
            ui.label(RichText::new(&mods_line).weak());
            ui.add_space(8.0);
            self.add_mods_section(ui, slug, info.as_ref().map(|i| i.mc.as_str()));
            ui.add_space(10.0);
            let extras = self.tabs.extras.get(slug).map_or(&[][..], |v| v.as_slice());
            let rows = if rows.is_some() || !extras.is_empty() {
                Some(crate::ui_tabs::merge_rows(rows.as_deref().map_or(&[][..], |v| v.as_slice()), extras))
            } else {
                None
            };
            match rows {
                Some(rows) => {
                    let row_h = 40.0;
                    egui::ScrollArea::vertical()
                        .id_salt("mods-list")
                        .max_height(380.0)
                        .auto_shrink([false, true])
                        .show_rows(ui, row_h, rows.len(), |ui, range| {
                            for r in &rows[range] {
                                let tex = r.icon_url.and_then(|u| self.icons.get(u));
                                ui.horizontal(|ui| {
                                    match &tex {
                                        Some(t) => {
                                            ui.add(egui::Image::new(t).fit_to_exact_size(vec2(34.0, 34.0)).corner_radius(8));
                                        }
                                        None => {
                                            let (rc, _) = ui.allocate_exact_size(vec2(34.0, 34.0), egui::Sense::hover());
                                            ui.painter().rect_filled(rc, 8, Color32::from_white_alpha(18));
                                        }
                                    }
                                    ui.vertical(|ui| {
                                        ui.add(egui::Label::new(RichText::new(r.title).size(15.0)).truncate());
                                        let mut sub = if r.version.is_empty() { r.file.to_string() } else { format!("{} · {}", r.version, r.file) };
                                        if r.extra_id.is_some() {
                                            sub = format!("adicionado por você · {sub}");
                                        }
                                        ui.add(egui::Label::new(RichText::new(sub).size(12.0).weak()).truncate());
                                    });
                                    if let Some(id) = r.extra_id {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if confirming.as_deref() == Some(id) {
                                                if glass::button(ui, &bd, "Remover mesmo", vec2(130.0, 28.0), 13.0, Some(Color32::from_rgb(200, 70, 70)), !task_busy).clicked() {
                                                    remove_id = Some(id.to_string());
                                                }
                                            } else if glass::button(ui, &bd, "Remover…", vec2(100.0, 28.0), 13.0, None, !task_busy).clicked() {
                                                ask_id = Some(id.to_string());
                                            }
                                        });
                                    }
                                });
                            }
                        });
                }
                None if failed => {
                    let n = count.map_or(String::new(), |n| format!(" ({n} arquivos no pack)"));
                    ui.weak(format!("Sem internet para listar os nomes dos mods{n}."));
                }
                None if loading => {
                    ui.weak("Carregando mods…");
                }
                None => {}
            }
        });
        if let Some(id) = ask_id {
            *self.confirm_extra_state() = Some(id);
        }
        if let Some(id) = remove_id {
            self.remove_extra(slug, &id);
        }
        }

        // ações (depois de desenhar, para não segurar empréstimos da interface)
        if play {
            self.play(&ctx, slug);
        }
        if open_folder {
            let dir = instance::instance_dir(slug);
            if let Err(e) = std::process::Command::new(opener_command(std::env::consts::OS)).arg(&dir).spawn() {
                self.detail_error = Some(format!("não consegui abrir {}: {e}", dir.display()));
            }
        }
        if reinstall {
            self.detail_menu = false;
            self.play_with(&ctx, slug, true, false);
        }
        if ask_remove {
            self.detail_menu = false;
            self.confirm_remove = true;
        }
        if do_remove && !self.remove_busy {
            self.remove_busy = true;
            let (lib, out, c, slug) = (self.library.clone(), self.remove_result.clone(), ctx.clone(), slug.to_string());
            std::thread::spawn(move || {
                let r = remove_modpack(&crate::paths::data_dir(), &lib, &library::library_path(), &slug);
                *out.lock().unwrap() = Some(r);
                c.request_repaint();
            });
        }
        let finished = self.remove_result.lock().unwrap().take();
        if let Some(r) = finished {
            self.remove_busy = false;
            match r {
                Ok(()) => {
                    self.instances.remove(slug);
                    self.leave_detail();
                }
                Err(e) => {
                    self.confirm_remove = false;
                    self.detail_error = Some(e);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn opener_command_per_os() {
        assert_eq!(opener_command("linux"), "xdg-open");
        assert_eq!(opener_command("windows"), "explorer");
        assert_eq!(opener_command("macos"), "open");
        assert_eq!(opener_command("freebsd"), "xdg-open", "o resto usa o padrão do Linux");
    }

    #[test]
    fn header_line_formats() {
        let now = 10_000_000;
        assert_eq!(
            header_line(Some("1.21.4"), 33 * 3600, Some(now - 22 * 3600), now),
            "Fabric 1.21.4 · 33 h · jogado há 22 horas"
        );
        assert_eq!(header_line(None, 0, None, now), "Não instalado · nunca jogado");
        assert_eq!(header_line(Some("1.20.1"), 0, None, now), "Fabric 1.20.1 · nunca jogado");
        assert_eq!(header_line(Some("1.20.1"), 30, Some(now - 5), now), "Fabric 1.20.1 · menos de 1 min · jogado agora há pouco");
    }

    #[test]
    fn remove_modpack_deletes_instance_and_entry() {
        let base = tempdir().unwrap();
        let path = base.path().join("library.json");
        let mut lib = Library::load(&path);
        lib.add("pack-a", 5).unwrap();
        lib.save(&path).unwrap();
        let lib = Mutex::new(lib);
        let dir = crate::instance::instance_dir_in(base.path(), "pack-a");
        std::fs::create_dir_all(dir.join("mods")).unwrap();
        std::fs::write(dir.join("mods/x.jar"), b"x").unwrap();

        remove_modpack(base.path(), &lib, &path, "pack-a").unwrap();
        assert!(!dir.exists(), "a pasta da instância tem que sumir");
        assert!(lib.lock().unwrap().get("pack-a").is_none());
        assert!(Library::load(&path).get("pack-a").is_none(), "e a biblioteca no disco também");
    }

    #[test]
    fn remove_modpack_refuses_default_and_unknown() {
        let base = tempdir().unwrap();
        let path = base.path().join("library.json");
        let lib = Mutex::new(Library::load(&path));
        let dir = crate::instance::instance_dir_in(base.path(), library::DEFAULT_SLUG);
        std::fs::create_dir_all(&dir).unwrap();
        let e = remove_modpack(base.path(), &lib, &path, library::DEFAULT_SLUG).unwrap_err();
        assert!(e.contains("padrão"), "{e}");
        assert!(dir.is_dir(), "a instância do Stardust não pode ser tocada");
        let e = remove_modpack(base.path(), &lib, &path, "nao-existe").unwrap_err();
        assert!(e.contains("não encontrado"), "{e}");
    }
}
