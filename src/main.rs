//! Phalanx launcher — PROTÓTIPO.
//!
//! Sem argumentos: abre a janela.
//! Com argumentos (modo terminal): phalanx-launcher <slug> [nick] [--mc 1.21.4] [--dry]
// no Windows publicado, o launcher é um programa de janela: sem terminal atrás dele
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod accounts;
mod discord;
mod fmt;
mod glass;
mod java_runtime;
mod extra_mods;
mod icons;
mod instfs;
mod instance;
mod launcher;
mod library;
mod mod_toggle;
mod modrinth;
mod msauth;
mod paths;
mod search;
mod ui_console;
mod ui_detail;
mod ui_discover;
mod ui_home;
mod ui_library;
mod ui_mods;
mod ui_profile;
mod ui_tabs;
mod ui_update;
mod update;

use anyhow::{Context, Result, bail};
use eframe::egui::{self, Color32, RichText, Stroke};
use eframe::egui_wgpu::{self, wgpu};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------- configuração (config.json, na pasta de dados) ----------

/// Campos desconhecidos para a janela (`renderer`, `blur`) são só preservados.
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Config {
    nick: String,
    memory_gb: u32,
    java_path: String,
    renderer: String,
    transparency: f32,
    blur: bool,
    accent: [u8; 3],
    /// acessibilidade: troca o vidro por superfícies opacas
    reduce_transparency: bool,
    /// acessibilidade: desliga animações
    reduce_motion: bool,
    /// força da refração do vidro (0..1)
    distortion: f32,
    /// modpack escolhido na tela inicial (um dos `MODPACKS`)
    modpack: String,
    /// o atualizador também oferece pré-releases; vazio até a primeira abertura de uma versão publicada
    prereleases: Option<bool>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            nick: "Player".into(),
            memory_gb: 4,
            java_path: String::new(),
            renderer: "auto".into(),
            transparency: 0.4,
            blur: true,
            accent: [37, 99, 235],
            reduce_transparency: false,
            reduce_motion: false,
            distortion: 0.7,
            modpack: library::DEFAULT_SLUG.into(),
            prereleases: None,
        }
    }
}

fn root() -> std::path::PathBuf {
    paths::data_dir()
}

fn config_path() -> std::path::PathBuf {
    root().join("config.json")
}

fn load_config() -> Config {
    let mut c: Config = std::fs::read(config_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    // quem ainda está com o azul padrão antigo passa para o azul do design
    if c.accent == [59, 130, 246] {
        c.accent = Config::default().accent;
    }
    c
}

pub(crate) fn save_config(c: &Config) {
    let _ = std::fs::create_dir_all(root());
    if let Ok(s) = serde_json::to_string_pretty(c) {
        let _ = std::fs::write(config_path(), s);
    }
}

// ---------- visual ----------

/// Vários modpacks (Descobrir, "Meus modpacks", detalhes). Desligado: o launcher é só do Stardust RP.
const MULTIMODPACK: bool = false;

/// Tela Perfil (contas). Ligada: a conta em uso aparece na tela inicial e abre o menu de contas. Desligada: o nick é digitado na tela inicial.
const PROFILE: bool = true;

/// Os modpacks que a tela inicial oferece: (slug no Modrinth, nome).
const MODPACKS: [(&str, &str); 2] = [(library::DEFAULT_SLUG, "Stardust RP"), ("fabulously-optimized", "Fabulously Optimized")];

const BG: Color32 = Color32::from_rgb(16, 17, 20);

fn accent_of(c: &Config) -> Color32 {
    Color32::from_rgb(c.accent[0], c.accent[1], c.accent[2])
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "adwaita-sans".into(),
        Arc::new(egui::FontData::from_static(include_bytes!("../assets/AdwaitaSans-Regular.ttf"))),
    );
    // vai na frente; as fontes padrão do egui ficam como reserva para símbolos
    if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        list.insert(0, "adwaita-sans".into());
    }
    // a Adwaita Sans é variável: os pesos do design saem do mesmo arquivo
    for (name, weight) in [("medium", 500.0), ("semibold", 600.0), ("extrabold", 800.0)] {
        let mut data = egui::FontData::from_static(include_bytes!("../assets/AdwaitaSans-Regular.ttf"));
        data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", weight)]);
        fonts.font_data.insert(name.into(), Arc::new(data));
        let mut list = fonts.families[&egui::FontFamily::Proportional].clone();
        list.insert(0, name.into());
        fonts.families.insert(egui::FontFamily::Name(name.into()), list);
    }
    ctx.set_fonts(fonts);
    ctx.global_style_mut(|st| {
        use egui::{FontFamily::Proportional, FontId, TextStyle};
        st.text_styles = [
            (TextStyle::Heading, FontId::new(24.0, Proportional)),
            (TextStyle::Body, FontId::new(15.0, Proportional)),
            (TextStyle::Button, FontId::new(15.0, Proportional)),
            (TextStyle::Small, FontId::new(12.5, Proportional)),
            (TextStyle::Monospace, FontId::new(14.0, egui::FontFamily::Monospace)),
        ]
        .into();
    });
}

fn setup_style(ctx: &egui::Context, accent: [u8; 3]) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.extreme_bg_color = Color32::from_black_alpha(80);
    // texto legível em cima do vidro
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, Color32::from_gray(232));
    v.weak_text_alpha = 0.85;
    // botões, listas, sliders e caixas: preenchimento e borda visíveis mesmo sem o mouse em cima
    v.widgets.inactive.weak_bg_fill = Color32::from_white_alpha(40);
    v.widgets.inactive.bg_fill = Color32::from_black_alpha(95); // trilho do slider, caixas
    v.slider_trailing_fill = true;
    v.selection.bg_fill = Color32::from_rgb(accent[0], accent[1], accent[2]);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(80));
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.hovered.weak_bg_fill = Color32::from_white_alpha(70);
    v.widgets.hovered.bg_fill = Color32::from_white_alpha(80);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(150));
    v.widgets.hovered.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    v.widgets.active.weak_bg_fill = Color32::from_white_alpha(95);
    v.widgets.active.bg_fill = Color32::from_white_alpha(100);
    v.widgets.active.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(190));
    v.widgets.active.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
    ] {
        w.corner_radius = egui::CornerRadius::same(14);
    }
    ctx.set_visuals(v);
}

/// Segundos de jogo a contar: só se o processo do jogo chegou a abrir (`run_game` devolveu `Ok`),
/// mesmo que ele tenha fechado com erro depois. Se nem abriu, não conta.
fn session_secs(result: &Result<std::process::ExitStatus>, elapsed: Duration) -> Option<u64> {
    result.as_ref().ok().map(|_| elapsed.as_secs())
}

/// Mensagem quando o jogo fecha com falha, apontando para o log que realmente existe.
fn game_exit_error(status: &str, log: &Path) -> String {
    format!("o jogo fechou com erro ({status}); veja {}", log.display())
}

// ---------- janela ----------

#[derive(Clone)]
enum Phase {
    Idle,
    Working,
    Playing,
    Error(String),
}

#[derive(PartialEq, Clone)]
enum Page {
    /// A biblioteca de modpacks.
    Library,
    /// Detalhes de um modpack (slug).
    Detail(String),
    /// Busca de modpacks no Modrinth.
    Discover,
    /// Contas do jogador.
    Profile,
    Settings,
    /// A saída do Java (`game.log`).
    Console,
}

struct App {
    cfg: Config,
    phase: Arc<Mutex<Phase>>,
    page: Page,
    /// Página desenhada por último e desde quando, para a transição entre telas.
    shown: (Page, f64),
    /// aba aberta em Configurações (0 Jogo, 1 Aparência, 2 Sistema)
    settings_tab: usize,
    settings_warm: bool,
    /// Java personalizado escolhido? E o caminho guardado enquanto se usa o automático.
    java_custom: bool,
    java_stash: String,
    /// Quando o jogador clicou em "Fechar jogo" (espera o segundo clique).
    kill_asked: Option<Instant>,
    /// Metadados (título, ícone) dos modpacks conhecidos, por slug: do cache ao abrir e atualizados pelo Modrinth.
    metas: std::collections::HashMap<String, modrinth::ProjectMeta>,
    /// Preenchido por threads que consultam o Modrinth: (slug, metadados). A interface esvazia a cada quadro.
    incoming_metas: Arc<Mutex<Vec<(String, modrinth::ProjectMeta)>>>,
    /// A biblioteca de modpacks; a thread do jogo registra o tempo jogado nela ao fechar.
    library: Arc<Mutex<library::Library>>,
    /// Slug do modpack da ÚLTIMA tarefa (instalando, jogando ou que terminou com erro): o progresso/erro
    /// aparece na carta certa. Quem manda em "há tarefa em andamento" é `phase`.
    active_slug: Arc<Mutex<Option<String>>>,
    /// `instance.json` de cada modpack da biblioteca (reler a cada segundo, não a cada quadro).
    instances: std::collections::HashMap<String, Option<instance::InstanceInfo>>,
    instances_checked: f64,
    /// Painel "Adicionar": aberto?, texto, erro, tarefa em andamento e o resultado vindo da thread.
    add_open: bool,
    add_text: String,
    add_error: Option<String>,
    add_busy: bool,
    add_result: Arc<Mutex<Option<Result<(String, modrinth::ProjectMeta), String>>>>,
    add_hook_sent: bool,
    /// Página de detalhes: menu ··· aberto?, confirmação de remoção, erro, aba e contagem de mods em cache.
    detail_menu: bool,
    confirm_remove: bool,
    /// resultado de "Remover", que roda numa thread (apagar a instância pode demorar)
    remove_result: Arc<Mutex<Option<Result<(), String>>>>,
    remove_busy: bool,
    detail_error: Option<String>,
    detail_tab: usize,
    detail_cache: Option<(String, Option<usize>)>,
    /// Versão do pack para a qual a lista de mods/contagem em memória foi montada (por slug).
    detail_ver: Option<(String, String)>,
    discover: ui_discover::Discover,
    tabs: ui_tabs::TabsState,
    accounts: accounts::Accounts,
    profile: ui_profile::ProfileState,
    /// Lista de mods do menu da tela inicial.
    mods: ui_mods::ModsState,
    /// gancho de teste: PHALANX_MENU já abriu o menu
    menu_hook_sent: bool,
    /// Lista de mods por modpack (resolvida pelo Modrinth, com cache em disco), erro e quem está carregando.
    mod_rows: std::collections::HashMap<String, Arc<Vec<modrinth::ModRow>>>,
    mod_rows_error: std::collections::HashMap<String, String>,
    mod_rows_loading: std::collections::HashSet<String>,
    incoming_rows: Arc<Mutex<Vec<(String, Result<Vec<modrinth::ModRow>, String>)>>>,
    bd: glass::Backdrop,
    bd_accent: [u8; 3],
    /// o ícone do launcher, para o topo da tela inicial
    logo: egui::TextureHandle,
    /// ícones em segundo plano, com cache em disco
    icons: icons::IconCache,
    /// gancho de teste: PHALANX_SCREENSHOT=arquivo.png salva só a janela do launcher e fecha
    shot_requested: bool,
    press_sent: bool,
    flipped: bool,
    release_sent: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut cfg = load_config();
        // gancho de teste: PHALANX_DISTORTION=0..1 (não grava no config.json)
        if let Some(d) = std::env::var("PHALANX_DISTORTION").ok().and_then(|v| v.parse::<f32>().ok()) {
            cfg.distortion = d.clamp(0.0, 1.0);
        }
        // gancho de teste: PHALANX_REDUCE=transparency,motion (não grava no config.json)
        if let Ok(v) = std::env::var("PHALANX_REDUCE") {
            cfg.reduce_transparency = v.contains("transparency");
            cfg.reduce_motion = v.contains("motion");
        }
        let accounts = accounts::Accounts::load_in(&accounts::accounts_path(), &cfg.nick);
        if !accounts::accounts_path().exists() {
            let _ = accounts.save_in(&accounts::accounts_path()); // primeiro uso: o nick atual vira a primeira conta
        }
        if PROFILE {
            cfg.nick = accounts.active().name.clone();
        }
        setup_fonts(&cc.egui_ctx);
        if cfg.prereleases.is_none() {
            // grava na primeira vez: depois de atualizar para uma release, o testador continua recebendo betas
            cfg.prereleases = update::installed_is_prerelease();
            if cfg.prereleases.is_some() {
                save_config(&cfg);
            }
        }
        update::start(cfg.prereleases.unwrap_or(false), cc.egui_ctx.clone());
        update::test_hook(&cc.egui_ctx);
        setup_style(&cc.egui_ctx, cfg.accent);
        let cfg_accent = cfg.accent;
        let java_custom = !cfg.java_path.is_empty();
        let mut lib = library::Library::load(&library::library_path());
        // os modpacks da tela inicial entram na biblioteca (metadados, instância e tempo jogado)
        let added = MODPACKS.iter().filter(|(slug, _)| lib.add(slug, ui_library::now_unix()).is_ok()).count();
        if added > 0 {
            let _ = lib.save(&library::library_path());
        }
        let library = Arc::new(Mutex::new(lib));
        let slugs: Vec<String> = library.lock().unwrap().entries().iter().map(|e| e.slug.clone()).collect();
        let mut metas = std::collections::HashMap::new();
        for s in &slugs {
            if let Some(m) = modrinth::load_cached_meta(s) {
                metas.insert(s.clone(), m);
            }
        }
        // atualiza título/ícone pelo Modrinth (silencioso se estiver offline)
        let incoming_metas = Arc::new(Mutex::new(Vec::new()));
        let (slot, ctx) = (incoming_metas.clone(), cc.egui_ctx.clone());
        std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Runtime::new() else { return };
            for slug in slugs {
                let fetched = rt.block_on(async { modrinth::fetch_meta(&launcher::http_client()?, &slug).await }).ok();
                if let Some(m) = fetched {
                    let _ = modrinth::save_meta(&m);
                    slot.lock().unwrap().push((slug, m));
                    ctx.request_repaint();
                }
            }
        });
        let phase = match std::env::var("PHALANX_PHASE").as_deref() {
            Ok("working") => {
                *launcher::PROGRESS.lock().unwrap() =
                    launcher::Progress { stage: 2, text: "Baixando o Minecraft".into(), sub: 0.6 };
                Phase::Working
            }
            Ok("playing") => Phase::Playing,
            Ok("error") => Phase::Error(
                "não consegui executar 'java' (Java 21 instalado?): No such file or directory (os error 2)".into(),
            ),
            _ => Phase::Idle,
        };
        let mut app = Self {
            shown: (Page::Library, f64::NEG_INFINITY),
            java_custom,
            java_stash: String::new(),
            kill_asked: None,
            cfg,
            phase: Arc::new(Mutex::new(phase)),
            page: if std::env::var("PHALANX_PAGE").as_deref() == Ok("settings") { Page::Settings } else if std::env::var("PHALANX_PAGE").as_deref() == Ok("console") { Page::Console } else if std::env::var("PHALANX_PAGE").as_deref() == Ok("discover") { Page::Discover } else if std::env::var("PHALANX_PAGE").as_deref() == Ok("profile") { Page::Profile } else if let Ok(slug) = std::env::var("PHALANX_DETAIL") { Page::Detail(slug) } else { Page::Library },
            settings_warm: false,
            settings_tab: std::env::var("PHALANX_TAB").ok().and_then(|v| v.parse().ok()).unwrap_or(0).min(2),
            metas,
            incoming_metas,
            library,
            active_slug: Arc::new(Mutex::new(None)),
            instances: std::collections::HashMap::new(),
            instances_checked: -10.0,
            add_open: std::env::var("PHALANX_ADD_TEXT").is_ok(),
            add_text: std::env::var("PHALANX_ADD_TEXT").unwrap_or_default(),
            add_error: None,
            add_busy: false,
            add_result: Arc::new(Mutex::new(None)),
            add_hook_sent: false,
            detail_menu: std::env::var("PHALANX_DETAIL_MENU").is_ok(),
            confirm_remove: std::env::var("PHALANX_DETAIL_CONFIRM").is_ok(),
            detail_error: None,
            remove_result: Arc::new(Mutex::new(None)),
            remove_busy: false,
            detail_tab: std::env::var("PHALANX_DETAIL_TAB").ok().and_then(|v| v.parse().ok()).unwrap_or(0).min(3),
            accounts,
            profile: Default::default(),
            mods: Default::default(),
            menu_hook_sent: false,
            tabs: {
                let mut t = ui_tabs::TabsState::default();
                t.mods_open = std::env::var("PHALANX_MODS_OPEN").is_ok();
                t
            },
            detail_cache: None,
            detail_ver: None,
            discover: {
                let mut d = ui_discover::Discover::default();
                d.query.text = std::env::var("PHALANX_DISCOVER_QUERY").unwrap_or_default();
                d
            },
            mod_rows: std::collections::HashMap::new(),
            mod_rows_error: std::collections::HashMap::new(),
            mod_rows_loading: std::collections::HashSet::new(),
            incoming_rows: Arc::new(Mutex::new(Vec::new())),
            icons: icons::IconCache::new(&cc.egui_ctx),
            bd: glass::Backdrop::new(&cc.egui_ctx),
            bd_accent: cfg_accent,
            logo: {
                let i = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("assets/icon.png é um PNG válido");
                let img = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
                let opts = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
                cc.egui_ctx.load_texture("logo", img, opts)
            },
            shot_requested: false,
            press_sent: false,
            flipped: false,
            release_sent: false,
        };
        app.shown.0 = app.page.clone(); // abrir o launcher não anima
        app
    }

    /// Instala (se preciso) e joga o modpack `slug`. Só uma tarefa por vez; ao fechar o jogo, o tempo
    /// jogado entra na biblioteca (`session_secs`).
    fn play(&mut self, ctx: &egui::Context, slug: &str) {
        self.play_with(ctx, slug, false, true);
    }

    /// `reinstall` refaz a instalação; `launch = false` só instala/repara, sem abrir o jogo.
    /// Devolve `false` se não começou (já há uma tarefa em andamento).
    fn play_with(&mut self, ctx: &egui::Context, slug: &str, reinstall: bool, launch: bool) -> bool {
        // com um mod sendo renomeado, o jogo ainda não pode abrir
        if matches!(*self.phase.lock().unwrap(), Phase::Working | Phase::Playing) || self.mods.pending() {
            return false;
        }
        save_config(&self.cfg);
        *launcher::PROGRESS.lock().unwrap() = Default::default();
        launcher::STOP_GAME.store(false, std::sync::atomic::Ordering::Relaxed);
        *self.phase.lock().unwrap() = Phase::Working;
        *self.active_slug.lock().unwrap() = Some(slug.to_string());
        let (cfg, phase, ctx) = (self.cfg.clone(), self.phase.clone(), ctx.clone());
        let ms_uuid = self.accounts.active().id.strip_prefix("ms-").map(str::to_string);
        let (slug, library) = (slug.to_string(), self.library.clone());
        std::thread::spawn(move || {
            // um pânico aqui deixaria a fase em "Trabalhando" para sempre (e o botão Jogar travado)
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
                let rt = tokio::runtime::Runtime::new()?;
                let l = rt.block_on(launcher::prepare(&launcher::PrepareOpts {
                    slug: &slug,
                    nick: &cfg.nick,
                    memory_gb: cfg.memory_gb,
                    java_override: &cfg.java_path,
                    mc_override: None,
                    reinstall,
                    ms_uuid: ms_uuid.as_deref(),
                }))?;
                if !launch {
                    return Ok(());
                }
                *phase.lock().unwrap() = Phase::Playing;
                ctx.request_repaint();
                let log = root().join("game.log");
                let started = Instant::now();
                discord::playing(MODPACKS.iter().find(|m| m.0 == slug).map_or("Minecraft", |m| m.1));
                let ran = launcher::run_game(&l, Some(&log));
                discord::idle();
                if let Some(secs) = session_secs(&ran, started.elapsed()) {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs());
                    let mut lib = library.lock().unwrap();
                    lib.record_play(&slug, now, secs);
                    let _ = lib.save(&library::library_path());
                }
                let status = ran?;
                // fechado à força pelo jogador não é erro
                if !status.success() && !launcher::STOP_GAME.load(std::sync::atomic::Ordering::Relaxed) {
                    bail!(game_exit_error(&status.to_string(), &log));
                }
                Ok(())
            }))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("erro interno ao preparar ou abrir o jogo")));
            *phase.lock().unwrap() = match result {
                Ok(()) => Phase::Idle,
                Err(e) => Phase::Error(format!("{e:#}")),
            };
            ctx.request_repaint();
        });
        true
    }

    /// Troca de página; sair da tela de detalhes limpa o estado dela (confirmações, erro, aba) para não
    /// vazar para o detalhe de outro modpack.
    pub(crate) fn go(&mut self, page: Page) {
        if matches!(self.page, Page::Detail(_)) {
            self.leave_detail();
        }
        if page == Page::Console {
            self.forget_log(ui_console::LOG_KEY);
        }
        self.page = page;
    }

    /// Barra lateral no estilo do launcher do Minecraft: a conta no topo (abre o Perfil), as páginas
    /// abaixo e os Ajustes no rodapé. A seleção é uma cápsula que desliza e se estica entre os itens.
    fn nav(&mut self, ui: &mut egui::Ui) {
        let bd = self.bd.clone();
        let accent = accent_of(&self.cfg);
        let ctx = ui.ctx().clone();
        let (area, w) = (ui.max_rect(), ui.available_width());
        let row = |top: f32, h: f32| egui::Rect::from_min_size(egui::pos2(area.left(), top), egui::vec2(w, h));

        let name = self.accounts.active().name.clone();
        let ms_active = self.accounts.active().kind == accounts::Kind::Microsoft;
        let account = row(area.top(), 56.0);
        let mut items = vec![(Page::Profile, "Perfil", account)];
        let mut y = account.bottom() + 18.0;
        items.push((Page::Library, if MULTIMODPACK { "Jogar" } else { "Stardust RP" }, row(y, 44.0)));
        if MULTIMODPACK {
            y += 50.0;
            items.push((Page::Discover, "Descobrir", row(y, 44.0)));
        }
        items.push((Page::Settings, "Ajustes", row(area.bottom() - 44.0, 44.0)));

        let resps: Vec<egui::Response> = items
            .iter()
            .enumerate()
            .map(|(i, (_, label, r))| ui.interact(*r, ui.scope_id().with(("nav", i)), egui::Sense::click()).on_hover_text(*label).on_hover_cursor(egui::CursorIcon::PointingHand))
            .collect();
        // a página de detalhes é filha da Biblioteca: o item dela continua selecionado
        let sel = items.iter().position(|(p, ..)| *p == self.page).unwrap_or(1);
        // cápsula de seleção: raio concêntrico com a folha (28) menos a margem (8) = 20
        let target = items[sel].2;
        // a frente da cápsula sai primeiro e a traseira corre atrás: cada borda anima em tempo próprio
        let (top, bot) = glass::slide_edges(&ctx, &bd, ui.scope_id().with("nav-sel"), area.top(), target.top(), target.bottom());
        let cap = egui::Rect::from_min_max(egui::pos2(target.left(), top), egui::pos2(target.right(), bot));
        ui.painter().add(egui::Shape::Vec(glass::pill(cap, 20.0, accent.gamma_multiply(0.55), 1.0)));

        for (i, (page, label, rect)) in items.iter().enumerate() {
            let rect = *rect;
            // reação ao ponteiro nos itens não selecionados
            let hov = ctx.animate_bool_with_time(resps[i].id.with("hov"), resps[i].hovered(), bd.t(0.15));
            if i != sel && hov > 0.0 {
                ui.painter().add(egui::Shape::Vec(glass::pill(rect, 20.0, Color32::from_white_alpha((26.0 * hov) as u8), 0.5 * hov)));
            }
            let p = ui.painter();
            let col = if i == sel { Color32::WHITE } else { Color32::from_white_alpha(210) };
            let c = egui::pos2(rect.left() + 24.0, rect.center().y);
            let text = |dy: f32, s: &str, size: f32, col: Color32| {
                p.with_clip_rect(rect.shrink2(egui::vec2(6.0, 0.0))).text(egui::pos2(rect.left() + 48.0, c.y + dy), egui::Align2::LEFT_CENTER, s, egui::FontId::proportional(size), col);
            };
            match page {
                Page::Profile => {
                    // avatar: círculo com a inicial da conta em uso
                    p.circle_filled(c, 16.0, if i == sel { Color32::from_white_alpha(70) } else { accent.gamma_multiply(0.8) });
                    p.circle_stroke(c, 16.0, Stroke::new(1.5, col));
                    p.text(c, egui::Align2::CENTER_CENTER, accounts::initial(&name).to_string(), egui::FontId::proportional(16.0), Color32::WHITE);
                    text(-8.0, &ui_library::ellipsize(&name, 13), 15.0, Color32::WHITE);
                    text(11.0, if ms_active { "Conta Microsoft" } else { "Conta offline" }, 12.0, Color32::from_white_alpha(180));
                }
                Page::Library | Page::Detail(_) | Page::Console => {
                    // o centro óptico de um triângulo fica um pouco à esquerda do centro da caixa
                    let pts = vec![c + egui::vec2(-6.0, -9.0), c + egui::vec2(-6.0, 9.0), c + egui::vec2(8.0, 0.0)];
                    p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
                }
                Page::Discover => {
                    // bússola: círculo com um losango apontando para cima à direita
                    p.circle_stroke(c, 11.0, Stroke::new(2.0, col));
                    let n = |a: f32, b: f32| c + egui::vec2(a, b);
                    p.add(egui::Shape::convex_polygon(vec![n(5.0, -5.0), n(1.5, 1.5), n(-1.5, -1.5)], col, Stroke::NONE));
                    p.add(egui::Shape::convex_polygon(vec![n(-5.0, 5.0), n(-1.5, -1.5), n(1.5, 1.5)], col.gamma_multiply(0.6), Stroke::NONE));
                }
                Page::Settings => {
                    glass::gear(p, c, col);
                }
            }
            if *page != Page::Profile {
                text(0.0, label, 15.0, col);
            }
            if resps[i].clicked() {
                self.go(page.clone());
            }
        }
    }

    fn page_content(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop) {
        // a tela inicial de um modpack só se ajusta à altura da janela, sem rolagem
        if !MULTIMODPACK && self.page == Page::Library {
            self.home_page(ui);
            return;
        }
        // o console ocupa a janela e rola só a lista
        if self.page == Page::Console {
            self.console_page(ui);
            return;
        }
        // os Ajustes desenham o próprio Voltar, na linha do título
        if !MULTIMODPACK && self.page != Page::Settings {
            if glass::button(ui, &bd, "‹ Voltar", egui::vec2(110.0, 34.0), 14.0, None, true).clicked() {
                self.go(Page::Library);
                return; // o resto deste quadro ainda desenharia a Biblioteca do multimodpack
            }
            ui.add_space(6.0);
        }
        // a página rola quando a janela é pequena (Configurações é mais alta que 460 px)
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.page.clone() {
            Page::Library => self.library_page(ui),
            Page::Detail(slug) => self.detail_page(ui, &slug),
            Page::Discover => self.discover_page(ui),
            Page::Profile => self.profile_page(ui),
            Page::Settings => self.settings_page(ui),
            Page::Console => {}
        });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        let bd = self.bd.clone();
        let accent = accent_of(&self.cfg);
        let mut back = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            if !MULTIMODPACK {
                back = glass::btn(ui, &bd, "‹ Voltar", egui::vec2(98.0, 44.0), egui::FontId::proportional(14.0), glass::CHROME, 41).clicked();
            }
            ui.label(RichText::new("Configurações").font(glass::font("semibold", 26.0)).color(Color32::WHITE));
        });
        if back {
            self.go(Page::Library);
            return;
        }
        ui.add_space(20.0 - ui.spacing().item_spacing.y);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            glass::side_tabs(ui, &bd, accent, 184.0, &["Jogo", "Aparência", "Sistema"], &mut self.settings_tab);
            ui.vertical(|ui| self.settings_content(ui, &bd, accent));
        });
    }

    fn settings_content(&mut self, ui: &mut egui::Ui, bd: &glass::Backdrop, accent: Color32) {
        let medium = |t: &str| RichText::new(t).font(glass::font("medium", 14.0)).color(Color32::WHITE);
        let note = |t: String| RichText::new(t).size(13.0).color(Color32::from_white_alpha(178));
        let field = egui::Frame::NONE
            .fill(Color32::from_black_alpha(90))
            .stroke(Stroke::new(1.0, Color32::from_white_alpha(61)))
            .corner_radius(14);
        let background = ui.painter().add(egui::Shape::Noop);
        let section = egui::Frame::NONE.inner_margin(egui::Margin::same(24)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            match self.settings_tab {
                0 => {
                    ui.horizontal(|ui| {
                        ui.label(medium("Memória (RAM) para o jogo"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{} GB", self.cfg.memory_gb)).font(glass::font("medium", 14.0)).color(Color32::from_white_alpha(191)));
                        });
                    });
                    let mut gb = self.cfg.memory_gb as f32;
                    if glass::slider(ui, &bd, accent, &mut gb, 1.0, 16.0, Some(1.0)).changed() {
                        self.cfg.memory_gb = gb.round() as u32;
                    }
                    ui.add_space(12.0);
                    ui.label(medium("Java"));
                    let mut custom = self.java_custom;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (value, text) in [(false, "Automático"), (true, "Personalizado")] {
                            let fill = if custom == value { accent } else { Color32::from_white_alpha(15) };
                            if glass::btn(ui, bd, text, egui::vec2(150.0, 44.0), egui::FontId::proportional(14.0), fill, 46).clicked() {
                                custom = value;
                            }
                        }
                    });
                    if custom != self.java_custom {
                        // o caminho digitado não se perde ao passar pelo automático (automático = vazio)
                        std::mem::swap(&mut self.cfg.java_path, &mut self.java_stash);
                        self.java_custom = custom;
                    }
                    if custom {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.cfg.java_path)
                                .hint_text("Caminho do executável do Java")
                                .frame(field.inner_margin(egui::Margin::symmetric(14, 0)))
                                .font(egui::FontId::proportional(14.0))
                                .align(egui::Align2::LEFT_CENTER)
                                .min_size(egui::vec2(0.0, 44.0))
                                .desired_width(f32::INFINITY),
                        );
                    } else {
                        ui.label(note("O launcher baixa o Java certo sozinho.".into()));
                    }
                }
                1 => {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.label(medium("Brilho do vidro"));
                    glass::slider(ui, &bd, accent, &mut self.cfg.transparency, 0.0, 1.0, None);
                    ui.add_space(14.0);
                    ui.label(medium("Distorção do vidro (refração nas bordas)"));
                    glass::slider(ui, &bd, accent, &mut self.cfg.distortion, 0.0, 1.0, None);
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.set_min_height(44.0);
                        ui.label(medium("Cor de destaque"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            field.corner_radius(12).inner_margin(egui::Margin::same(3)).show(ui, |ui| {
                                ui.spacing_mut().interact_size = egui::vec2(48.0, 28.0);
                                ui.color_edit_button_srgb(&mut self.cfg.accent);
                            });
                        });
                    });
                    ui.add_space(14.0);
                    glass::toggle(ui, bd, accent, &mut self.cfg.reduce_transparency, "Reduzir transparência (superfícies opacas)");
                    ui.add_space(14.0);
                    glass::toggle(ui, bd, accent, &mut self.cfg.reduce_motion, "Reduzir movimento (sem animações)");
                }
                _ => {
                    ui.label(medium("Renderizador do launcher (vale na próxima abertura)"));
                    let label = |r: &str| match r {
                        "vulkan" => "Vulkan",
                        "opengl" => "OpenGL",
                        _ => "Automático (Vulkan só com placa dedicada)",
                    };
                    ui.scope(|ui| {
                        ui.spacing_mut().interact_size.y = 44.0;
                        ui.spacing_mut().button_padding.x = 14.0;
                        let w = &mut ui.visuals_mut().widgets;
                        for s in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
                            s.weak_bg_fill = Color32::from_rgb(22, 24, 31);
                            s.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(61));
                            s.corner_radius = egui::CornerRadius::same(14);
                            s.expansion = 0.0;
                        }
                        egui::ComboBox::from_id_salt("renderer")
                            .selected_text(RichText::new(label(&self.cfg.renderer)).size(14.0))
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                for r in ["auto", "vulkan", "opengl"] {
                                    ui.selectable_value(&mut self.cfg.renderer, r.to_string(), label(r));
                                }
                            });
                    });
                    ui.label(note(format!("Em uso agora: {}", ACTIVE_GFX.lock().unwrap())));
                    ui.add_space(12.0);
                    let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
                    ui.painter().rect_filled(line, 0, Color32::from_white_alpha(31));
                    ui.add_space(12.0);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.label(RichText::new(format!("Phalanx {}", update::VERSION)).font(glass::font("semibold", 14.0)).color(Color32::WHITE));
                    let mut pre = self.cfg.prereleases.unwrap_or(false);
                    if glass::toggle(ui, bd, accent, &mut pre, "Receber pré-releases (vale na próxima abertura)").changed() {
                        self.cfg.prereleases = Some(pre);
                    }
                }
            }
        });
        ui.painter().set(background, egui::Shape::Vec(glass::panel(bd, section.response.rect, 28.0, 36, false)));

        // Salvar fica fora do cartão: vale para todas as abas
        ui.add_space(14.0 - ui.spacing().item_spacing.y);
        if glass::btn(ui, bd, "Salvar", egui::vec2(130.0, 44.0), glass::font("semibold", 15.0), accent, 77).clicked() {
            save_config(&self.cfg);
        }
    }
}

impl eframe::App for App {
    /// Gancho de teste: PHALANX_HOVER="x,y" move o ponteiro; com PHALANX_PRESS=1 também clica (sem soltar).
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        // PHALANX_CLICKS="x,y@t;x,y@t": clica em cada ponto a partir do tempo t (s); solta 0,12 s depois
        if let Ok(list) = std::env::var("PHALANX_CLICKS") {
            static STEP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let now = raw.time.unwrap_or(0.0);
            let step = STEP.load(std::sync::atomic::Ordering::Relaxed);
            let clicks: Vec<(egui::Pos2, f64)> = list
                .split(';')
                .filter_map(|c| {
                    let (xy, t) = c.split_once('@')?;
                    let (x, y) = xy.split_once(',')?;
                    Some((egui::pos2(x.trim().parse().ok()?, y.trim().parse().ok()?), t.trim().parse().ok()?))
                })
                .collect();
            if let Some(&(pos, t)) = clicks.get(step / 2) {
                let pressing = step % 2 == 0;
                let due = if pressing { t } else { t + 0.12 };
                if now >= due {
                    raw.events.push(egui::Event::PointerMoved(pos));
                    raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: pressing, modifiers: Default::default() });
                    STEP.store(step + 1, std::sync::atomic::Ordering::Relaxed);
                } else if step > 0 || now + 0.5 > t {
                    raw.events.push(egui::Event::PointerMoved(pos));
                }
            }
            return;
        }
        let Ok(v) = std::env::var("PHALANX_HOVER") else { return };
        let click = std::env::var("PHALANX_CLICK").is_ok();
        let Some((x, y)) = v.split_once(',').and_then(|(a, b)| Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?)))
        else {
            return;
        };
        let pos = egui::pos2(x, y);
        raw.events.push(egui::Event::PointerMoved(pos));
        let now = raw.time.unwrap_or(0.0);
        if click && self.press_sent && !self.release_sent && now > 1.6 {
            self.release_sent = true;
            raw.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            });
        }
        if (click || std::env::var("PHALANX_PRESS").is_ok()) && !self.press_sent && now > 1.5 {
            self.press_sent = true;
            raw.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            });
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // segundos desde o PRIMEIRO quadro (o relógio do egui já corre durante a inicialização,
        // e com uma abertura lenta a animação de entrada passaria sem ser vista)
        let open_id = ui.scope_id().with("opened-at");
        let clock = ui.input(|i| i.time); // lido antes: dentro de data_mut o egui trava (deadlock)
        let opened = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(open_id, || clock));
        // clicar ou trocar de página durante a abertura encerra a abertura na hora (senão o véu
        // cobriria e esconderia as animações da tela nova)
        let skip_id = open_id.with("skip");
        let interacted = ui.input(|i| i.pointer.any_pressed()) || self.shown.1 > opened + 0.05;
        let skipped = ctx.data_mut(|d| {
            let s = d.get_temp_mut_or_insert_with(skip_id, || false);
            *s |= interacted;
            *s
        });
        let since_open = if skipped { f32::MAX } else { (clock - opened) as f32 };

        // listas de mods que chegaram (ou falharam)
        for (slug, res) in std::mem::take(&mut *self.incoming_rows.lock().unwrap()) {
            self.mod_rows_loading.remove(&slug);
            match res {
                Ok(rows) => {
                    self.mod_rows.insert(slug, Arc::new(rows));
                }
                Err(e) => {
                    self.mod_rows_error.insert(slug, e);
                }
            }
        }
        self.poll_install(&ctx);
        self.poll_accounts(&ctx);
        self.poll_mods(&ctx);
        // gancho de teste: PHALANX_MENU=mods|perfil abre o menu logo depois de iniciar
        if let Ok(menu) = std::env::var("PHALANX_MENU") {
            if !self.menu_hook_sent {
                if ctx.input(|i| i.time) > 1.0 {
                    self.menu_hook_sent = true;
                    let id = if menu == "mods" { ui_mods::MENU } else { ui_profile::MENU };
                    egui::Popup::open_id(&ctx, egui::Id::unique(id));
                }
                ctx.request_repaint();
            }
        }
        let idle = matches!(*self.phase.lock().unwrap(), Phase::Idle | Phase::Error(_));
        update::poll(idle, &ctx);
        // resultado do painel "Adicionar" (a thread terminou)
        if let Some(r) = self.add_result.lock().unwrap().take() {
            self.add_busy = false;
            match r {
                Ok((slug, meta)) => {
                    self.metas.insert(slug, meta);
                    self.add_open = false;
                    self.add_text.clear();
                    self.add_error = None;
                }
                Err(e) => self.add_error = Some(e),
            }
        }
        // `instance.json` de cada modpack: relê a cada segundo (e logo no 1º quadro)
        let now_t = ctx.input(|i| i.time);
        if now_t - self.instances_checked > 1.0 {
            let slugs: Vec<String> = self.library.lock().unwrap().entries().iter().map(|e| e.slug.clone()).collect();
            self.instances = slugs.into_iter().map(|s| (s.clone(), instance::load(&s))).collect();
            self.instances_checked = now_t;
        }
        // gancho de teste: PHALANX_ADD_SUBMIT=1 envia o painel Adicionar (junto com PHALANX_ADD_TEXT)
        if std::env::var("PHALANX_ADD_SUBMIT").is_ok() && !self.add_hook_sent && now_t > 1.2 {
            self.add_hook_sent = true;
            self.submit_add(&ctx);
        }

        // metadados que chegaram do Modrinth
        for (slug, m) in std::mem::take(&mut *self.incoming_metas.lock().unwrap()) {
            self.metas.insert(slug, m);
        }
        if matches!(*self.phase.lock().unwrap(), Phase::Working | Phase::Playing) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        // gancho de teste: PHALANX_FLIP=1 troca de página logo antes da captura (pega a animação no meio)
        if std::env::var("PHALANX_FLIP").is_ok() && !self.flipped && ctx.input(|i| i.time) > 1.2 {
            self.flipped = true;
            self.page = Page::Settings;
        }
        // PHALANX_SHOT_AT=segundos: quando capturar (padrão 2.5)
        let shot_at: f64 = std::env::var("PHALANX_SHOT_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(2.5);
        if let Ok(path) = std::env::var("PHALANX_SCREENSHOT") {
            ctx.request_repaint();
            if ctx.input(|i| i.time) > shot_at && !self.shot_requested {
                self.shot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                    let _ = image::save_buffer(&path, img.as_raw(), img.width() as u32, img.height() as u32, image::ColorType::Rgba8);
                    std::process::exit(0);
                })));
            }
        }

        // fundo do vidro: refaz quando a cor de destaque muda e cobre a janela inteira
        if self.cfg.accent != self.bd_accent {
            self.bd_accent = self.cfg.accent;
            setup_style(&ctx, self.cfg.accent);
        }
        self.bd.win = ui.max_rect();
        self.bd.opacity = 1.5 - self.cfg.transparency.clamp(0.0, 1.0);
        self.bd.reduce_transparency = self.cfg.reduce_transparency;
        self.bd.reduce_motion = self.cfg.reduce_motion;
        self.bd.distortion = self.cfg.distortion.clamp(0.0, 1.0);
        self.bd.paint_background(ui.painter());
        if !MULTIMODPACK {
            let win = self.bd.win;
            match self.page {
                Page::Library => self.bd.paint_planet(ui.painter(), egui::pos2(win.right() - 180.0, win.top() + 160.0), true),
                Page::Settings => self.bd.paint_planet(ui.painter(), egui::pos2(win.right() - 50.0, win.top() + 10.0), false),
                _ => {}
            }
        }
        let bd = self.bd.clone();

        // atualizando: a tela ocupa a janela inteira até terminar
        if idle && ui_update::show(ui, &bd, accent_of(&self.cfg), &update::status()) {
            return;
        }

        // um modpack só: sem barra lateral (conta e Ajustes ficam na própria tela inicial)
        if MULTIMODPACK {
            // Camada funcional: a barra lateral é a única folha de Liquid Glass (flutua sobre o conteúdo).
            egui::Panel::left("nav")
                .exact_size(200.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::same(10)))
                .show(ui, |ui| {
                    let g = glass::Glass { shadow: true, ..Default::default() };
                    ui.painter().add(egui::Shape::Vec(glass::glass_shapes(&bd, ui.max_rect(), 28.0, g)));
                    egui::Frame::NONE.inner_margin(egui::Margin::same(8)).show(ui, |ui| self.nav(ui));
                });
        }

        if MULTIMODPACK {
            // Camada de conteúdo: o painel de nick/notícias é informação, então usa material padrão.
            egui::Panel::right("side")
                .exact_size(250.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::same(10)))
                .show(ui, |ui| {
                    ui.painter().add(egui::Shape::Vec(glass::material_shapes(&bd, ui.max_rect(), 28.0)));
                    egui::Frame::NONE.inner_margin(egui::Margin::same(16)).show(ui, |ui| {
                        if matches!(self.page, Page::Discover) {
                            let ctx = ui.ctx().clone();
                            self.discover_filters(ui, &bd, &ctx);
                            return;
                        }
                        ui.label(RichText::new("Jogando como").weak());
                        ui.add_space(6.0);
                        // a conta em uso; clicar abre o Perfil (onde se troca/adiciona conta)
                        let name = self.accounts.active().name.clone();
                        let w = ui.available_width();
                        if ui
                            .add_sized([w, 38.0], egui::Button::new(RichText::new(format!("{name}   ›")).size(15.0)))
                            .on_hover_text("Trocar de conta")
                            .clicked()
                        {
                            self.go(Page::Profile);
                        }
                        ui.add_space(22.0);
                        ui.label(RichText::new("Notícias").weak());
                        ui.add_space(6.0);
                        ui.weak("Nada por aqui ainda.");
                    });
                });
        }

        // as abas de Ajustes, na 1ª vez, travam o quadro (fontes e layout novos) e o relógio "gasta" a animação
        // da cápsula; desenhar todas uma vez, invisíveis e sob o véu da abertura, tira o travamento do uso
        if !self.settings_warm && !MULTIMODPACK {
            self.settings_warm = true;
            let (accent, tab) = (accent_of(&self.cfg), self.settings_tab);
            let mut ghost = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).invisible());
            for t in 0..3 {
                self.settings_tab = t;
                ghost.push_id(("warm", t), |ui| self.settings_content(ui, &bd, accent));
            }
            self.settings_tab = tab;
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::same(20)))
            .show(ui, |ui| {
                // transição entre telas: a nova aparece subindo de leve
                let now = ui.input(|i| i.time);
                if self.shown.0 != self.page {
                    self.shown = (self.page.clone(), now);
                }
                // o 1º quadro de uma tela nova pode travar (fontes, layout); se o relógio pulou, a animação
                // não pode "gastar" o pulo — senão a transição acaba antes de ser vista
                let last_id = ui.scope_id().with("last-frame-time");
                let last = ui.ctx().data_mut(|d| d.get_temp::<f64>(last_id));
                ui.ctx().data_mut(|d| d.insert_temp(last_id, now));
                if let Some(gap) = last.map(|l| now - l).filter(|g| *g > 0.05) {
                    // só depois do quadro que trocou a página (nele o intervalo é a ociosidade, não um travamento)
                    if self.shown.1 < now && now - self.shown.1 < 1.0 {
                        self.shown.1 += gap - 0.05;
                    }
                }
                let dur = bd.t(0.22) as f64;
                let t = if dur > 0.0 { ((now - self.shown.1) / dur).clamp(0.0, 1.0) as f32 } else { 1.0 };
                if t < 1.0 {
                    ui.ctx().request_repaint();
                }
                let ease = 1.0 - (1.0 - t).powi(3);
                let area = ui.max_rect().translate(egui::vec2(0.0, 16.0 * (1.0 - ease)));
                ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                    ui.multiply_opacity(ease);
                    self.page_content(ui, &bd);
                });
                // troca de menu: o mesmo brilho da abertura revela só a área de conteúdo
                // (durante a abertura, ela já cobre a janela toda)
                let since = (now - self.shown.1) as f32;
                if since_open > bd.t(0.7) + bd.t(0.55) {
                    if let Some(p) = glass::reveal_progress(since, bd.t(0.3)) {
                        let full = ui.max_rect().expand(20.0); // inclui a margem do painel
                        let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("page-reveal"));
                        ui.ctx().layer_painter(layer).with_clip_rect(full).extend(glass::reveal(full, p));
                        ui.ctx().request_repaint();
                    }
                }
            });

        // abertura: a interface nasce sob um véu que respira (carregando) e depois um
        // brilho dourado varre a janela e acende o conteúdo (revela)
        let (load, dur) = (bd.t(0.7), bd.t(0.55));
        let full = ui.ctx().content_rect();
        let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("reveal"));
        if since_open < load {
            let phase = since_open / load.max(0.01); // uma respiração durante a carga
            ui.ctx().layer_painter(layer).extend(glass::loading(full, phase));
            ui.ctx().request_repaint();
        } else if let Some(p) = glass::reveal_progress(since_open - load, dur) {
            ui.ctx().layer_painter(layer).extend(glass::reveal(full, p));
            ui.ctx().request_repaint();
        }
    }
}

// ---------- terminal ----------

async fn cli(mut args: Vec<String>) -> Result<()> {
    let dry = args.iter().any(|a| a == "--dry");
    args.retain(|a| a != "--dry");
    let mut mc: Option<String> = None;
    if let Some(i) = args.iter().position(|a| a == "--mc") {
        mc = Some(args.get(i + 1).context("--mc precisa de um valor")?.clone());
        args.drain(i..=i + 1);
    }
    let slug = args.first().context("slug ausente")?.clone();
    let nick = args.get(1).cloned().unwrap_or_else(|| "Player".into());
    let cfg = load_config();
    let l = launcher::prepare(&launcher::PrepareOpts {
        slug: &slug,
        nick: &nick,
        memory_gb: cfg.memory_gb,
        java_override: &cfg.java_path,
        mc_override: mc.as_deref(),
        reinstall: false,
        ms_uuid: None,
    })
    .await?;
    if dry {
        println!("\n{} \\", l.java);
        for a in &l.args {
            println!("  {a:?} \\");
        }
        return Ok(());
    }
    println!("  abrindo o jogo...\n");
    let status = launcher::run_game(&l, None)?;
    println!("\njogo encerrou: {status}");
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        // o modo terminal volta a escrever no terminal de onde foi chamado
        #[cfg(windows)]
        {
            unsafe extern "system" {
                fn AttachConsole(process_id: u32) -> i32;
            }
            // SAFETY: função do kernel32 sem ponteiros; falhar (não há terminal) não tem efeito
            unsafe { AttachConsole(u32::MAX) };
        }
        return tokio::runtime::Runtime::new()?.block_on(cli(args));
    }
    // PHALANX_RENDERER (auto|vulkan|opengl) tem prioridade sobre o config.json, para testes
    let pref = std::env::var("PHALANX_RENDERER").unwrap_or_else(|_| load_config().renderer);
    let (gfx, why) = choose_gfx(&pref);
    std::thread::spawn(discord::idle);
    eprintln!("Renderizador: {why}");
    *ACTIVE_GFX.lock().unwrap() = why;
    match run_window(gfx) {
        Ok(()) => Ok(()),
        // Vulkan não abriu (driver ruim, etc.): tenta de novo com OpenGL
        Err(e) if gfx == Gfx::Vulkan => {
            eprintln!("Vulkan falhou ({e}); tentando OpenGL");
            *ACTIVE_GFX.lock().unwrap() = "OpenGL (Vulkan falhou ao abrir)".into();
            run_window(Gfx::OpenGl).map_err(|e| anyhow::anyhow!("falha ao abrir a janela: {e}"))
        }
        Err(e) => Err(anyhow::anyhow!("falha ao abrir a janela: {e}")),
    }
}

// ---------- renderizador do launcher (Vulkan / OpenGL) ----------

#[derive(Clone, Copy, PartialEq)]
enum Gfx {
    Vulkan,
    OpenGl,
}

/// Descrição do renderizador em uso, mostrada nas Configurações.
static ACTIVE_GFX: Mutex<String> = Mutex::new(String::new());

/// Nome da primeira placa de vídeo dedicada com Vulkan; `None` se só houver vídeo integrado ou software.
/// Em vídeo integrado o driver Vulkan pode derrubar o launcher sem devolver erro, e a queda para o OpenGL não acontece.
fn probe_vulkan() -> Option<String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let rt = tokio::runtime::Builder::new_current_thread().build().ok()?;
    let adapters = rt.block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
    dedicated_gpu(adapters.iter().map(|a| a.get_info()).map(|i| (i.device_type, i.name)))
}

fn dedicated_gpu(mut gpus: impl Iterator<Item = (wgpu::DeviceType, String)>) -> Option<String> {
    gpus.find(|(kind, _)| *kind == wgpu::DeviceType::DiscreteGpu).map(|(_, name)| name)
}

fn choose_gfx(pref: &str) -> (Gfx, String) {
    match pref {
        "opengl" => (Gfx::OpenGl, "OpenGL (escolhido)".into()),
        "vulkan" => (Gfx::Vulkan, "Vulkan (escolhido)".into()),
        _ => match probe_vulkan() {
            Some(gpu) => (Gfx::Vulkan, format!("Vulkan em {gpu} (automático)")),
            None => (Gfx::OpenGl, "OpenGL (automático: sem placa de vídeo dedicada)".into()),
        },
    }
}

/// Gancho de teste: PHALANX_SIZE=LxA define o tamanho da janela (para testar redimensionamento).
fn test_size() -> Option<[f32; 2]> {
    let v = std::env::var("PHALANX_SIZE").ok()?;
    let (w, h) = v.split_once('x')?;
    Some([w.parse().ok()?, h.parse().ok()?])
}

fn run_window(gfx: Gfx) -> eframe::Result<()> {
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(test_size().unwrap_or([940.0, 600.0]))
            .with_min_inner_size([760.0, 460.0])
            // no Wayland o ícone vem do .desktop com o mesmo nome do app_id
            .with_app_id("io.github.TeamStardustBR.Phalanx")
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("assets/icon.png é um PNG válido")),
        ..Default::default()
    };
    match gfx {
        Gfx::OpenGl => options.renderer = eframe::Renderer::Glow,
        Gfx::Vulkan => {
            options.renderer = eframe::Renderer::Wgpu;
            if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
                setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
            }
        }
    }
    eframe::run_native("Phalanx", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_uses_vulkan_only_with_a_dedicated_gpu() {
        use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu};
        let gpus = |l: &[_]| dedicated_gpu(l.iter().map(|&k| (k, format!("{k:?}"))));
        assert_eq!(gpus(&[IntegratedGpu, Cpu]), None);
        assert_eq!(gpus(&[IntegratedGpu, DiscreteGpu]).as_deref(), Some("DiscreteGpu"));
    }

    #[cfg(unix)]
    #[test]
    fn session_secs_counts_only_if_the_game_started() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::ExitStatus;
        use std::time::Duration;
        assert_eq!(session_secs(&Err(anyhow::anyhow!("não abriu")), Duration::from_secs(50)), None);
        assert_eq!(session_secs(&Ok(ExitStatus::from_raw(0)), Duration::from_secs(50)), Some(50));
        // abriu e fechou com erro: conta (decisão 7 do plano)
        assert_eq!(session_secs(&Ok(ExitStatus::from_raw(1 << 8)), Duration::from_secs(50)), Some(50));
        assert_eq!(session_secs(&Ok(ExitStatus::from_raw(0)), Duration::from_millis(400)), Some(0));
    }

    #[test]
    fn game_exit_error_names_the_real_log() {
        let msg = game_exit_error("exit status: 1", Path::new("/d/Phalanx/game.log"));
        assert!(msg.contains("/d/Phalanx/game.log"), "{msg}");
        assert!(!msg.contains("run/game.log"), "{msg}");
    }
}
