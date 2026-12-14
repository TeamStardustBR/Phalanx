//! Java automático: baixa o runtime oficial da Mojang para a pasta de dados do launcher.
use crate::launcher::{Algo, Job, ensure_all, get_json};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Únicos hosts de onde o Java é baixado (e só por `https`).
pub const MOJANG_HOSTS: &[&str] = &["launchermeta.mojang.com", "piston-meta.mojang.com", "piston-data.mojang.com"];

/// Chave de plataforma do catálogo da Mojang para o par (`std::env::consts::OS`, `ARCH`).
/// `None` quando a Mojang não publica Java para essa plataforma (ex.: Linux ARM64).
pub fn platform_key(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Some("linux"),
        ("linux", "x86") => Some("linux-i386"),
        ("windows", "x86_64") => Some("windows-x64"),
        ("windows", "x86") => Some("windows-x86"),
        ("windows", "aarch64") => Some("windows-arm64"),
        ("macos", "x86_64") => Some("mac-os"),
        ("macos", "aarch64") => Some("mac-os-arm64"),
        _ => None,
    }
}

/// Caminho do executável `java` dentro da pasta do runtime.
pub fn java_exe_rel(os: &str) -> &'static str {
    match os {
        "windows" => "bin/java.exe",
        "macos" => "jre.bundle/Contents/Home/bin/java",
        _ => "bin/java",
    }
}

/// Uma linha do manifesto do runtime, já validada.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Dir { path: String },
    File { path: String, url: String, sha1: String, executable: bool },
    Link { path: String, target: String },
}

/// `https` e host na lista da Mojang.
pub fn mojang_url_ok(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .is_some_and(|u| u.scheme() == "https" && u.host_str().is_some_and(|h| MOJANG_HOSTS.contains(&h)))
}

/// O destino de um link pode ter `..` (os runtimes reais têm centenas, ex. `../java.base/LICENSE`),
/// mas nunca pode sair da pasta do runtime nem ser absoluto.
pub fn link_target_ok(link_path: &str, target: &str) -> bool {
    if target.is_empty() || target.starts_with('/') || target.contains('\\') || Path::new(target).is_absolute() {
        return false;
    }
    // começa no diretório que contém o link, relativo à raiz do runtime
    let mut stack: Vec<&str> = link_path.split('/').filter(|c| !c.is_empty()).collect();
    stack.pop();
    for comp in target.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                if stack.pop().is_none() {
                    return false;
                }
            }
            c => stack.push(c),
        }
    }
    true
}

/// Lê o manifesto de um runtime (`{"files": {caminho: {type, ...}}}`) e rejeita qualquer coisa
/// insegura: caminho com `..`/absoluto, URL fora da lista, arquivo sem sha1, link que escapa.
pub fn parse_manifest(manifest: &Value) -> Result<Vec<Entry>> {
    let files = manifest["files"].as_object().context("manifesto sem 'files'")?;
    let mut out = Vec::new();
    for (path, f) in files {
        crate::launcher::safe_rel(path).with_context(|| format!("caminho inseguro no manifesto: {path}"))?;
        match f["type"].as_str() {
            Some("directory") => out.push(Entry::Dir { path: path.clone() }),
            Some("file") => {
                let raw = &f["downloads"]["raw"];
                let url = raw["url"].as_str().with_context(|| format!("arquivo sem url: {path}"))?;
                if !mojang_url_ok(url) {
                    bail!("URL fora da lista permitida: {url}");
                }
                let sha1 = raw["sha1"]
                    .as_str()
                    .filter(|h| !h.is_empty())
                    .with_context(|| format!("arquivo sem sha1: {path}"))?;
                out.push(Entry::File {
                    path: path.clone(),
                    url: url.to_string(),
                    sha1: sha1.to_string(),
                    executable: f["executable"].as_bool().unwrap_or(false),
                });
            }
            Some("link") => {
                let target = f["target"].as_str().with_context(|| format!("link sem destino: {path}"))?;
                if !link_target_ok(path, target) {
                    bail!("link que sai da pasta do runtime: {path} -> {target}");
                }
                out.push(Entry::Link { path: path.clone(), target: target.to_string() });
            }
            other => bail!("tipo desconhecido no manifesto: {other:?} ({path})"),
        }
    }
    reject_links_that_escape(&out)?;
    Ok(out)
}

/// `link_target_ok` é só léxico: um link para `..` é inofensivo, mas um caminho que passe POR ele
/// (`a/b/c` com `a/b -> ..`) ou um destino que o atravesse (`a/b/../..`) sai da pasta do runtime.
/// Então: nenhum caminho passa por um link, e um destino pode TERMINAR em um link mas não atravessá-lo.
fn reject_links_that_escape(entries: &[Entry]) -> Result<()> {
    let links: std::collections::HashSet<&str> = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Link { path, .. } => Some(path.as_str()),
            _ => None,
        })
        .collect();
    for e in entries {
        let (Entry::Dir { path } | Entry::File { path, .. } | Entry::Link { path, .. }) = e;
        let comps: Vec<&str> = path.split('/').collect();
        for i in 1..comps.len() {
            let prefix = comps[..i].join("/");
            if links.contains(prefix.as_str()) {
                bail!("o caminho passa por um link: {path} (via {prefix})");
            }
        }
        if let Entry::Link { path, target } = e {
            let mut stack: Vec<&str> = path.split('/').collect();
            stack.pop();
            let parts: Vec<&str> = target.split('/').collect();
            for (i, c) in parts.iter().enumerate() {
                match *c {
                    "" | "." => {}
                    ".." => {
                        stack.pop();
                    }
                    c => stack.push(c),
                }
                if i + 1 < parts.len() && links.contains(stack.join("/").as_str()) {
                    bail!("o destino do link atravessa outro link: {path} -> {target}");
                }
            }
        }
    }
    Ok(())
}

/// Ordem de escolha do Java: o caminho configurado pelo jogador, depois o runtime baixado,
/// por último o Java do sistema (só consultado se os dois primeiros faltarem).
pub fn choose_java(custom: &str, runtime: Option<PathBuf>, system: impl FnOnce() -> String) -> String {
    let c = custom.trim();
    if !c.is_empty() {
        return c.to_string();
    }
    match runtime {
        Some(p) => p.display().to_string(),
        None => system(),
    }
}

// ---------- instalação ----------

/// Catálogo oficial de runtimes de Java (o mesmo que o launcher da Mojang usa).
pub const CATALOG_URL: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

/// Instalado = marcador `.complete` E o executável no disco (o jogador, um antivírus ou uma
/// falha pode ter apagado o `java` depois de a instalação terminar).
fn is_installed(final_dir: &Path, os: &str) -> bool {
    is_complete(final_dir) && final_dir.join(java_exe_rel(os)).is_file()
}

/// Um runtime só conta como instalado se o marcador `.complete` existe (é gravado por último).
pub fn is_complete(dir: &Path) -> bool {
    dir.join(".complete").is_file()
}

/// A Mojang publica Java para esta plataforma?
pub fn supported_here() -> bool {
    platform_key(std::env::consts::OS, std::env::consts::ARCH).is_some()
}

/// O nome do componente vira nome de pasta: só `[a-z0-9-]`.
fn validate_component(c: &str) -> Result<()> {
    if c.is_empty() || !c.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-') {
        bail!("nome de componente de Java inválido: {c:?}");
    }
    Ok(())
}

/// Prepara uma instalação do zero: apaga um `.part` deixado por download interrompido, recria-o
/// vazio e apaga uma pasta final sem `.complete`. Uma pasta final completa nunca é apagada.
fn reset_install_dirs(final_dir: &Path, part_dir: &Path) -> std::io::Result<()> {
    if part_dir.exists() {
        std::fs::remove_dir_all(part_dir)?;
    }
    std::fs::create_dir_all(part_dir)?;
    if final_dir.exists() && !is_complete(final_dir) {
        std::fs::remove_dir_all(final_dir)?;
    }
    Ok(())
}

/// Último passo: grava `.complete` dentro do `.part` e renomeia para o nome final (atômico).
fn commit_install(part_dir: &Path, final_dir: &Path) -> std::io::Result<()> {
    std::fs::write(part_dir.join(".complete"), b"")?;
    std::fs::rename(part_dir, final_dir)
}

#[cfg(unix)]
fn set_executable(path: &Path, executable: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if executable {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .with_context(|| format!("não consegui marcar como executável: {}", path.display()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_executable(_path: &Path, _executable: bool) -> Result<()> {
    Ok(()) // no Windows o `.exe` já executa
}

fn make_link(root: &Path, path: &str, target: &str) -> Result<()> {
    let link = root.join(path);
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("não consegui criar {}", parent.display()))?;
    }
    let _ = std::fs::remove_file(&link);
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, &link)
        .with_context(|| format!("não consegui criar o link {}", link.display()))?;
    #[cfg(not(unix))]
    std::fs::copy(link.parent().unwrap_or(root).join(target), &link)
        .with_context(|| format!("não consegui copiar o destino do link {}", link.display()))?;
    Ok(())
}

/// Depois que os arquivos foram baixados: cria diretórios, links e o bit de executável.
fn apply_entries(root: &Path, entries: &[Entry]) -> Result<()> {
    for e in entries {
        match e {
            Entry::Dir { path } => {
                let p = root.join(path);
                std::fs::create_dir_all(&p).with_context(|| format!("não consegui criar {}", p.display()))?;
            }
            Entry::File { path, executable, .. } => set_executable(&root.join(path), *executable)?,
            Entry::Link { path, target } => make_link(root, path, target)?,
        }
    }
    Ok(())
}

/// Passos de rede: catálogo → manifesto → arquivos verificados por sha1 dentro de `part_dir`.
async fn download_into(
    client: &reqwest::Client,
    catalog_url: &str,
    key: &str,
    component: &str,
    final_dir: &Path,
    part_dir: &Path,
) -> Result<Vec<Entry>> {
    let catalog = get_json(client, catalog_url).await?;
    let manifest_url = catalog[key][component][0]["manifest"]["url"]
        .as_str()
        .with_context(|| format!("o catálogo da Mojang não tem '{component}' para '{key}'"))?;
    if !mojang_url_ok(manifest_url) {
        bail!("URL do manifesto fora da lista permitida: {manifest_url}");
    }
    let entries = parse_manifest(&get_json(client, manifest_url).await?)?;
    reset_install_dirs(final_dir, part_dir).with_context(|| format!("não consegui preparar {}", part_dir.display()))?;
    let jobs: Vec<Job> = entries
        .iter()
        .filter_map(|e| match e {
            Entry::File { path, url, sha1, .. } => Some(Job {
                urls: vec![url.clone()],
                dest: part_dir.join(path),
                hash: Some((Algo::Sha1, sha1.clone())),
            }),
            _ => None,
        })
        .collect();
    ensure_all(client, "Java", jobs).await?;
    Ok(entries)
}

const DOWNLOAD_HINT: &str = "não consegui baixar o Java da Mojang; você pode apontar um Java em Ajustes";

/// Baixa e instala o runtime em `base/runtime/<component>` (atômico) e devolve o executável.
async fn install_runtime(client: &reqwest::Client, catalog_url: &str, base: &Path, component: &str) -> Result<PathBuf> {
    let runtime_dir = base.join("runtime");
    let final_dir = runtime_dir.join(component);
    let exe = final_dir.join(java_exe_rel(std::env::consts::OS));
    std::fs::create_dir_all(&runtime_dir).with_context(|| format!("não consegui criar {}", runtime_dir.display()))?;
    let key = platform_key(std::env::consts::OS, std::env::consts::ARCH).with_context(|| {
        format!(
            "a Mojang não publica Java para {}/{}; aponte um Java em Ajustes",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?;
    let part_dir = runtime_dir.join(format!("{component}.part"));
    let entries = download_into(client, catalog_url, key, component, &final_dir, &part_dir)
        .await
        .context(DOWNLOAD_HINT)?;
    apply_entries(&part_dir, &entries)?;
    commit_install(&part_dir, &final_dir)
        .with_context(|| format!("não consegui concluir a instalação em {}", final_dir.display()))?;
    Ok(exe)
}

/// Garante o Java do `component` (ex.: `java-runtime-delta`) em `base/runtime/<component>` e
/// devolve o caminho do executável. Se já está instalado, **não usa a rede**; se o marcador existe
/// mas o `java` sumiu, a instalação quebrada é apagada e refeita.
async fn ensure_runtime_in(client: &reqwest::Client, base: &Path, component: &str) -> Result<PathBuf> {
    validate_component(component)?;
    let final_dir = base.join("runtime").join(component);
    let exe = final_dir.join(java_exe_rel(std::env::consts::OS));
    if is_installed(&final_dir, std::env::consts::OS) {
        return Ok(exe);
    }
    if is_complete(&final_dir) {
        std::fs::remove_dir_all(&final_dir)
            .with_context(|| format!("não consegui remover a instalação quebrada {}", final_dir.display()))?;
    }
    install_runtime(client, CATALOG_URL, base, component).await
}

/// Como `ensure_runtime_in`, na pasta de dados do launcher.
pub async fn ensure_runtime(client: &reqwest::Client, component: &str) -> Result<PathBuf> {
    ensure_runtime_in(client, &crate::paths::data_dir(), component).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn platform_key_table() {
        assert_eq!(platform_key("linux", "x86_64"), Some("linux"));
        assert_eq!(platform_key("windows", "x86_64"), Some("windows-x64"));
        assert_eq!(platform_key("windows", "aarch64"), Some("windows-arm64"));
        assert_eq!(platform_key("macos", "x86_64"), Some("mac-os"));
        assert_eq!(platform_key("macos", "aarch64"), Some("mac-os-arm64"));
    }

    #[test]
    fn platform_key_unsupported() {
        assert_eq!(platform_key("linux", "aarch64"), None);
        assert_eq!(platform_key("freebsd", "x86_64"), None);
    }

    #[test]
    fn java_exe_per_os() {
        assert_eq!(java_exe_rel("linux"), "bin/java");
        assert_eq!(java_exe_rel("windows"), "bin/java.exe");
        assert_eq!(java_exe_rel("macos"), "jre.bundle/Contents/Home/bin/java");
    }

    fn file(url: &str) -> serde_json::Value {
        json!({"type": "file", "executable": true,
               "downloads": {"raw": {"sha1": "abc123", "size": 7, "url": url}}})
    }

    #[test]
    fn parse_manifest_reads_all_kinds() {
        let m = json!({"files": {
            "bin": {"type": "directory"},
            "bin/java": file("https://piston-data.mojang.com/v1/objects/x/java"),
            "legal/a": {"type": "link", "target": "../b"},
        }});
        let entries = parse_manifest(&m).unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries.iter().any(|e| matches!(e, Entry::Dir { path } if path == "bin")));
        assert!(entries.iter().any(|e| matches!(e, Entry::Link { path, target } if path == "legal/a" && target == "../b")));
        let java = entries
            .iter()
            .find_map(|e| match e {
                Entry::File { path, url, sha1, executable } if path == "bin/java" => Some((url, sha1, *executable)),
                _ => None,
            })
            .expect("bin/java presente");
        assert_eq!(java.0, "https://piston-data.mojang.com/v1/objects/x/java");
        assert_eq!(java.1, "abc123");
        assert!(java.2, "executable preservado");
    }

    #[test]
    fn parse_manifest_rejects_traversal_absolute_and_foreign_host() {
        let ok = "https://piston-data.mojang.com/v1/objects/x/a";
        // caminho com .. e caminho absoluto
        assert!(parse_manifest(&json!({"files": {"../evil": file(ok)}})).is_err());
        assert!(parse_manifest(&json!({"files": {"/etc/x": {"type": "directory"}}})).is_err());
        // host fora da lista e esquema que não é https
        assert!(parse_manifest(&json!({"files": {"a": file("https://evil.example.com/a")}})).is_err());
        assert!(parse_manifest(&json!({"files": {"a": file("http://piston-data.mojang.com/a")}})).is_err());
        // link que escapa da pasta do runtime e tipo desconhecido
        assert!(parse_manifest(&json!({"files": {"a": {"type": "link", "target": "../../etc/passwd"}}})).is_err());
        assert!(parse_manifest(&json!({"files": {"a": {"type": "socket"}}})).is_err());
        // arquivo sem sha1
        let sem_hash = json!({"type": "file", "downloads": {"raw": {"size": 1, "url": ok}}});
        assert!(parse_manifest(&json!({"files": {"a": sem_hash}})).is_err());
    }

    #[test]
    fn parse_manifest_rejects_paths_through_links_and_targets_traversing_links() {
        let link = |t: &str| json!({"type": "link", "target": t});
        // a/b -> .. é só um link para a raiz, mas a/b/c passa POR esse link e escaparia
        assert!(parse_manifest(&json!({"files": {"a/b": link(".."), "a/b/c": link("../..")}})).is_err());
        // um diretório criado dentro de um link
        assert!(parse_manifest(&json!({"files": {"a/b": link(".."), "a/b/x": {"type": "directory"}}})).is_err());
        // um destino que atravessa um link: x -> a/b/../..
        assert!(parse_manifest(&json!({"files": {"a/b": link(".."), "x": link("a/b/../..")}})).is_err());
        // link para outro link como destino FINAL continua permitido
        assert!(parse_manifest(&json!({"files": {"a": link("b"), "b": {"type": "directory"}}})).is_ok());
    }

    #[test]
    fn link_target_ok_stays_inside_root() {
        assert!(link_target_ok("legal/java.compiler/LICENSE", "../java.base/LICENSE"));
        assert!(!link_target_ok("a", "../../etc/passwd"));
        assert!(!link_target_ok("a/b", "/etc/passwd"));
    }

    /// Guarda contra falso-positivo: o manifesto REAL (centenas de links com `..`) tem que passar.
    #[tokio::test]
    #[ignore = "usa a rede"]
    async fn parses_real_mojang_manifest() {
        let client = reqwest::Client::new();
        let all: serde_json::Value = client
            .get("https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json")
            .send().await.unwrap().json().await.unwrap();
        for plat in ["linux", "windows-x64", "mac-os"] {
            let url = all[plat]["java-runtime-delta"][0]["manifest"]["url"].as_str().unwrap();
            let manifest: serde_json::Value = client.get(url).send().await.unwrap().json().await.unwrap();
            let entries = parse_manifest(&manifest).unwrap_or_else(|e| panic!("{plat}: {e:#}"));
            let exe = java_exe_rel(match plat { "windows-x64" => "windows", "mac-os" => "macos", _ => "linux" });
            assert!(entries.iter().any(|e| matches!(e, Entry::File { path, .. } if path == exe)), "{plat}: {exe} ausente");
        }
    }

    // ---------- instalação (Task 3) ----------

    fn os() -> &'static str {
        std::env::consts::OS
    }

    #[tokio::test]
    async fn ensure_runtime_in_is_offline_when_complete() {
        // "x" NÃO existe no catálogo: só passa se não houver nenhuma chamada de rede
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("runtime").join("x");
        let exe_path = dir.join(java_exe_rel(os()));
        std::fs::create_dir_all(exe_path.parent().unwrap()).unwrap();
        std::fs::write(&exe_path, b"#!/bin/sh\n").unwrap();
        std::fs::write(dir.join(".complete"), b"").unwrap();
        let exe = ensure_runtime_in(&reqwest::Client::new(), base.path(), "x").await.unwrap();
        assert!(exe.ends_with(java_exe_rel(os())));
        assert_eq!(exe, exe_path);
    }

    #[tokio::test]
    async fn ensure_runtime_in_does_not_trust_a_complete_marker_without_the_java() {
        // runtime/x tem .complete mas o executável sumiu (apagado, quarentena do antivírus...)
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("runtime").join("x");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".complete"), b"").unwrap();
        let r = ensure_runtime_in(&reqwest::Client::new(), base.path(), "x").await;
        assert!(r.is_err(), "devolveu {r:?} para um Java que não existe no disco");
        assert!(!is_complete(&dir), "a instalação quebrada tem que ser apagada para poder ser refeita");
    }

    #[test]
    fn is_installed_needs_marker_and_java() {
        let t = tempfile::tempdir().unwrap();
        assert!(!is_installed(t.path(), os()));
        std::fs::write(t.path().join(".complete"), b"").unwrap();
        assert!(!is_installed(t.path(), os()), "só o marcador não basta");
        let exe = t.path().join(java_exe_rel(os()));
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"x").unwrap();
        assert!(is_installed(t.path(), os()));
    }

    #[tokio::test]
    async fn download_failure_mentions_the_settings_hint() {
        let base = tempfile::tempdir().unwrap();
        // porta 1: conexão recusada na hora, sem depender da internet
        let err = install_runtime(&reqwest::Client::new(), "https://127.0.0.1:1/all.json", base.path(), "java-runtime-delta")
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("Ajustes"), "falta a saída para o jogador: {err:#}");
    }

    #[tokio::test]
    async fn ensure_runtime_in_rejects_bad_component() {
        let base = tempfile::tempdir().unwrap();
        for bad in ["../x", "a/b", "", "X", "a b", "x\\y"] {
            assert!(ensure_runtime_in(&reqwest::Client::new(), base.path(), bad).await.is_err(), "aceitou {bad:?}");
        }
    }

    #[tokio::test]
    async fn ensure_runtime_in_reports_unwritable_base() {
        // base é um ARQUIVO existente: não dá para criar runtime/ dentro dele
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("arquivo");
        std::fs::write(&base, b"x").unwrap();
        let err = ensure_runtime_in(&reqwest::Client::new(), &base, "java-runtime-delta").await.unwrap_err();
        assert!(format!("{err:#}").contains(base.to_str().unwrap()), "a mensagem deve citar o caminho: {err:#}");
    }

    #[test]
    fn reset_install_dirs_removes_stale_part_and_incomplete_final() {
        let t = tempfile::tempdir().unwrap();
        let (fin, part) = (t.path().join("x"), t.path().join("x.part"));
        std::fs::create_dir_all(part.join("lixo")).unwrap();
        std::fs::write(part.join("lixo/a"), b"1").unwrap();
        std::fs::create_dir_all(&fin).unwrap(); // sem .complete: instalação interrompida
        std::fs::write(fin.join("b"), b"2").unwrap();
        reset_install_dirs(&fin, &part).unwrap();
        assert!(part.is_dir());
        assert_eq!(std::fs::read_dir(&part).unwrap().count(), 0, "x.part tem que ficar vazio");
        assert!(!fin.exists(), "pasta final incompleta tem que sumir");
    }

    #[test]
    fn reset_install_dirs_keeps_a_complete_final() {
        let t = tempfile::tempdir().unwrap();
        let (fin, part) = (t.path().join("x"), t.path().join("x.part"));
        std::fs::create_dir_all(&fin).unwrap();
        std::fs::write(fin.join(".complete"), b"").unwrap();
        reset_install_dirs(&fin, &part).unwrap();
        assert!(is_complete(&fin), "um runtime completo não pode ser apagado");
        assert!(part.is_dir());
    }

    #[test]
    fn commit_install_marks_complete_and_moves() {
        let t = tempfile::tempdir().unwrap();
        let (fin, part) = (t.path().join("x"), t.path().join("x.part"));
        std::fs::create_dir_all(&part).unwrap();
        std::fs::write(part.join("a"), b"1").unwrap();
        assert!(!is_complete(&part));
        commit_install(&part, &fin).unwrap();
        assert!(is_complete(&fin));
        assert!(!part.exists());
        assert!(fin.join("a").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn apply_entries_sets_exec_bit_and_links() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("bin")).unwrap();
        std::fs::write(t.path().join("bin/java"), b"x").unwrap();
        let entries = vec![
            Entry::Dir { path: "bin".into() },
            Entry::File { path: "bin/java".into(), url: "https://piston-data.mojang.com/a".into(), sha1: "h".into(), executable: true },
            Entry::Link { path: "legal/a".into(), target: "../b".into() }, // o diretório legal/ ainda não existe
        ];
        apply_entries(t.path(), &entries).unwrap();
        let mode = std::fs::metadata(t.path().join("bin/java")).unwrap().permissions().mode();
        assert!(mode & 0o111 != 0, "bin/java tem que ser executável (modo {mode:o})");
        assert_eq!(std::fs::read_link(t.path().join("legal/a")).unwrap(), std::path::PathBuf::from("../b"));
    }

    #[test]
    fn supported_here_matches_platform_key() {
        assert_eq!(supported_here(), platform_key(std::env::consts::OS, std::env::consts::ARCH).is_some());
    }

    #[tokio::test]
    #[ignore = "usa a rede e baixa ~109 MB"]
    async fn downloads_real_java_runtime_delta() {
        let base = tempfile::tempdir().unwrap();
        let exe = ensure_runtime_in(&reqwest::Client::new(), base.path(), "java-runtime-delta").await.unwrap();
        let out = std::process::Command::new(&exe).arg("-version").output().unwrap();
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(text.contains("21"), "esperava Java 21, veio: {text}");
        // segunda chamada: já completo, sem rede
        assert_eq!(ensure_runtime_in(&reqwest::Client::new(), base.path(), "java-runtime-delta").await.unwrap(), exe);
    }

    #[test]
    fn choose_java_prefers_custom() {
        assert_eq!(choose_java(" /meu/java ", Some("/rt/java".into()), || "sys".into()), "/meu/java");
    }

    #[test]
    fn choose_java_uses_runtime_then_system() {
        assert_eq!(choose_java("", Some("/rt/java".into()), || "sys".into()), "/rt/java");
        assert_eq!(choose_java("  ", None, || "sys".into()), "sys");
    }

    #[test]
    fn choose_java_falls_back_to_system() {
        assert_eq!(choose_java("", None, || "java-do-sistema".into()), "java-do-sistema");
    }
}
