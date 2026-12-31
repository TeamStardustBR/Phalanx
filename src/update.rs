//! Procura uma versão nova nas releases do GitHub, baixa (conferindo o SHA-256) e instala.
use anyhow::{Context, Result, bail};
use semver::Version;
use sha2::{Digest, Sha256};
use std::{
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

/// Feed das releases, e não a API: sem login ela aceita só 60 consultas por hora por IP.
const FEED: &str = "https://github.com/TeamStardustBR/Phalanx/releases.atom";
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
            Kind::Windows => "windows-x86_64-setup.exe",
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
    Checking,
    /// versão, bytes baixados, total (0 = o servidor não informou)
    Downloading(String, u64, u64),
    /// baixado e conferido (com o sha256 que bateu); falta instalar
    Ready(String, PathBuf, String),
    /// baixado com o launcher já em uso: espera o clique no ícone
    Available(String, PathBuf, String),
    Installing(String),
    /// instalado; falta reabrir
    Restart(String),
    /// o jogador precisa terminar (Flatpak, compilação própria)
    Manual(String),
    Failed(String),
    /// resultado sem novidade: não aparece em lugar nenhum
    Checked(String),
}

impl Status {
    pub fn message(&self) -> Option<String> {
        Some(match self {
            Status::Idle => return None,
            Status::Checking => "Procurando atualizações…".into(),
            Status::Downloading(v, ..) => format!("Baixando a atualização {v}…"),
            Status::Ready(v, ..) => format!("Atualização {v} pronta: instala quando o jogo estiver fechado."),
            Status::Available(v, ..) => format!("Atualização {v} pronta: clique no ícone ao lado do GitHub."),
            Status::Installing(v) => format!("Instalando a atualização {v}…"),
            Status::Restart(v) => format!("Atualização {v}: o launcher vai fechar e reabrir."),
            Status::Manual(m) | Status::Checked(m) => m.clone(),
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

/// A versão mais nova que `current` no feed, respeitando a escolha sobre pré-releases.
/// Pré-release é a versão com sufixo (`-beta.1`): o workflow garante isso.
fn newest(feed: &str, current: &Version, prereleases: bool) -> Option<Version> {
    feed.split("/releases/tag/v")
        .skip(1)
        .filter_map(|rest| Version::parse(rest.split('"').next()?).ok())
        .filter(|v| v > current && (prereleases || v.pre.is_empty()))
        .max()
}

/// Confere `data` contra a linha de `name` no arquivo SHA256SUMS.
fn verify(sums: &str, name: &str, data: &[u8]) -> Result<String> {
    let want = sums
        .lines()
        .filter_map(|l| l.split_once(char::is_whitespace))
        .find(|(_, n)| n.trim().trim_start_matches('*') == name)
        .with_context(|| format!("SHA256SUMS não lista {name}"))?
        .0;
    let got = hex::encode(Sha256::digest(data));
    if !got.eq_ignore_ascii_case(want) {
        bail!("o arquivo baixado não confere com o SHA256SUMS");
    }
    Ok(got)
}

/// Pasta `Phalanx.app` que contém o executável, se houver.
fn mac_bundle(exe: &Path) -> Option<&Path> {
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension()? == "app").then_some(app)
}

/// Como este launcher foi instalado; `None` = não dá para saber.
fn detect() -> Option<Kind> {
    let exe = std::env::current_exe().ok()?;
    if cfg!(windows) {
        // o desinstalador ao lado do .exe marca uma cópia posta pelo instalador
        return exe.with_file_name("unins000.exe").exists().then_some(Kind::Windows);
    }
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

/// Escolha inicial sobre pré-releases: ligada para quem baixou uma. `None` = compilado à mão, não decide.
pub fn installed_is_prerelease() -> Option<bool> {
    RELEASE.map(|v| v.contains('-'))
}

/// Gancho de teste: PHALANX_UPDATE=verificando|baixando|instalando|pronta mostra o estado sem baixar nada.
pub fn test_hook(ctx: &eframe::egui::Context) {
    match std::env::var("PHALANX_UPDATE").as_deref() {
        Ok("verificando") => set(Status::Checking, ctx),
        Ok("baixando") => set(Status::Downloading("1.2.0".into(), 7_759_462, 13_421_773), ctx),
        Ok("pronta") => set(Status::Available("1.2.0".into(), PathBuf::new(), String::new()), ctx),
        Ok("instalando") => set(Status::Installing("1.2.0".into()), ctx),
        _ => {}
    }
}

/// Procura e baixa em segundo plano. Compilação sem versão de release não se atualiza.
pub fn start(prereleases: bool, ctx: eframe::egui::Context) {
    let Some(current) = RELEASE.and_then(|v| Version::parse(v).ok()) else {
        return;
    };
    // antes da thread: o primeiro quadro já mostra a tela de atualização
    set(Status::Checking, &ctx);
    std::thread::spawn(move || {
        cleanup();
        let rt = match tokio::runtime::Runtime::new() {
            Ok(rt) => rt,
            Err(e) => return set(Status::Failed(e.to_string()), &ctx),
        };
        match rt.block_on(download(&current, prereleases, false, &ctx)) {
            Ok(Some(s)) => set(s, &ctx),
            Ok(None) => set(Status::Checked("Você está na versão mais nova.".into()), &ctx),
            Err(e) => set(Status::Failed(format!("{e:#}")), &ctx),
        }
        // com o launcher aberto, procura de novo sem atrapalhar: nada de tela, só o ícone no fim
        loop {
            std::thread::sleep(RECHECK);
            if !matches!(status(), Status::Idle | Status::Checked(_) | Status::Failed(_)) {
                continue;
            }
            match rt.block_on(download(&current, prereleases, true, &ctx)) {
                Ok(Some(Status::Ready(v, file, sha256))) => set(Status::Available(v, file, sha256), &ctx),
                Ok(Some(s @ Status::Manual(_))) => set(s, &ctx),
                // sem novidade ou falhou: tenta de novo na próxima volta
                _ => {}
            }
        }
    });
}

const RECHECK: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// Clique no ícone: a atualização já baixada segue para a instalação.
pub fn apply(ctx: &eframe::egui::Context) {
    if let Status::Available(v, file, sha256) = status() {
        set(Status::Ready(v, file, sha256), ctx);
    }
}

async fn download(current: &Version, prereleases: bool, quiet: bool, ctx: &eframe::egui::Context) -> Result<Option<Status>> {
    let client = crate::launcher::http_client()?;
    // falha só na consulta (sem internet) não é problema do jogador: não mostra nada
    let feed = async { client.get(FEED).timeout(std::time::Duration::from_secs(10)).send().await?.error_for_status()?.text().await }.await;
    let feed = match feed {
        Ok(f) => f,
        Err(e) => return Ok(Some(Status::Checked(format!("Não consegui procurar atualizações: {e}")))),
    };
    let Some(version) = newest(&feed, current, prereleases) else {
        return Ok(None);
    };
    let v = version.to_string();
    let Some(kind) = detect() else {
        return Ok(Some(Status::Manual(format!("Versão {v} disponível em github.com/TeamStardustBR/Phalanx/releases"))));
    };
    // em segundo plano o estado não muda: "baixando" abriria a tela por cima do launcher
    if !quiet {
        set(Status::Downloading(v.clone(), 0, 0), ctx);
    }
    let name = kind.asset(&version);
    let get = |url: String| async { client.get(url).send().await?.error_for_status()?.bytes().await };
    let base = format!("{DOWNLOADS}v{version}");
    let sums = get(format!("{base}/SHA256SUMS")).await?;
    let mut response = client.get(format!("{base}/{name}")).send().await?.error_for_status()?;
    let total = response.content_length().unwrap_or(0);
    let mut data = Vec::new();
    let mut percent = 0;
    while let Some(chunk) = response.chunk().await? {
        data.extend_from_slice(&chunk);
        let done = data.len() as u64;
        // redesenha só quando o número na tela muda
        let now = (done * 100).checked_div(total).unwrap_or(done >> 20);
        if now != percent && !quiet {
            percent = now;
            set(Status::Downloading(v.clone(), done, total), ctx);
        }
    }
    let sha256 = verify(std::str::from_utf8(&sums)?, &name, &data)?;

    let dir = crate::paths::data_dir().join("cache").join("update");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(&name);
    std::fs::write(&file, &data)?;
    Ok(Some(match kind {
        Kind::Flatpak => Status::Manual(format!(
            "Versão {v} baixada. Para instalar, rode no terminal: flatpak install --user --reinstall \"{}\"",
            file.display()
        )),
        _ => Status::Ready(v, file, sha256),
    }))
}

/// Chamado pela interface a cada quadro. Só instala e reabre com o launcher ocioso.
pub fn poll(idle: bool, ctx: &eframe::egui::Context) {
    if !idle {
        return;
    }
    match status() {
        Status::Ready(v, file, sha256) => {
            set(Status::Installing(v.clone()), ctx);
            let ctx = ctx.clone();
            std::thread::spawn(move || match install(&file, &sha256) {
                Ok(()) => set(Status::Restart(v), &ctx),
                Err(e) => set(Status::Failed(format!("{e:#}")), &ctx),
            });
        }
        Status::Restart(v) => {
            // sai deste estado antes: outro quadro não pode abrir um segundo launcher
            // (continua em "instalando" para a tela de atualização não piscar antes de fechar)
            set(Status::Installing(v), ctx);
            match relaunch() {
                Ok(()) => ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close),
                Err(e) => set(Status::Failed(format!("instalada, mas não reabriu ({e}); feche e abra de novo")), ctx),
            }
        }
        _ => {}
    }
}

/// Caminho do executável guardado antes da troca (depois dela o sistema já não sabe o nome certo).
static INSTALLED: Mutex<Option<(PathBuf, Option<String>)>> = Mutex::new(None);

/// Confere de novo o arquivo baixado: ele esperou numa pasta em que qualquer programa do usuário escreve.
fn recheck(file: &Path, sha256: &str) -> Result<()> {
    let got = hex::encode(Sha256::digest(std::fs::read(file)?));
    if !got.eq_ignore_ascii_case(sha256) {
        bail!("o arquivo da atualização foi alterado depois de baixado e não foi usado");
    }
    Ok(())
}

fn install(file: &Path, sha256: &str) -> Result<()> {
    let exe = std::env::current_exe()?;
    match detect().context("instalação desconhecida")? {
        // o instalador só roda na saída: ele precisa do launcher fechado
        // (o arquivo é conferido de novo na saída, logo antes de rodar)
        Kind::Windows => *INSTALLED.lock().unwrap() = Some((file.to_path_buf(), Some(sha256.to_string()))),
        Kind::Mac => {
            let app = mac_bundle(&exe).context("app não encontrado")?;
            recheck(file, sha256)?;
            swap_app(file, app)?;
            *INSTALLED.lock().unwrap() = Some((app.to_path_buf(), None));
        }
        kind @ (Kind::Deb | Kind::Rpm | Kind::Pacman) => {
            let args: &[&str] = match kind {
                Kind::Deb => &["apt-get", "install", "-y"],
                Kind::Rpm => &["dnf", "install", "-y"],
                _ => &["pacman", "-U", "--noconfirm"],
            };
            let status = checked_install(&["pkexec", "/bin/sh"], file, sha256, args).status().context("não consegui abrir o pkexec")?;
            if status.code() == Some(3) {
                bail!("o pacote foi alterado depois de baixado e não foi instalado");
            }
            if !status.success() {
                bail!("a instalação foi cancelada ou falhou ({status})");
            }
            *INSTALLED.lock().unwrap() = Some((exe, None));
        }
        Kind::Flatpak => bail!("o Flatpak é atualizado pelo terminal"),
    }
    Ok(())
}

/// Roda como root. O pacote esperou numa pasta em que qualquer programa do usuário (um mod do jogo)
/// escreve, então ele é copiado para uma pasta só do root e é a cópia que se confere e se instala.
/// A pasta só fica legível depois de conferida (o apt lê o pacote com outro usuário).
const CHECKED_INSTALL: &str = r#"set -eu
src=$1 sha=$2
shift 2
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
copy=$dir/${src##*/}
cp -- "$src" "$copy"
printf '%s  %s\n' "$sha" "$copy" | sha256sum -c --status || exit 3
chmod 755 "$dir"
"$@" "$copy"
"#;

fn checked_install(shell: &[&str], file: &Path, sha256: &str, installer: &[&str]) -> Command {
    let mut c = Command::new(shell[0]);
    c.args(&shell[1..]).args(["-c", CHECKED_INSTALL, "sh"]).arg(file).arg(sha256).args(installer);
    c
}

fn relaunch() -> Result<()> {
    let (path, sha256) = INSTALLED.lock().unwrap().clone().context("nada instalado")?;
    if let Some(sha) = sha256 {
        recheck(&path, &sha)?;
    }
    if cfg!(target_os = "macos") {
        Command::new("open").arg("-n").arg(path).spawn()?;
    } else if cfg!(windows) {
        // o instalador troca o programa e reabre
        Command::new(path).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]).spawn()?;
    } else {
        Command::new(path).spawn()?;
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
    if let Some(parent) = mac_bundle(&exe).and_then(Path::parent) {
        let _ = std::fs::remove_dir_all(parent.join(".phalanx-old"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_respects_the_prerelease_choice() {
        let feed: String = ["v0.1.0", "v0.2.0", "v0.3.0-beta.2", "vlixo"]
            .iter()
            .map(|t| format!(r#"<link href="https://github.com/o/r/releases/tag/{t}"/>"#))
            .collect();
        let now = Version::parse("0.1.0").unwrap();
        let pick = |pre| newest(&feed, &now, pre).map(|v| v.to_string());
        assert_eq!(pick(false).as_deref(), Some("0.2.0"));
        assert_eq!(pick(true).as_deref(), Some("0.3.0-beta.2"));
        assert!(newest(&feed, &Version::parse("0.3.0").unwrap(), true).is_none(), "nunca volta de versão");
        // saiu a release da beta instalada e também uma beta mais nova: vai direto para a beta
        let beta = Version::parse("0.2.0-beta.1").unwrap();
        assert_eq!(newest(&feed, &beta, true).map(|v| v.to_string()).as_deref(), Some("0.3.0-beta.2"));
    }

    // o mesmo comando que o pkexec roda, sem o pkexec
    #[cfg(target_os = "linux")]
    #[test]
    fn root_install_uses_a_checked_copy_and_refuses_a_swapped_package() {
        let d = tempfile::tempdir().unwrap();
        let (pkg, out) = (d.path().join("p.pkg.tar.zst"), d.path().join("instalado"));
        let sha = hex::encode(Sha256::digest(b"ok"));
        let fake = ["sh", "-c", r#"printf '%s\n' "$2" > "$1"; cat "$2" >> "$1""#, "sh", out.to_str().unwrap()];
        let run = || checked_install(&["/bin/sh"], &pkg, &sha, &fake).status().unwrap();

        std::fs::write(&pkg, b"ok").unwrap();
        assert!(run().success());
        let got = std::fs::read_to_string(&out).unwrap();
        let (path, content) = got.split_once('\n').unwrap();
        assert_eq!(content, "ok");
        assert_ne!(Path::new(path), pkg, "o instalador recebe a cópia, não o arquivo da pasta do usuário");
        assert!(path.ends_with("/p.pkg.tar.zst"), "com o nome original: o pacman e o dnf olham a extensão");
        assert!(!Path::new(path).exists(), "a cópia é apagada no fim");

        std::fs::remove_file(&out).unwrap();
        std::fs::write(&pkg, b"trocado por um mod").unwrap();
        assert!(!run().success());
        assert!(!out.exists(), "o instalador não pode nem rodar");
    }

    #[test]
    fn recheck_rejects_a_file_swapped_after_download() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("update.exe");
        std::fs::write(&f, b"ok").unwrap();
        let sha = hex::encode(Sha256::digest(b"ok"));
        assert!(recheck(&f, &sha).is_ok());
        std::fs::write(&f, b"trocado").unwrap();
        assert!(recheck(&f, &sha).is_err());
    }

    #[test]
    fn verify_rejects_wrong_or_missing_checksum() {
        let sums = format!("{}  a.zip\n", hex::encode(Sha256::digest(b"ok")));
        assert!(verify(&sums, "a.zip", b"ok").is_ok());
        assert!(verify(&sums, "a.zip", b"outro").is_err());
        assert!(verify(&sums, "b.zip", b"ok").is_err());
    }
}
