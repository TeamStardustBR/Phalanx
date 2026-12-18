//! Tela Descobrir: busca de modpacks no Modrinth e instalação.
use crate::search::{self, Env, Query};
use crate::ui_library::{ellipsize, now_unix};
use crate::{App, Page, Phase, accent_of, fmt, glass, launcher};
use eframe::egui::{self, Color32, FontId, Rect, RichText, pos2, vec2};
use std::sync::{Arc, Mutex};

/// Tempo parado depois da última tecla antes de buscar.
pub(crate) const SEARCH_WAIT: f64 = 0.3;

pub(crate) fn debounce_due(last_edit: Option<f64>, now: f64) -> bool {
    last_edit.is_some_and(|t| now - t >= SEARCH_WAIT)
}

pub(crate) type Incoming = Arc<Mutex<Option<(u64, Result<search::Page, String>)>>>;

/// Estado da tela Descobrir.
#[derive(Default)]
pub(crate) struct Discover {
    pub(crate) query: Query,
    pub(crate) text_edited_at: Option<f64>,
    /// Número da última busca disparada: respostas de buscas anteriores são ignoradas.
    pub(crate) seq: u64,
    pub(crate) started: bool,
    pub(crate) hide_installed: bool,
    hook_sent: bool,
    /// Slug cuja adição à biblioteca está em andamento (antes de o download começar).
    pub(crate) installing: Option<String>,
    pub(crate) install_errors: std::collections::HashMap<String, String>,
    pub(crate) install_result: Arc<Mutex<Option<(String, Result<(String, crate::modrinth::ProjectMeta), String>)>>>,
    pub(crate) loading: bool,
    pub(crate) results: Option<Arc<search::Page>>,
    pub(crate) error: Option<String>,
    pub(crate) incoming: Incoming,
}


/// Categorias do Modrinth em português (as desconhecidas aparecem com a inicial maiúscula).
pub(crate) fn category_label(slug: &str) -> String {
    let known = match slug {
        "adventure" => "Aventura",
        "challenging" => "Desafiador",
        "combat" => "Combate",
        "kitchen-sink" => "Misto",
        "lightweight" => "Leve",
        "magic" => "Magia",
        "multiplayer" => "Multijogador",
        "optimization" => "Otimização",
        "quests" => "Missões",
        "technology" => "Tecnologia",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    let mut c = slug.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// Etiquetas da carta: ambiente, até 3 categorias e por último "Fabric".
pub(crate) fn chips_for(h: &search::Hit) -> Vec<String> {
    let mut v = Vec::new();
    match h.environment {
        Env::Client => v.push("Cliente".to_string()),
        Env::ClientServer => v.push("Cliente e servidor".to_string()),
        Env::Other => {}
    }
    v.extend(h.categories.iter().filter(|c| *c != "fabric").take(3).map(|c| category_label(c)));
    v.push("Fabric".to_string());
    v
}

/// Versões do Minecraft oferecidas no filtro (todas passam em `mc_supported`).
pub(crate) const FILTER_VERSIONS: [&str; 8] = ["1.21.4", "1.21.1", "1.20.6", "1.20.4", "1.20.1", "1.19.4", "1.19.2", "26.1"];
/// Categorias de modpack do Modrinth oferecidas no filtro.
pub(crate) const CATEGORIES: [&str; 10] =
    ["adventure", "challenging", "combat", "kitchen-sink", "lightweight", "magic", "multiplayer", "optimization", "quests", "technology"];
const PAGE_SIZES: [usize; 3] = [10, 20, 50];

/// Pode instalar? Slug válido, ainda fora da biblioteca, launcher livre e nenhuma instalação já começada.
pub(crate) fn can_install(slug: &str, in_library: bool, busy: bool, installing: &Option<String>) -> bool {
    crate::library::valid_slug(slug) && !in_library && !busy && installing.is_none()
}

/// Aviso quando o pack entrou na biblioteca mas o download não pôde começar (outra tarefa tomou a vez).
pub(crate) fn not_started_note(started: bool) -> Option<String> {
    (!started).then(|| "Adicionado, mas o download não começou porque outro estava em andamento. Use Jogar ou Reinstalar.".to_string())
}

pub(crate) fn page_count(total: usize, limit: usize) -> usize {
    total.div_ceil(limit.max(1))
}

/// `page` começa em 1.
pub(crate) fn offset_for_page(page: usize, limit: usize) -> usize {
    page.saturating_sub(1) * limit
}

const CARD_H: f32 = 132.0;
const ICON: f32 = 96.0;
const RIGHT_W: f32 = 150.0;

/// Corta o texto para caber em `width` pontos (estimativa por caractere).
fn fit(text: &str, width: f32, size: f32) -> String {
    ellipsize(text, ((width / (size * 0.52)) as usize).max(4))
}

/// Marca a busca como em andamento e a dispara numa thread; o resultado volta por `d.incoming`.
pub(crate) fn spawn_search(d: &mut Discover, ctx: &egui::Context) {
    d.seq += 1;
    d.loading = true;
    d.started = true;
    d.text_edited_at = None;
    let (seq, query, out, ctx) = (d.seq, d.query.clone(), d.incoming.clone(), ctx.clone());
    std::thread::spawn(move || {
        let res = tokio::runtime::Runtime::new().map_err(|e| e.to_string()).and_then(|rt| {
            rt.block_on(async { search::search(&launcher::http_client()?, &query).await }).map_err(|e| {
                if e.downcast_ref::<reqwest::Error>().is_some() {
                    "não consegui falar com o Modrinth (sem internet?)".to_string()
                } else {
                    e.to_string()
                }
            })
        });
        let mut slot = out.lock().unwrap();
        // uma busca antiga e lenta não pode sobrescrever o resultado de uma mais nova ainda não lido
        if slot.as_ref().is_none_or(|(s, _)| *s < seq) {
            *slot = Some((seq, res));
        }
        drop(slot);
        ctx.request_repaint();
    });
}

impl Discover {
    /// Recebe o resultado de uma busca. Só vale se for da busca atual; falha mantém a lista anterior.
    pub(crate) fn accept(&mut self, seq: u64, res: Result<search::Page, String>) -> bool {
        if seq != self.seq {
            return false;
        }
        self.loading = false;
        match res {
            Ok(page) => {
                self.results = Some(Arc::new(page));
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
        true
    }

    /// Muda a consulta (texto, ordem, filtro, “Ver”): a lista volta para a primeira página.
    pub(crate) fn edit(&mut self, f: impl FnOnce(&mut Query)) {
        f(&mut self.query);
        self.query.offset = 0;
    }
}

impl App {
    /// Dispara a busca da consulta atual numa thread; o resultado volta por `incoming`.
    pub(crate) fn start_search(&mut self, ctx: &egui::Context) {
        spawn_search(&mut self.discover, ctx);
    }

    /// Clique em Instalar: adiciona à biblioteca numa thread; quando termina, `poll_install` começa o download.
    pub(crate) fn install_from_discover(&mut self, ctx: &egui::Context, slug: &str) {
        let in_library = self.library.lock().unwrap().get(slug).is_some();
        let busy = matches!(*self.phase.lock().unwrap(), Phase::Working | Phase::Playing);
        if !can_install(slug, in_library, busy, &self.discover.installing) {
            return;
        }
        self.discover.installing = Some(slug.to_string());
        self.discover.install_errors.remove(slug);
        let (slug, library, out, ctx) = (slug.to_string(), self.library.clone(), self.discover.install_result.clone(), ctx.clone());
        std::thread::spawn(move || {
            let res = crate::ui_library::add_modpack(&slug, &library);
            *out.lock().unwrap() = Some((slug, res));
            ctx.request_repaint();
        });
    }

    /// Chamado todo quadro: a adição terminou? Sucesso começa o download (sem abrir o jogo); falha vira
    /// erro na carta. Roda mesmo que o jogador tenha saído da tela Descobrir.
    pub(crate) fn poll_install(&mut self, ctx: &egui::Context) {
        let arrived = self.discover.install_result.lock().unwrap().take();
        let Some((slug, res)) = arrived else { return };
        self.discover.installing = None;
        match res {
            Ok((s, meta)) => {
                self.metas.insert(s.clone(), meta);
                let started = self.play_with(ctx, &s, false, false);
                if let Some(note) = not_started_note(started) {
                    self.discover.install_errors.insert(s, note);
                }
            }
            Err(e) => {
                self.discover.install_errors.insert(slug, e);
            }
        }
    }

    pub(crate) fn discover_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let arrived = self.discover.incoming.lock().unwrap().take();
        if let Some((seq, res)) = arrived {
            self.discover.accept(seq, res);
        }
        if !self.discover.started {
            self.start_search(&ctx);
        }
        // gancho de teste: PHALANX_DISCOVER_INSTALL=<slug> clica em Instalar quando os resultados chegam
        if let Ok(slug) = std::env::var("PHALANX_DISCOVER_INSTALL") {
            if self.discover.results.is_some() && !self.discover.hook_sent {
                self.discover.hook_sent = true;
                self.install_from_discover(&ctx, &slug);
            }
        }
        ui.add_space(8.0);
        ui.label(RichText::new("Descobrir modpacks").size(24.0));
        ui.add_space(14.0);
        let resp = ui.add(
            egui::TextEdit::singleline(&mut self.discover.query.text)
                .hint_text("Buscar modpacks…")
                .margin(egui::Margin::symmetric(12, 9))
                .desired_width(f32::INFINITY),
        );
        if resp.changed() {
            self.discover.edit(|_| {});
            self.discover.text_edited_at = Some(now);
        }
        if debounce_due(self.discover.text_edited_at, now) {
            self.start_search(&ctx);
        } else if self.discover.text_edited_at.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        ui.add_space(10.0);
        let bd = self.bd.clone();
        self.controls_row(ui, &bd, &ctx);
        ui.add_space(10.0);
        if let Some(e) = self.discover.error.clone() {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::from_rgb(240, 130, 130), e);
                if glass::button(ui, &bd, "Tentar de novo", vec2(140.0, 30.0), 13.0, None, true).clicked() {
                    self.start_search(&ctx);
                }
            });
            ui.add_space(8.0);
        }
        let page = self.discover.results.clone(); // Arc: copiar a página inteira a cada quadro era caro
        let hits = page.as_deref().map(|p| &p.hits);
        match hits {
            None if self.discover.loading => {
                ui.weak("Buscando…");
            }
            None => {}
            Some(hits) if hits.is_empty() => {
                ui.weak("Nenhum modpack encontrado.");
            }
            Some(hits) => {
                let busy = matches!(*self.phase.lock().unwrap(), Phase::Working | Phase::Playing);
                for h in hits.iter() {
                    let in_library = self.library.lock().unwrap().get(&h.slug).is_some();
                    if in_library && self.discover.hide_installed {
                        continue;
                    }
                    self.result_card(ui, &bd, h, in_library, busy);
                    ui.add_space(10.0);
                }
            }
        }
    }

    /// "Ordenar por", "Ver" e a paginação. Mudar ordem ou tamanho busca na hora, da primeira página.
    fn controls_row(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop, ctx: &egui::Context) {
        let accent = accent_of(&self.cfg);
        let (mut sort, mut limit) = (self.discover.query.sort, self.discover.query.limit);
        let mut goto = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Ordenar por:").weak());
            egui::ComboBox::from_id_salt("disc-sort").selected_text(sort.label()).show_ui(ui, |ui| {
                for s in search::Sort::ALL {
                    ui.selectable_value(&mut sort, s, s.label());
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("Ver:").weak());
            egui::ComboBox::from_id_salt("disc-limit").selected_text(limit.to_string()).show_ui(ui, |ui| {
                for n in PAGE_SIZES {
                    ui.selectable_value(&mut limit, n, n.to_string());
                }
            });
            ui.add_space(8.0);
            let total = self.discover.results.as_ref().map_or(0, |p| p.total);
            let pages = page_count(total, self.discover.query.limit);
            let current = self.discover.query.offset / self.discover.query.limit.max(1) + 1;
            for link in fmt::page_links(current, pages) {
                match link {
                    None => {
                        ui.label("…");
                    }
                    Some(p) => {
                        let tint = (p == current).then_some(accent);
                        if glass::button(ui, bd, &p.to_string(), vec2(40.0, 30.0), 13.0, tint, p != current).clicked() {
                            goto = Some(p);
                        }
                    }
                }
            }
        });
        if sort != self.discover.query.sort || limit != self.discover.query.limit {
            self.discover.edit(|q| {
                q.sort = sort;
                q.limit = limit;
            });
            self.start_search(ctx);
        } else if let Some(p) = goto {
            self.discover.query.offset = offset_for_page(p, self.discover.query.limit);
            self.start_search(ctx);
        }
    }

    /// Painel da direita da tela Descobrir: filtros (no lugar do nick e das notícias).
    pub(crate) fn discover_filters(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop, ctx: &egui::Context) {
        let accent = accent_of(&self.cfg);
        let (mut mc, mut cat) = (self.discover.query.mc.clone(), self.discover.query.category.clone());
        glass::toggle(ui, bd, accent, &mut self.discover.hide_installed, "Ocultar já instalado");
        ui.add_space(10.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::CollapsingHeader::new(RichText::new("Versão do jogo").size(15.0)).show(ui, |ui| {
                ui.selectable_value(&mut mc, None, "Todas");
                for v in FILTER_VERSIONS {
                    ui.selectable_value(&mut mc, Some(v.to_string()), v);
                }
            });
            ui.label(RichText::new("Carregador").weak());
            ui.label("Fabric");
            ui.add_space(6.0);
            egui::CollapsingHeader::new(RichText::new("Categoria").size(15.0)).show(ui, |ui| {
                ui.selectable_value(&mut cat, None, "Todas");
                for c in CATEGORIES {
                    ui.selectable_value(&mut cat, Some(c.to_string()), category_label(c));
                }
            });
        });
        if mc != self.discover.query.mc || cat != self.discover.query.category {
            self.discover.edit(|q| {
                q.mc = mc;
                q.category = cat;
            });
            self.start_search(ctx);
        }
    }

    /// Uma carta de resultado, como no app do Modrinth: ícone, título e autor, descrição, etiquetas e,
    /// à direita, o botão e as estatísticas.
    fn result_card(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop, h: &search::Hit, in_library: bool, busy: bool) {
        let accent = accent_of(&self.cfg);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), CARD_H), egui::Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        ui.painter().add(egui::Shape::Vec(glass::material_shapes(bd, rect, 20.0)));
        let icon_rect = Rect::from_min_size(rect.min + vec2(16.0, (CARD_H - ICON) / 2.0), vec2(ICON, ICON));
        match h.icon_url.as_ref().and_then(|u| self.icons.get(u)) {
            Some(t) => egui::Image::new(&t).corner_radius(16).paint_at(ui, icon_rect),
            None => {
                ui.painter().rect_filled(icon_rect, 16, Color32::from_white_alpha(18));
            }
        }
        let text_x = icon_rect.right() + 16.0;
        let text_w = (rect.right() - RIGHT_W - 20.0 - text_x).max(80.0);
        let p = ui.painter().clone();
        let show_author = text_w > 300.0 && !h.author.is_empty(); // estreito: o título ganha o espaço todo
        let title = fit(&h.title, if show_author { text_w * 0.62 } else { text_w }, 18.0);
        let title_g = p.layout_no_wrap(title, FontId::proportional(18.0), Color32::WHITE);
        let title_w = title_g.size().x;
        p.galley(pos2(text_x, rect.top() + 14.0), title_g, Color32::WHITE);
        if show_author {
            let by = fit(&format!("por {}", h.author), (text_w - title_w - 10.0).max(40.0), 13.0);
            p.text(pos2(text_x + title_w + 8.0, rect.top() + 19.0), egui::Align2::LEFT_TOP, by, FontId::proportional(13.0), Color32::from_white_alpha(150));
        }
        let mut job = egui::text::LayoutJob::simple(h.description.clone(), FontId::proportional(14.0), Color32::from_white_alpha(200), text_w);
        job.wrap.max_rows = 2;
        job.wrap.overflow_character = Some('…');
        p.galley(pos2(text_x, rect.top() + 42.0), p.layout_job(job), Color32::from_white_alpha(200));
        // etiquetas
        let mut x = text_x;
        let y = rect.bottom() - 16.0 - 24.0;
        for chip in chips_for(h) {
            let g = p.layout_no_wrap(chip, FontId::proportional(12.0), Color32::from_white_alpha(210));
            let r = Rect::from_min_size(pos2(x, y), g.size() + vec2(18.0, 8.0));
            if r.right() > text_x + text_w {
                break;
            }
            p.add(egui::Shape::Vec(glass::pill(r, 12.0, Color32::from_white_alpha(22), 0.4)));
            p.galley(r.min + vec2(9.0, 4.0), g, Color32::from_white_alpha(210));
            x = r.right() + 6.0;
        }
        // coluna da direita
        let right = rect.right() - 16.0;
        let btn = Rect::from_min_size(pos2(right - 124.0, rect.top() + 14.0), vec2(124.0, 36.0));
        let valid = crate::library::valid_slug(&h.slug);
        let working = self.active_slug.lock().unwrap().as_deref() == Some(h.slug.as_str())
            && matches!(*self.phase.lock().unwrap(), Phase::Working);
        let adding = self.discover.installing.as_deref() == Some(h.slug.as_str());
        let label = if working || adding { "Instalando…" } else if in_library { "Na biblioteca" } else { "Instalar" };
        let enabled = can_install(&h.slug, in_library, busy, &self.discover.installing);
        // `new_child` não mexe no cursor da lista (o `scope_builder`/`put` empurrava a próxima carta para cima)
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(btn));
        let install_clicked = glass::button(&mut child, bd, label, btn.size(), 14.0, enabled.then_some(accent), enabled).clicked();
        let dim = Color32::from_white_alpha(160);
        let failure = self.discover.install_errors.get(&h.slug).cloned().or_else(|| {
            let is_active = self.active_slug.lock().unwrap().as_deref() == Some(h.slug.as_str());
            match &*self.phase.lock().unwrap() {
                Phase::Error(e) if is_active => Some(e.clone()),
                _ => None,
            }
        });
        if working {
            let frac = launcher::overall_progress(&launcher::PROGRESS.lock().unwrap());
            let slot = Rect::from_min_size(pos2(right - RIGHT_W, rect.top() + 62.0), vec2(RIGHT_W, 30.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(slot));
            glass::progress(&mut child, bd, frac, &format!("{:.0}%", frac * 100.0), accent);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        } else if let Some(e) = failure {
            let mut job = egui::text::LayoutJob::simple(e, FontId::proportional(12.0), Color32::from_rgb(240, 130, 130), RIGHT_W);
            job.wrap.max_rows = 3;
            job.wrap.overflow_character = Some('…');
            let g = p.layout_job(job);
            p.galley(pos2(right - RIGHT_W, rect.top() + 60.0), g, Color32::from_rgb(240, 130, 130));
        } else {
            let lines = [
            format!("{} downloads", fmt::compact_count(h.downloads)),
            format!("{} seguidores", fmt::compact_count(h.follows)),
            fmt::ago_iso(now_unix(), &h.updated),
        ];
            for (i, l) in lines.iter().enumerate() {
                p.text(pos2(right, rect.top() + 62.0 + i as f32 * 18.0), egui::Align2::RIGHT_TOP, l, FontId::proportional(13.0), dim);
            }
        }
        if install_clicked {
            self.install_from_discover(ui.ctx(), &h.slug);
        }
        if resp.clicked() && in_library && valid {
            self.page = Page::Detail(h.slug.clone());
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{Page, Sort};

    fn page(total: usize) -> Page {
        Page { hits: Vec::new(), total }
    }

    #[test]
    fn debounce_waits_300ms() {
        assert!(!debounce_due(None, 10.0));
        assert!(!debounce_due(Some(10.0), 10.29));
        assert!(debounce_due(Some(10.0), 10.30));
    }

    #[test]
    fn seq_ignores_stale_results() {
        let mut d = Discover::default();
        d.seq = 5;
        d.loading = true;
        d.results = Some(Arc::new(page(1)));
        assert!(!d.accept(4, Ok(page(99))));
        assert!(d.loading, "resultado velho não encerra a busca atual");
        assert_eq!(d.results.as_ref().unwrap().total, 1);
        assert!(d.accept(5, Ok(page(7))));
        assert!(!d.loading);
        assert_eq!(d.results.as_ref().unwrap().total, 7);
    }

    #[test]
    fn seq_failure_keeps_previous_results() {
        let mut d = Discover::default();
        d.seq = 2;
        d.loading = true;
        d.results = Some(Arc::new(page(3)));
        assert!(d.accept(2, Err("sem internet".into())));
        assert!(!d.loading);
        assert_eq!(d.error.as_deref(), Some("sem internet"));
        assert_eq!(d.results.as_ref().unwrap().total, 3);
        assert!(d.accept(2, Ok(page(4))));
        assert_eq!(d.error, None, "sucesso limpa o erro");
    }

    #[test]
    fn new_query_resets_offset() {
        let mut d = Discover::default();
        d.query.offset = 40;
        d.edit(|q| q.sort = Sort::Downloads);
        assert_eq!(d.query.offset, 0);
        assert_eq!(d.query.sort, Sort::Downloads);
        d.query.offset = 20;
        d.edit(|q| q.text = "x".into());
        assert_eq!(d.query.offset, 0);
    }

    fn hit_with(env: search::Env, cats: &[&str]) -> search::Hit {
        search::Hit {
            slug: "s".into(),
            title: "T".into(),
            author: "A".into(),
            description: String::new(),
            categories: cats.iter().map(|c| c.to_string()).collect(),
            environment: env,
            icon_url: None,
            downloads: 0,
            follows: 0,
            updated: String::new(),
        }
    }

    #[test]
    fn chips_order_and_limit() {
        let h = hit_with(search::Env::Client, &["fabric", "lightweight", "multiplayer", "optimization", "quests"]);
        assert_eq!(chips_for(&h), vec!["Cliente", "Leve", "Multijogador", "Otimização", "Fabric"]);
        let h = hit_with(search::Env::ClientServer, &[]);
        assert_eq!(chips_for(&h), vec!["Cliente e servidor", "Fabric"]);
        let h = hit_with(search::Env::Other, &["adventure"]);
        assert_eq!(chips_for(&h), vec!["Aventura", "Fabric"]);
    }

    #[test]
    fn category_label_known_and_unknown() {
        assert_eq!(category_label("kitchen-sink"), "Misto");
        assert_eq!(category_label("technology"), "Tecnologia");
        assert_eq!(category_label("some-new-thing"), "Some-new-thing");
        assert_eq!(category_label(""), "");
    }

    #[test]
    fn page_count_rounds_up_and_handles_zero() {
        assert_eq!(page_count(0, 20), 0);
        assert_eq!(page_count(1, 20), 1);
        assert_eq!(page_count(20, 20), 1);
        assert_eq!(page_count(21, 20), 2);
        assert_eq!(page_count(5, 0), 5, "limit 0 vira 1");
    }

    #[test]
    fn offset_for_page_is_zero_based_and_clamped() {
        assert_eq!(offset_for_page(1, 20), 0);
        assert_eq!(offset_for_page(3, 20), 40);
        assert_eq!(offset_for_page(0, 20), 0);
    }

    #[test]
    fn filter_versions_are_supported() {
        assert!(FILTER_VERSIONS.iter().all(|v| crate::modrinth::mc_supported(v)));
        assert!(CATEGORIES.iter().all(|c| !category_label(c).is_empty()));
    }

    #[test]
    fn install_guard_blocks_duplicates_busy_and_invalid() {
        assert!(can_install("fabulously-optimized", false, false, &None));
        assert!(!can_install("fabulously-optimized", true, false, &None), "já na biblioteca");
        assert!(!can_install("fabulously-optimized", false, true, &None), "launcher ocupado");
        assert!(!can_install("fabulously-optimized", false, false, &Some("outro".into())), "outra instalação em andamento");
        assert!(!can_install("../x", false, false, &None), "slug inválido");
        assert!(!can_install("Maiuscula", false, false, &None));
    }

    #[test]
    fn download_not_started_explains_itself() {
        assert_eq!(not_started_note(true), None);
        assert!(not_started_note(false).unwrap().contains("Reinstalar"));
    }
}
