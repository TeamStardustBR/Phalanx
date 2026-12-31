//! Abas da tela de detalhes do modpack: Arquivos, Mundos e Logs.
use crate::extra_mods::{self, ExtraMod};
use crate::modrinth::ModRow;
use crate::search::{self, Kind};
use crate::ui_discover::{self, Discover};
use crate::{App, Phase, fmt, glass, instance, instfs, library};
use eframe::egui::{self, Color32, RichText, vec2};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Pode apagar um mundo? Não, se o jogo/instalação DESSE modpack está em andamento.
pub(crate) fn can_delete_world(slug: &str, active: Option<&str>, phase_busy: bool) -> bool {
    !(phase_busy && active == Some(slug))
}

/// Erros de rede do `reqwest` chegam em inglês técnico: troca por um texto para o jogador.
fn friendly_install_error(e: &str) -> String {
    let net = ["error sending request", "dns error", "Connect", "timed out", "error decoding response"];
    if net.iter().any(|k| e.contains(k)) {
        "não consegui falar com o Modrinth (sem internet?)".to_string()
    } else {
        e.to_string()
    }
}

/// O Stardust RP é o pack do servidor: não aceita mods extras.
pub(crate) fn can_add_mods(slug: &str) -> bool {
    slug != library::DEFAULT_SLUG
}

/// Uma linha da lista de mods (do pack ou adicionada pelo jogador). Só empresta os textos: a lista
/// é remontada a cada quadro e copiar as strings de centenas de mods era caro.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RowView<'a> {
    pub(crate) title: &'a str,
    pub(crate) version: &'a str,
    pub(crate) file: &'a str,
    pub(crate) icon_url: Option<&'a str>,
    /// `Some(project_id)` se foi adicionada pelo jogador (tem botão Remover).
    pub(crate) extra_id: Option<&'a str>,
}

/// Extras primeiro (marcados), depois os mods do pack.
pub(crate) fn merge_rows<'a>(pack: &'a [ModRow], extras: &'a [ExtraMod]) -> Vec<RowView<'a>> {
    let extra = extras.iter().map(|m| RowView { title: &m.title, version: &m.version, file: &m.file, icon_url: m.icon_url.as_deref(), extra_id: Some(&m.project_id) });
    let packed = pack.iter().map(|r| RowView { title: &r.title, version: &r.version, file: &r.file, icon_url: r.icon_url.as_deref(), extra_id: None });
    extra.chain(packed).collect()
}

pub(crate) const TAB_LABELS: [&str; 4] = ["Conteúdo", "Arquivos", "Mundos", "Logs"];
const LOG_LINES: usize = 500;
const LOG_BYTES: u64 = 256 * 1024;
const LOG_REFRESH_SECS: f64 = 2.0;

/// Estado das abas Logs, Mundos e Arquivos (por modpack).
#[derive(Default)]
pub(crate) struct TabsState {
    pub(crate) log: HashMap<String, Option<String>>,
    log_loading: bool,
    log_loaded_at: f64,
    /// A última leitura foi com o jogo aberto: ao fechar, lê mais uma vez para pegar o fim.
    log_live: bool,
    log_incoming: Arc<Mutex<Option<(String, Option<String>)>>>,
    top: HashMap<String, Vec<instfs::TopEntry>>,
    top_loading: bool,
    top_incoming: Arc<Mutex<Option<(String, Vec<instfs::TopEntry>)>>>,
    /// Mods adicionados pelo jogador, por modpack (lidos de `extra-mods.json`).
    pub(crate) extras: HashMap<String, Vec<ExtraMod>>,
    pub(crate) mods_open: bool,
    pub(crate) mod_search: Discover,
    mod_hook_sent: bool,
    mod_installing: Option<String>,
    mod_errors: HashMap<String, String>,
    confirm_extra: Option<String>,
    mod_result: Arc<Mutex<Option<(String, String, Result<Vec<ExtraMod>, String>)>>>,
    worlds: HashMap<String, Vec<instfs::World>>,
    worlds_loaded_at: f64,
    worlds_loading: bool,
    worlds_incoming: Arc<Mutex<Vec<(String, Vec<instfs::World>)>>>,
    /// (modpack, mundo, data) → tamanho, calculado em segundo plano.
    sizes: HashMap<(String, String, Option<u64>), u64>,
    sizes_asked: std::collections::HashSet<(String, String, Option<u64>)>,
    sizes_incoming: Arc<Mutex<Vec<((String, String, Option<u64>), u64)>>>,
    confirm_world: Option<String>,
    world_busy: bool,
    world_error: Option<String>,
    world_result: Arc<Mutex<Option<Result<(), String>>>>,
}

impl TabsState {
    /// Esquece o que estava carregado (ao sair da tela de detalhes).
    pub(crate) fn reset(&mut self) {
        self.log.clear();
        self.worlds.clear();
        self.top.clear();
        self.extras.clear();
        self.mods_open = false;
        self.mod_search = Discover::default();
        self.mod_errors.clear();
        self.confirm_extra = None;
        self.sizes.clear();
        self.sizes_asked.clear();
        self.confirm_world = None;
        self.world_error = None;
    }
}

impl App {
    /// Corpo das abas que não são a de Conteúdo.
    pub(crate) fn other_tab(&mut self, ui: &mut egui::Ui, slug: &str) {
        let bd = self.bd.clone();
        glass::material_card(ui, &bd, 26.0, 20, |ui| {
            ui.set_width(ui.available_width());
            match self.detail_tab {
                1 => self.files_tab(ui, &bd, slug),
                2 => self.worlds_tab(ui, &bd, slug),
                3 => self.logs_tab(ui, &bd, slug),
                _ => {
                    ui.weak("Em breve.");
                }
            }
        });
    }

    fn worlds_tab(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop, slug: &str) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let base = crate::paths::data_dir();
        // resultados que chegaram: tamanhos e fim do apagar
        for (k, v) in std::mem::take(&mut *self.tabs.sizes_incoming.lock().unwrap()) {
            self.tabs.sizes.insert(k, v);
        }
        let done = self.tabs.world_result.lock().unwrap().take();
        for (k, v) in std::mem::take(&mut *self.tabs.worlds_incoming.lock().unwrap()) {
            self.tabs.worlds.insert(k, v);
            self.tabs.worlds_loading = false;
        }
        let mut reload = !self.tabs.worlds.contains_key(slug) || now - self.tabs.worlds_loaded_at > 3.0;
        if let Some(r) = done {
            self.tabs.world_busy = false;
            self.tabs.world_error = r.err();
            reload = true;
        }
        // a pasta de mundos é lida numa thread: num HDD lento não trava a janela
        if reload && !self.tabs.worlds_loading {
            self.tabs.worlds_loading = true;
            self.tabs.worlds_loaded_at = now;
            let (b, s, out, c) = (base.clone(), slug.to_string(), self.tabs.worlds_incoming.clone(), ctx.clone());
            std::thread::spawn(move || {
                let list = instfs::list_worlds_in(&b, &s);
                out.lock().unwrap().push((s, list));
                c.request_repaint();
            });
        }
        let worlds = self.tabs.worlds.get(slug).cloned().unwrap_or_default();
        // tamanhos: um pedido por (mundo, data), numa thread
        for w in &worlds {
            let key = (slug.to_string(), w.name.clone(), w.modified);
            if self.tabs.sizes_asked.insert(key.clone()) {
                let (dir, out, c) = (crate::instance::instance_dir_in(&base, slug).join("saves").join(&w.name), self.tabs.sizes_incoming.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let size = instfs::dir_size(&dir);
                    out.lock().unwrap().push((key, size));
                    c.request_repaint();
                });
            }
        }
        let active = self.active_slug.lock().unwrap().clone();
        let busy = matches!(*self.phase.lock().unwrap(), Phase::Working | Phase::Playing);
        let allowed = can_delete_world(slug, active.as_deref(), busy) && !self.tabs.world_busy;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Mundos").size(18.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glass::button(ui, bd, "Abrir pasta", vec2(120.0, 32.0), 13.0, None, true).clicked() {
                    let dir = instance::instance_dir(slug).join("saves");
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = std::process::Command::new(crate::ui_detail::opener_command(std::env::consts::OS)).arg(&dir).spawn();
                }
            });
        });
        ui.add_space(8.0);
        if let Some(e) = &self.tabs.world_error {
            ui.colored_label(Color32::from_rgb(240, 130, 130), e);
        }
        if worlds.is_empty() {
            ui.weak("Nenhum mundo ainda.");
            return;
        }
        let now_unix = crate::ui_library::now_unix();
        let mut ask = None;
        let mut confirm = None;
        for w in &worlds {
            let size = self.tabs.sizes.get(&(slug.to_string(), w.name.clone(), w.modified)).map_or("calculando…".to_string(), |b| instfs::human_bytes(*b));
            let when = w.modified.map_or(String::new(), |m| crate::fmt::ago(now_unix, Some(m)).replace("agora há pouco", "Agora há pouco"));
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(RichText::new(&w.name).size(15.0)).truncate());
                    ui.label(RichText::new(format!("{when} · {size}")).size(12.0).weak());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.tabs.confirm_world.as_deref() == Some(w.name.as_str()) {
                        if glass::button(ui, bd, "Apagar mesmo", vec2(130.0, 30.0), 13.0, Some(Color32::from_rgb(200, 70, 70)), allowed).clicked() {
                            confirm = Some(w.name.clone());
                        }
                        ui.label(RichText::new("Não dá para desfazer.").size(12.0).color(Color32::from_rgb(240, 150, 150)));
                    } else if glass::button(ui, bd, "Apagar…", vec2(100.0, 30.0), 13.0, None, allowed).clicked() {
                        ask = Some(w.name.clone());
                    }
                });
            });
            ui.add_space(6.0);
        }
        if let Some(name) = ask {
            self.tabs.confirm_world = Some(name);
        }
        if let Some(name) = confirm {
            self.tabs.confirm_world = None;
            self.tabs.world_busy = true;
            let (slug, out, c, base) = (slug.to_string(), self.tabs.world_result.clone(), ctx.clone(), base);
            std::thread::spawn(move || {
                *out.lock().unwrap() = Some(instfs::remove_world_in(&base, &slug, &name).map_err(|e| format!("{e:#}")));
                c.request_repaint();
            });
        }
    }

    /// Lê `extra-mods.json` uma vez por modpack (e de novo depois de instalar/remover).
    pub(crate) fn ensure_extras(&mut self, slug: &str) {
        if !self.tabs.extras.contains_key(slug) {
            self.tabs.extras.insert(slug.to_string(), extra_mods::load_in(&crate::paths::data_dir(), slug));
        }
    }

    /// Botão "Adicionar mods" (ou a nota do Stardust) e o painel de busca de mods, dentro da aba Conteúdo.
    pub(crate) fn add_mods_section(&mut self, ui: &mut egui::Ui, slug: &str, mc: Option<&str>) {
        let bd = self.bd.clone();
        let ctx = ui.ctx().clone();
        let accent = crate::accent_of(&self.cfg);
        if !can_add_mods(slug) {
            ui.add_space(4.0);
            ui.label(RichText::new("Este modpack é do servidor e não aceita mods extras.").size(13.0).weak());
            return;
        }
        let Some(mc) = mc else { return };
        // chegadas: resultado da busca e da instalação
        let arrived = self.tabs.mod_search.incoming.lock().unwrap().take();
        if let Some((seq, res)) = arrived {
            self.tabs.mod_search.accept(seq, res);
        }
        let done = self.tabs.mod_result.lock().unwrap().take();
        if let Some((pack, project, res)) = done {
            self.tabs.mod_installing = None;
            match res {
                Ok(_) => {
                    self.tabs.mod_errors.remove(&project);
                    self.tabs.extras.remove(&pack);
                    self.ensure_extras(slug);
                }
                Err(e) => {
                    self.tabs.mod_errors.insert(project, e);
                }
            }
        }
        ui.horizontal(|ui| {
            let label = if self.tabs.mods_open { "Fechar busca de mods" } else { "Adicionar mods" };
            if glass::button(ui, &bd, label, vec2(190.0, 34.0), 14.0, Some(accent), true).clicked() {
                self.tabs.mods_open = !self.tabs.mods_open;
            }
        });
        if !self.tabs.mods_open {
            return;
        }
        ui.add_space(8.0);
        let now = ctx.input(|i| i.time);
        if !self.tabs.mod_search.started {
            self.tabs.mod_search.query.kind = Kind::Mod;
            self.tabs.mod_search.query.mc = Some(mc.to_string());
            if let Ok(q) = std::env::var("PHALANX_MODS_QUERY") {
                self.tabs.mod_search.query.text = q;
            }
            ui_discover::spawn_search(&mut self.tabs.mod_search, &ctx);
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.tabs.mod_search.query.text)
                .hint_text(format!("Buscar mods para Minecraft {mc}…"))
                .margin(egui::Margin::symmetric(12, 9))
                .desired_width(f32::INFINITY),
        );
        if r.changed() {
            self.tabs.mod_search.edit(|_| {});
            self.tabs.mod_search.text_edited_at = Some(now);
        }
        if ui_discover::debounce_due(self.tabs.mod_search.text_edited_at, now) {
            ui_discover::spawn_search(&mut self.tabs.mod_search, &ctx);
        } else if self.tabs.mod_search.text_edited_at.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        ui.add_space(8.0);
        if let Some(e) = self.tabs.mod_search.error.clone() {
            ui.colored_label(Color32::from_rgb(240, 130, 130), e);
        }
        let page = self.tabs.mod_search.results.clone();
        let hits = page.as_deref().map(|p| &p.hits);
        let total = self.tabs.mod_search.results.as_ref().map_or(0, |p| p.total);
        let (limit, offset) = (self.tabs.mod_search.query.limit, self.tabs.mod_search.query.offset);
        match hits {
            None if self.tabs.mod_search.loading => {
                ui.weak("Buscando…");
            }
            None => {}
            Some(h) if h.is_empty() => {
                ui.weak("Nenhum mod encontrado.");
            }
            Some(hits) => {
                // gancho de teste: PHALANX_MODS_INSTALL=<slug> instala quando os resultados chegam
                if let Ok(want) = std::env::var("PHALANX_MODS_INSTALL") {
                    if !self.tabs.mod_hook_sent {
                        self.tabs.mod_hook_sent = true;
                        self.install_extra(&ctx, slug, mc, &want);
                    }
                }
                let busy = matches!(*self.phase.lock().unwrap(), Phase::Working | Phase::Playing) || self.tabs.mod_installing.is_some();
                let installed: Vec<String> = self.tabs.extras.get(slug).map(|v| v.iter().map(|m| m.slug.clone()).collect()).unwrap_or_default();
                for h in hits.iter() {
                    self.mod_hit_row(ui, &bd, slug, mc, h, installed.contains(&h.slug), busy);
                    ui.add_space(6.0);
                }
            }
        }
        // páginas: ‹ N ›
        let pages = ui_discover::page_count(total, limit);
        if pages > 1 {
            let current = offset / limit.max(1) + 1;
            let mut goto = None;
            ui.horizontal(|ui| {
                if glass::button(ui, &bd, "‹", vec2(40.0, 30.0), 14.0, None, current > 1).clicked() {
                    goto = Some(current - 1);
                }
                ui.label(format!("Página {current} de {pages}"));
                if glass::button(ui, &bd, "›", vec2(40.0, 30.0), 14.0, None, current < pages).clicked() {
                    goto = Some(current + 1);
                }
            });
            if let Some(p) = goto {
                self.tabs.mod_search.query.offset = ui_discover::offset_for_page(p, limit);
                ui_discover::spawn_search(&mut self.tabs.mod_search, &ctx);
            }
        }
        ui.add_space(8.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn mod_hit_row(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop, slug: &str, mc: &str, h: &search::Hit, installed: bool, busy: bool) {
        let ctx = ui.ctx().clone();
        let accent = crate::accent_of(&self.cfg);
        let valid = extra_mods::valid_project_ref(&h.slug);
        let adding = self.tabs.mod_installing.as_deref() == Some(h.slug.as_str());
        let mut click = false;
        ui.horizontal(|ui| {
            match h.icon_url.as_ref().and_then(|u| self.icons.get(u)) {
                Some(t) => {
                    ui.add(egui::Image::new(&t).fit_to_exact_size(vec2(44.0, 44.0)).corner_radius(10));
                }
                None => {
                    let (rc, _) = ui.allocate_exact_size(vec2(44.0, 44.0), egui::Sense::hover());
                    ui.painter().rect_filled(rc, 10, Color32::from_white_alpha(18));
                }
            }
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 150.0).max(80.0));
                ui.add(egui::Label::new(RichText::new(&h.title).size(15.0)).truncate());
                ui.add(egui::Label::new(RichText::new(format!("{} · {} downloads", crate::ui_discover::category_label(h.categories.first().map_or("", |c| c.as_str())), fmt::compact_count(h.downloads))).size(12.0).weak()).truncate());
                ui.add(egui::Label::new(RichText::new(&h.description).size(12.0).color(Color32::from_white_alpha(170))).truncate());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if adding { "Instalando…" } else if installed { "Instalado" } else { "Instalar" };
                let enabled = valid && !installed && !busy;
                click = glass::button(ui, bd, label, vec2(120.0, 32.0), 13.0, enabled.then_some(accent), enabled).clicked();
            });
        });
        if let Some(e) = self.tabs.mod_errors.get(&h.slug) {
            ui.add(egui::Label::new(RichText::new(e).size(12.0).color(Color32::from_rgb(240, 130, 130))).wrap());
        }
        if click {
            self.install_extra(&ctx, slug, mc, &h.slug.clone());
        }
    }

    fn install_extra(&mut self, ctx: &egui::Context, pack: &str, mc: &str, project: &str) {
        let busy = matches!(*self.phase.lock().unwrap(), Phase::Working | Phase::Playing);
        if busy || self.tabs.mod_installing.is_some() || !can_add_mods(pack) || !extra_mods::valid_project_ref(project) {
            return;
        }
        self.tabs.mod_installing = Some(project.to_string());
        self.tabs.mod_errors.remove(project);
        // ocupa a fila global: nada de Jogar/Reinstalar/Remover o pack enquanto os jars chegam
        *crate::launcher::PROGRESS.lock().unwrap() = crate::launcher::Progress { stage: 1, text: "Baixando mod".into(), sub: 0.0 };
        *self.phase.lock().unwrap() = Phase::Working;
        *self.active_slug.lock().unwrap() = Some(pack.to_string());
        let phase = self.phase.clone();
        let (pack, mc, project, out, ctx) = (pack.to_string(), mc.to_string(), project.to_string(), self.tabs.mod_result.clone(), ctx.clone());
        std::thread::spawn(move || {
            // um pânico aqui não pode deixar a fila travada: sempre devolve um resultado e libera a fase
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                tokio::runtime::Runtime::new().map_err(|e| e.to_string()).and_then(|rt| {
                    rt.block_on(async { extra_mods::install_mod(&crate::launcher::http_client()?, &crate::paths::data_dir(), &pack, &mc, &project).await })
                        .map_err(|e| friendly_install_error(&format!("{e:#}")))
                })
            }));
            let res = run.unwrap_or_else(|_| Err("erro interno ao instalar o mod".to_string()));
            *phase.lock().unwrap() = Phase::Idle;
            *out.lock().unwrap() = Some((pack, project, res));
            ctx.request_repaint();
        });
    }

    /// Confirmação e remoção de um mod extra (apaga só o que está no registro).
    pub(crate) fn remove_extra(&mut self, slug: &str, project_id: &str) {
        if let Err(e) = extra_mods::remove_extra_in(&crate::paths::data_dir(), slug, project_id) {
            self.detail_error = Some(format!("{e:#}"));
        }
        self.tabs.extras.remove(slug);
        self.tabs.confirm_extra = None;
        self.ensure_extras(slug);
    }

    pub(crate) fn confirm_extra_state(&mut self) -> &mut Option<String> {
        &mut self.tabs.confirm_extra
    }

    fn start_top_load(&mut self, ctx: &egui::Context, slug: &str) {
        self.tabs.top_loading = true;
        let (slug, out, ctx) = (slug.to_string(), self.tabs.top_incoming.clone(), ctx.clone());
        std::thread::spawn(move || {
            let list = instfs::list_top_in(&crate::paths::data_dir(), &slug);
            *out.lock().unwrap() = Some((slug, list));
            ctx.request_repaint();
        });
    }

    fn files_tab(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop, slug: &str) {
        let ctx = ui.ctx().clone();
        let arrived = self.tabs.top_incoming.lock().unwrap().take();
        if let Some((s, list)) = arrived {
            self.tabs.top_loading = false;
            self.tabs.top.insert(s, list);
        }
        if !self.tabs.top_loading && !self.tabs.top.contains_key(slug) {
            self.start_top_load(&ctx, slug);
        }
        let dir = instance::instance_dir(slug);
        let mut reload = false;
        let mut open: Option<std::path::PathBuf> = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Arquivos").size(18.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glass::button(ui, bd, "Abrir pasta", vec2(120.0, 32.0), 13.0, None, true).clicked() {
                    open = Some(dir.clone());
                }
                reload = glass::button(ui, bd, "Atualizar", vec2(110.0, 32.0), 13.0, None, !self.tabs.top_loading).clicked();
            });
        });
        ui.add_space(8.0);
        match self.tabs.top.get(slug) {
            None => {
                ui.weak("Carregando…");
            }
            Some(list) if list.is_empty() => {
                ui.weak("Esta pasta ainda não existe: instale o modpack primeiro.");
            }
            Some(list) => {
                egui::ScrollArea::vertical().id_salt("files-list").max_height(380.0).auto_shrink([false, true]).show_rows(ui, 38.0, list.len(), |ui, range| {
                    for e in &list[range] {
                        ui.horizontal(|ui| {
                            let (rc, _) = ui.allocate_exact_size(vec2(22.0, 18.0), egui::Sense::hover());
                            let col = Color32::from_white_alpha(if e.is_dir { 190 } else { 120 });
                            if e.is_dir {
                                ui.painter().rect_filled(egui::Rect::from_min_size(rc.min + vec2(0.0, 3.0), vec2(22.0, 14.0)), 3, col);
                                ui.painter().rect_filled(egui::Rect::from_min_size(rc.min, vec2(10.0, 5.0)), 2, col);
                            } else {
                                ui.painter().rect_stroke(egui::Rect::from_min_size(rc.min + vec2(4.0, 0.0), vec2(14.0, 18.0)), 2, egui::Stroke::new(1.5, col), egui::StrokeKind::Inside);
                            }
                            ui.vertical(|ui| {
                                ui.add(egui::Label::new(RichText::new(&e.name).size(15.0)).truncate());
                                let sub = match e.items {
                                    Some(n) => format!("{n} {} · {}", if n == 1 { "item" } else { "itens" }, instfs::human_bytes(e.size)),
                                    None => instfs::human_bytes(e.size),
                                };
                                ui.label(RichText::new(sub).size(12.0).weak());
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if glass::button(ui, bd, "Abrir", vec2(80.0, 28.0), 13.0, None, true).clicked() {
                                    open = Some(dir.join(&e.name));
                                }
                            });
                        });
                    }
                });
            }
        }
        if let Some(p) = open {
            if let Err(e) = std::process::Command::new(crate::ui_detail::opener_command(std::env::consts::OS)).arg(&p).spawn() {
                self.detail_error = Some(format!("não consegui abrir {}: {e}", p.display()));
            }
        }
        if reload {
            self.start_top_load(&ctx, slug);
        }
    }

    fn start_log_load(&mut self, ctx: &egui::Context, key: &str, path: std::path::PathBuf, now: f64) {
        self.tabs.log_loading = true;
        self.tabs.log_loaded_at = now;
        let (key, out, ctx) = (key.to_string(), self.tabs.log_incoming.clone(), ctx.clone());
        std::thread::spawn(move || {
            *out.lock().unwrap() = Some((key, instfs::tail_text(&path, LOG_LINES, LOG_BYTES)));
            ctx.request_repaint();
        });
    }

    /// O fim do arquivo de log, lido em segundo plano e relido enquanto `live`.
    /// `None` = ainda carregando; `Some(None)` = o arquivo não existe.
    pub(crate) fn polled_log(&mut self, ctx: &egui::Context, key: &str, path: std::path::PathBuf, live: bool) -> Option<Option<String>> {
        let now = ctx.input(|i| i.time);
        let arrived = self.tabs.log_incoming.lock().unwrap().take();
        if let Some((k, text)) = arrived {
            self.tabs.log_loading = false;
            self.tabs.log.insert(k, text);
        }
        let stale = if live { now - self.tabs.log_loaded_at >= LOG_REFRESH_SECS } else { self.tabs.log_live };
        if !self.tabs.log_loading && (!self.tabs.log.contains_key(key) || stale) {
            self.tabs.log_live = live;
            self.start_log_load(ctx, key, path, now);
        }
        if live {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        self.tabs.log.get(key).cloned()
    }

    /// Faz a próxima tela ler o log de novo.
    pub(crate) fn forget_log(&mut self, key: &str) {
        self.tabs.log.remove(key);
    }

    fn logs_tab(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop, slug: &str) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let Some(path) = instfs::log_path_in(&crate::paths::data_dir(), slug) else { return };
        let playing_this = self.active_slug.lock().unwrap().as_deref() == Some(slug) && matches!(*self.phase.lock().unwrap(), Phase::Playing);
        self.polled_log(&ctx, slug, path.clone(), playing_this);
        let mut reload = false;
        let mut open = false;
        let mut copy = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Logs do jogo").size(18.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                open = glass::button(ui, bd, "Abrir pasta", vec2(120.0, 32.0), 13.0, None, true).clicked();
                if let Some(Some(t)) = self.tabs.log.get(slug) {
                    if glass::button(ui, bd, "Copiar tudo", vec2(120.0, 32.0), 13.0, None, true).clicked() {
                        copy = Some(t.clone());
                    }
                }
                reload = glass::button(ui, bd, "Atualizar", vec2(110.0, 32.0), 13.0, None, !self.tabs.log_loading).clicked();
            });
        });
        ui.add_space(8.0);
        match self.tabs.log.get(slug) {
            Some(Some(text)) => {
                let lines: Vec<&str> = text.lines().collect();
                egui::ScrollArea::vertical().id_salt("log-view").max_height(420.0).stick_to_bottom(true).auto_shrink([false, true]).show_rows(
                    ui,
                    16.0,
                    lines.len(),
                    |ui, range| {
                        for l in &lines[range] {
                            ui.add(egui::Label::new(RichText::new(*l).monospace().size(12.0).color(Color32::from_white_alpha(215))).truncate());
                        }
                    },
                );
            }
            Some(None) => {
                ui.weak("Este modpack ainda não foi jogado.");
            }
            None => {
                ui.weak("Carregando…");
            }
        }
        if let Some(t) = copy {
            ctx.copy_text(t);
        }
        if open {
            let dir = instance::instance_dir(slug).join("logs");
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = std::process::Command::new(crate::ui_detail::opener_command(std::env::consts::OS)).arg(&dir).spawn() {
                self.detail_error = Some(format!("não consegui abrir {}: {e}", dir.display()));
            }
        }
        if reload {
            self.start_log_load(&ctx, slug, path, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_delete_world_blocked_while_busy_same_pack() {
        assert!(can_delete_world("a", None, false));
        assert!(can_delete_world("a", Some("a"), false));
        assert!(!can_delete_world("a", Some("a"), true), "jogando/instalando o mesmo pack");
        assert!(can_delete_world("a", Some("b"), true), "outro pack ocupado não atrapalha");
    }

    #[test]
    fn can_add_mods_excludes_default_pack() {
        assert!(!can_add_mods(crate::library::DEFAULT_SLUG));
        assert!(can_add_mods("fabulously-optimized"));
    }

    #[test]
    fn extra_rows_merge_before_pack_rows() {
        let pack = vec![crate::modrinth::ModRow { title: "Fabric API".into(), version: "1".into(), file: "fabric-api.jar".into(), icon_url: None }];
        let extras = vec![crate::extra_mods::ExtraMod {
            project_id: "AAA".into(),
            slug: "lithium".into(),
            title: "Lithium".into(),
            version: "0.12".into(),
            file: "lithium.jar".into(),
            sha1: "00".into(),
            dependency: false,
            icon_url: Some("https://cdn.modrinth.com/x.webp".into()),
        }];
        let rows = merge_rows(&pack, &extras);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].title, rows[0].extra_id), ("Lithium", Some("AAA")));
        assert_eq!((rows[1].title, rows[1].extra_id), ("Fabric API", None));
        assert_eq!(rows[0].icon_url, Some("https://cdn.modrinth.com/x.webp"));
        assert_eq!(merge_rows(&pack, &[]).len(), 1);
        assert_eq!(merge_rows(&[], &extras).len(), 1);
    }

    #[test]
    fn friendly_install_error_translates_network_text_only() {
        assert!(friendly_install_error("error sending request for url (https://api.modrinth.com/)").contains("sem internet"));
        assert_eq!(friendly_install_error("este mod já está no modpack"), "este mod já está no modpack");
    }
}
