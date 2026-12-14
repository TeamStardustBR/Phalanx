//! Procura uma versão nova nas releases do GitHub, baixa (conferindo o SHA-256) e instala.
use anyhow::{Context, Result, bail};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
};

/// Versão vinda da tag da release (o workflow define `PHALANX_VERSION`). `None` = compilado à mão.
const RELEASE: Option<&str> = option_env!("PHALANX_VERSION");
/// Versão para mostrar.
pub const VERSION: &str = match RELEASE {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

const API: &str = "https://api.github.com/repos/TeamStardustBR/Phalanx/releases?per_page=20";
/// Todo arquivo baixado precisa começar assim.
const DOWNLOADS: &str = "https://github.com/TeamStardustBR/Phalanx/releases/download/";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Windows,
    Mac,
    Deb,
    Rpm,
    Pacman,
    Flatpak,
}

impl Kind {
    fn asset(self, v: &Version) -> String {
        let end = match self {
            Kind::Windows => "windows-x86_64.zip",
            Kind::Mac => "macos-arm64.zip",
            Kind::Deb => "linux-x86_64.deb",
            Kind::Rpm => "linux-x86_64.rpm",
            Kind::Pacman => "linux-x86_64.pkg.tar.zst",
            Kind::Flatpak => "linux-x86_64.flatpak",
        };
        format!("phalanx-v{v}-{end}")
    }
}

#[derive(Clone, Default)]
pub enum Status {
    #[default]
    Idle,
    Downloading(String),
    /// baixado e conferido; falta instalar
    Ready(String, PathBuf),
    Installing(String),
    /// instalado; falta reabrir
    Restart(String),
    /// o jogador precisa terminar (Flatpak, compilação própria)
    Manual(String),
    Failed(String),
}

impl Status {
    pub fn message(&self) -> Option<String> {
        Some(match self {
            Status::Idle => return None,
            Status::Downloading(v) => format!("Baixando a atualização {v}…"),
            Status::Ready(v, _) => format!("Atualização {v} pronta: instala quando o jogo estiver fechado."),
            Status::Installing(v) => format!("Instalando a atualização {v}…"),
            Status::Restart(v) => format!("Atualização {v} instalada: o launcher vai reabrir."),
            Status::Manual(m) => m.clone(),
            Status::Failed(e) => format!("Não consegui atualizar: {e}"),
        })
    }
}

static STATUS: Mutex<Status> = Mutex::new(Status::Idle);

pub fn status() -> Status {
    STATUS.lock().unwrap().clone()
}

fn set(s: Status, ctx: &eframe::egui::Context) {
    *STATUS.lock().unwrap() = s;
    ctx.request_repaint();
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// A release mais nova que `current`, respeitando a escolha sobre pré-releases.
fn newest<'a>(releases: &'a [Release], current: &Version, prereleases: bool) -> Option<(Version, &'a Release)> {
    releases
        .iter()
        .filter(|r| !r.draft && (prereleases || !r.prerelease))
        .filter_map(|r| Some((Version::parse(r.tag_name.strip_prefix('v')?).ok()?, r)))
        .filter(|(v, _)| v > current && (prereleases || v.pre.is_empty()))
        .max_by(|a, b| a.0.cmp(&b.0))
}

fn asset_url<'a>(release: &'a Release, name: &str) -> Result<&'a str> {
    let url = &release.assets.iter().find(|a| a.name == name).with_context(|| format!("a release não tem {name}"))?.browser_download_url;
    if !url.starts_with(DOWNLOADS) || url.contains("..") {
        bail!("endereço de download inesperado: {url}");
    }
    Ok(url)
}

/// Confere `data` contra a linha de `name` no arquivo SHA256SUMS.
fn verify(sums: &str, name: &str, data: &[u8]) -> Result<()> {
    let want = sums
        .lines()
        .filter_map(|l| l.split_once(char::is_whitespace))
        .find(|(_, n)| n.trim().trim_start_matches('*') == name)
        .with_context(|| format!("SHA256SUMS não lista {name}"))?
        .0;
    if !hex::encode(Sha256::digest(data)).eq_ignore_ascii_case(want) {
        bail!("o arquivo baixado não confere com o SHA256SUMS");
    }
    Ok(())
}

/// Pasta `Phalanx.app` que contém o executável, se houver.
fn mac_bundle(exe: &Path) -> Option<&Path> {
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension()? == "app").then_some(app)
}

/// Como este launcher foi instalado; `None` = não dá para saber.
fn detect() -> Option<Kind> {
    if cfg!(windows) {
        return Some(Kind::Windows);
    }
    let exe = std::env::current_exe().ok()?;
    if cfg!(target_os = "macos") {
        return mac_bundle(&exe).map(|_| Kind::Mac);
    }
    if Path::new("/.flatpak-info").exists() {
        return Some(Kind::Flatpak);
    }
    if exe != Path::new("/usr/bin/phalanx-launcher") {
        return None;
    }
    [("dpkg", "-S", Kind::Deb), ("rpm", "-qf", Kind::Rpm), ("pacman", "-Qo", Kind::Pacman)]
        .into_iter()
        .find(|(cmd, arg, _)| Command::new(cmd).arg(arg).arg(&exe).output().is_ok_and(|o| o.status.success()))
        .map(|(_, _, kind)| kind)
}

/// Procura e baixa em segundo plano. Compilação sem versão de release não se atualiza.
pub fn start(prereleases: bool, ctx: eframe::egui::Context) {
    let Some(current) = RELEASE.and_then(|v| Version::parse(v).ok()) else {
        return;
    };
    std::thread::spawn(move || {
        cleanup();
        let result = tokio::runtime::Runtime::new()
            .map_err(anyhow::Error::from)
            .and_then(|rt| rt.block_on(download(&current, prereleases, &ctx)));
        match result {
            Ok(Some(s)) => set(s, &ctx),
            Ok(None) => set(Status::Idle, &ctx),
            Err(e) => set(Status::Failed(format!("{e:#}")), &ctx),
        }
    });
}

async fn download(current: &Version, prereleases: bool, ctx: &eframe::egui::Context) -> Result<Option<Status>> {
    let client = crate::launcher::http_client()?;
    // falha só na consulta (sem internet, limite do GitHub) não merece aviso a cada abertura
    let Ok(response) = client.get(API).send().await.and_then(|r| r.error_for_status()) else {
        return Ok(None);
    };
    let releases: Vec<Release> = response.json().await?;
    let Some((version, release)) = newest(&releases, current, prereleases) else {
        return Ok(None);
    };
    let v = version.to_string();
    let Some(kind) = detect() else {
        return Ok(Some(Status::Manual(format!("Versão {v} disponível em github.com/TeamStardustBR/Phalanx/releases"))));
    };
    set(Status::Downloading(v.clone()), ctx);
    let name = kind.asset(&version);
    let get = |url: String| async { client.get(url).send().await?.error_for_status()?.bytes().await };
    let sums = get(asset_url(release, "SHA256SUMS")?.to_string()).await?;
    let data = get(asset_url(release, &name)?.to_string()).await?;
    verify(std::str::from_utf8(&sums)?, &name, &data)?;

    let dir = crate::paths::data_dir().join("cache").join("update");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(&name);
    std::fs::write(&file, &data)?;
    Ok(Some(match kind {
        Kind::Flatpak => Status::Manual(format!(
            "Versão {v} baixada. Para instalar, rode no terminal: flatpak install --user --reinstall \"{}\"",
            file.display()
        )),
        _ => Status::Ready(v, file),
    }))
}

/// Chamado pela interface a cada quadro. Só instala e reabre com o launcher ocioso.
pub fn poll(idle: bool, ctx: &eframe::egui::Context) {
    if !idle {
        return;
    }
    match status() {
        Status::Ready(v, file) => {
            set(Status::Installing(v.clone()), ctx);
            let ctx = ctx.clone();
            std::thread::spawn(move || match install(&file) {
                Ok(()) => set(Status::Restart(v), &ctx),
                Err(e) => set(Status::Failed(format!("{e:#}")), &ctx),
            });
        }
        Status::Restart(_) => {
            // sai deste estado antes: outro quadro não pode abrir um segundo launcher
            set(Status::Idle, ctx);
            match relaunch() {
                Ok(()) => ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close),
                Err(e) => set(Status::Failed(format!("instalada, mas não reabriu ({e}); feche e abra de novo")), ctx),
            }
        }
        _ => {}
    }
}

/// Caminho do executável guardado antes da troca (depois dela o sistema já não sabe o nome certo).
static INSTALLED: Mutex<Option<PathBuf>> = Mutex::new(None);

fn install(file: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    match detect().context("instalação desconhecida")? {
        Kind::Windows => {
            swap_exe(file, &exe)?;
            *INSTALLED.lock().unwrap() = Some(exe);
        }
        Kind::Mac => {
            let app = mac_bundle(&exe).context("app não encontrado")?;
            swap_app(file, app)?;
            *INSTALLED.lock().unwrap() = Some(app.to_path_buf());
        }
        kind @ (Kind::Deb | Kind::Rpm | Kind::Pacman) => {
            let args: &[&str] = match kind {
                Kind::Deb => &["apt-get", "install", "-y"],
                Kind::Rpm => &["dnf", "install", "-y"],
                _ => &["pacman", "-U", "--noconfirm"],
            };
            let status = Command::new("pkexec").args(args).arg(file).status().context("não consegui abrir o pkexec")?;
            if !status.success() {
                bail!("a instalação foi cancelada ou falhou ({status})");
            }
            *INSTALLED.lock().unwrap() = Some(exe);
        }
        Kind::Flatpak => bail!("o Flatpak é atualizado pelo terminal"),
    }
    Ok(())
}

fn relaunch() -> Result<()> {
    let path = INSTALLED.lock().unwrap().clone().context("nada instalado")?;
    if cfg!(target_os = "macos") {
        Command::new("open").arg("-n").arg(path).spawn()?;
    } else {
        Command::new(path).spawn()?;
    }
    Ok(())
}

/// Windows deixa renomear (não apagar) o programa aberto: o atual vira `.old` e o novo toma o lugar.
fn swap_exe(zip: &Path, exe: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip)?)?;
    let name = archive
        .file_names()
        .filter_map(|n| n.ok())
        .find(|n| n.ends_with("/phalanx-launcher.exe"))
        .context("o .zip não tem o phalanx-launcher.exe")?
        .to_string();
    let mut bytes = Vec::new();
    archive.by_name(&name)?.read_to_end(&mut bytes)?;
    let (new, old) = (exe.with_extension("new"), exe.with_extension("old"));
    std::fs::write(&new, bytes).context("sem permissão para escrever na pasta do launcher")?;
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old)?;
    if let Err(e) = std::fs::rename(&new, exe) {
        std::fs::rename(&old, exe)?;
        return Err(e.into());
    }
    Ok(())
}

/// Extrai ao lado do app (mesmo disco) e troca as pastas; se falhar, o app antigo volta.
fn swap_app(zip: &Path, app: &Path) -> Result<()> {
    let parent = app.parent().context("app sem pasta")?;
    let (tmp, old) = (parent.join(".phalanx-update"), parent.join(".phalanx-old"));
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_dir_all(&old);
    std::fs::create_dir_all(&tmp).context("sem permissão para escrever na pasta do app")?;
    // ditto preserva a assinatura e as permissões do app
    if !Command::new("ditto").args(["-x", "-k"]).arg(zip).arg(&tmp).status()?.success() {
        bail!("não consegui extrair a atualização");
    }
    std::fs::rename(app, &old)?;
    if let Err(e) = std::fs::rename(tmp.join("Phalanx.app"), app) {
        std::fs::rename(&old, app)?;
        return Err(e.into());
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

/// Sobras da atualização anterior.
fn cleanup() {
    let _ = std::fs::remove_dir_all(crate::paths::data_dir().join("cache").join("update"));
    let Ok(exe) = std::env::current_exe() else { return };
    if cfg!(windows) {
        let _ = std::fs::remove_file(exe.with_extension("old"));
    } else if let Some(parent) = mac_bundle(&exe).and_then(Path::parent) {
        let _ = std::fs::remove_dir_all(parent.join(".phalanx-old"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, prerelease: bool) -> Release {
        Release { tag_name: tag.into(), draft: false, prerelease, assets: vec![] }
    }

    #[test]
    fn newest_respects_the_prerelease_choice() {
        let list = [release("v0.1.0", false), release("v0.2.0", false), release("v0.3.0-beta.2", true), release("lixo", false)];
        let now = Version::parse("0.1.0").unwrap();
        let pick = |pre| newest(&list, &now, pre).map(|(v, _)| v.to_string());
        assert_eq!(pick(false).as_deref(), Some("0.2.0"));
        assert_eq!(pick(true).as_deref(), Some("0.3.0-beta.2"));
        assert!(newest(&list, &Version::parse("0.3.0").unwrap(), true).is_none(), "nunca volta de versão");
    }

    #[test]
    fn verify_rejects_wrong_or_missing_checksum() {
        let sums = format!("{}  a.zip\n", hex::encode(Sha256::digest(b"ok")));
        assert!(verify(&sums, "a.zip", b"ok").is_ok());
        assert!(verify(&sums, "a.zip", b"outro").is_err());
        assert!(verify(&sums, "b.zip", b"ok").is_err());
    }

    #[test]
    fn downloads_only_from_this_repository() {
        let mut r = release("v1.0.0", false);
        r.assets = vec![
            Asset { name: "bom".into(), browser_download_url: format!("{DOWNLOADS}v1.0.0/bom") },
            Asset { name: "ruim".into(), browser_download_url: "https://exemplo.com/ruim".into() },
        ];
        assert!(asset_url(&r, "bom").is_ok());
        assert!(asset_url(&r, "ruim").is_err());
        assert!(asset_url(&r, "nada").is_err());
    }

    #[test]
    fn windows_swap_keeps_the_old_exe_aside() {
        let t = tempfile::tempdir().unwrap();
        let zip_path = t.path().join("p.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        w.start_file("phalanx/phalanx-launcher.exe", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut w, b"novo").unwrap();
        w.finish().unwrap();
        let exe = t.path().join("phalanx-launcher.exe");
        std::fs::write(&exe, b"velho").unwrap();
        swap_exe(&zip_path, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"novo");
        assert_eq!(std::fs::read(exe.with_extension("old")).unwrap(), b"velho");
    }
}
