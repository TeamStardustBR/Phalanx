//! Lógica do launcher (sem interface).
//!
//! Uso: phalanx-launcher <slug-do-modpack> [nick] [--dry]
//!
//! Fluxo: Modrinth (.mrpack) -> Minecraft vanilla -> perfil Fabric -> java.
//! Linux, Windows e macOS, login offline ou Microsoft (`msauth`). Tudo fica na pasta de dados (ver `paths`).
use anyhow::{Context, Result, anyhow, bail};
use futures::{StreamExt, stream};
use md5::Md5;
use serde_json::Value;
use sha1::Sha1;
use sha2::{Digest, Sha512};
use std::{
    collections::{BTreeMap, HashMap},
    io::Read,
    path::{Component, Path, PathBuf},
};
use tokio::fs;

use std::sync::Mutex;

/// Progresso global lido pela interface (protótipo: estado global simples).
#[derive(Clone, Default)]
pub struct Progress {
    pub stage: u32, // 1..=TOTAL_STAGES
    pub text: String,
    pub sub: f32, // 0..=1 dentro da etapa
}
pub static PROGRESS: Mutex<Progress> = Mutex::new(Progress { stage: 0, text: String::new(), sub: 0.0 });

/// Etapas da preparação: 1 modpack, 2 Minecraft, 3 Java, 4 Fabric, 5 montar o comando.
pub const TOTAL_STAGES: u32 = 5;

/// Fração 0..=1 da preparação inteira (etapa 0 conta como o início da 1).
pub fn overall_progress(p: &Progress) -> f32 {
    ((p.stage.max(1) - 1) as f32 + p.sub) / TOTAL_STAGES as f32
}

/// Um arquivo do jogo faltou ou estava ruim e vai ser baixado: a etapa 2 deixa de ser só "conferindo".
fn note_download() {
    let mut p = PROGRESS.lock().unwrap();
    if p.stage == 2 {
        p.text = "Baixando o Minecraft".into();
    }
}

fn set_stage(stage: u32, text: &str) {
    *PROGRESS.lock().unwrap() = Progress { stage, text: text.into(), sub: 0.0 };
}
fn set_sub(f: f32) {
    PROGRESS.lock().unwrap().sub = f;
}

const UA: &str = "phalanx-launcher";
const MC_MANIFEST: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const ASSET_BASE: &str = "https://resources.download.minecraft.net";
/// Hosts que a spec do .mrpack permite para downloads de arquivos.
const ALLOWED_HOSTS: &[&str] = &[
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
];

// ---------- download + hash ----------

#[derive(Clone, Copy)]
pub(crate) enum Algo {
    Sha1,
    Sha512,
}

fn hex_of(algo: Algo, data: &[u8]) -> String {
    match algo {
        Algo::Sha1 => hex::encode(Sha1::digest(data)),
        Algo::Sha512 => hex::encode(Sha512::digest(data)),
    }
}

pub(crate) struct Job {
    pub(crate) urls: Vec<String>,
    pub(crate) dest: PathBuf,
    pub(crate) hash: Option<(Algo, String)>,
}

pub(crate) async fn ensure_file(client: &reqwest::Client, job: &Job) -> Result<()> {
    if let Ok(data) = fs::read(&job.dest).await {
        match &job.hash {
            Some((a, h)) if hex_of(*a, &data).eq_ignore_ascii_case(h) => return Ok(()),
            Some(_) => {}
            None => return Ok(()),
        }
    }
    if let Some(p) = job.dest.parent() {
        fs::create_dir_all(p).await?;
    }
    note_download();
    let mut last = anyhow!("nenhuma URL");
    for url in &job.urls {
        let resp = match client.get(url).send().await.and_then(|r| r.error_for_status()) {
            Ok(r) => r,
            Err(e) => {
                last = anyhow!("{url}: {e}");
                continue;
            }
        };
        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => {
                last = anyhow!("{url}: {e}");
                continue;
            }
        };
        if let Some((a, h)) = &job.hash {
            let got = hex_of(*a, &bytes);
            if !got.eq_ignore_ascii_case(h) {
                last = anyhow!("{url}: hash diferente (esperado {h}, veio {got})");
                continue;
            }
        }
        let mut tmp = job.dest.clone().into_os_string();
        tmp.push(".part");
        fs::write(&tmp, &bytes).await?;
        fs::rename(&tmp, &job.dest).await?;
        return Ok(());
    }
    Err(last)
}

pub(crate) async fn ensure_all(client: &reqwest::Client, label: &str, jobs: Vec<Job>) -> Result<()> {
    ensure_all_in(client, label, jobs, (0.0, 1.0)).await
}

/// Como `ensure_all`, mas a barra da etapa anda só dentro de `span` (início, fim). Uma etapa com
/// vários lotes (jar e bibliotecas, depois assets) divide a barra entre eles, sem voltar para o zero.
pub(crate) async fn ensure_all_in(client: &reqwest::Client, label: &str, jobs: Vec<Job>, span: (f32, f32)) -> Result<()> {
    let total = jobs.len();
    println!("  {label}: {total} arquivo(s)");
    set_sub(span.0);
    let mut s = stream::iter(jobs)
        .map(|j| async move {
            ensure_file(client, &j)
                .await
                .with_context(|| j.dest.display().to_string())
        })
        .buffer_unordered(16);
    let mut done = 0;
    while let Some(r) = s.next().await {
        r?;
        done += 1;
        set_sub(span.0 + (span.1 - span.0) * done as f32 / total.max(1) as f32);
        if done % 500 == 0 {
            println!("    {done}/{total}");
        }
    }
    Ok(())
}

pub(crate) async fn get_json(client: &reqwest::Client, url: &str) -> Result<Value> {
    Ok(client
        .get(url)
        .send()
        .await?
        .error_for_status()
        .with_context(|| url.to_string())?
        .json()
        .await?)
}

/// Hosts de onde vêm o Minecraft e o Fabric (os assets usam o `ASSET_BASE`, fixo).
const GAME_HOSTS: &[&str] = &[
    "libraries.minecraft.net",
    "maven.fabricmc.net",
    "piston-data.mojang.com",
    "piston-meta.mojang.com",
];

fn is_sha1(h: &str) -> bool {
    h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Download de um arquivo do jogo: a URL e o sha1 vêm de um JSON de fora, então os dois são conferidos.
fn game_job(url: String, dest: PathBuf, sha1: Option<&str>) -> Result<Job> {
    let ok = reqwest::Url::parse(&url)
        .is_ok_and(|u| u.scheme() == "https" && u.host_str().is_some_and(|h| GAME_HOSTS.contains(&h)));
    if !ok {
        bail!("URL fora dos hosts permitidos: {url}");
    }
    let sha1 = sha1.filter(|h| is_sha1(h)).with_context(|| format!("{url}: sem sha1 válido"))?;
    Ok(Job { urls: vec![url], dest, hash: Some((Algo::Sha1, sha1.into())) })
}

/// O sha1 que o Maven publica ao lado do jar (`<jar>.sha1`). Vem do mesmo host (https, da lista
/// permitida) que o jar: garante que o download não corrompeu, mas não é uma fonte independente.
async fn maven_sha1(client: &reqwest::Client, jar_url: &str) -> Result<String> {
    let text = client.get(format!("{jar_url}.sha1")).send().await?.error_for_status()?.text().await?;
    let h = text.split_whitespace().next().unwrap_or("");
    if !is_sha1(h) {
        bail!("{jar_url}.sha1 não contém um sha1");
    }
    Ok(h.to_ascii_lowercase())
}

/// (URL, caminho relativo) de uma biblioteca do perfil do Fabric.
fn fabric_lib_url(lib: &Value) -> Result<(String, PathBuf)> {
    let rel = maven_path(lib["name"].as_str().context("lib sem name")?)?;
    let base = lib["url"].as_str().unwrap_or("https://maven.fabricmc.net/");
    Ok((format!("{}/{rel}", base.trim_end_matches('/')), safe_rel(&rel)?))
}

fn fabric_job(lib: &Value, libs_dir: &Path) -> Result<Job> {
    let (url, rel) = fabric_lib_url(lib)?;
    let dest = libs_dir.join(rel);
    // o sha1 ainda não pôde ser buscado (offline): usa o jar que já está instalado, mas nunca baixa sem hash
    if lib["sha1"].is_null() && dest.is_file() {
        return Ok(Job { urls: Vec::new(), dest, hash: None });
    }
    game_job(url, dest, lib["sha1"].as_str())
}

// ---------- utilidades ----------

/// Caminho relativo seguro: sem `..`, sem absoluto, sem `\`.
pub(crate) fn safe_rel(p: &str) -> Result<PathBuf> {
    let pb = PathBuf::from(p);
    if p.is_empty()
        || p.contains('\\')
        || !pb.components().all(|c| matches!(c, Component::Normal(_)))
    {
        bail!("caminho inseguro no modpack: {p}");
    }
    Ok(pb)
}

pub(crate) fn host_allowed(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| {
            (u.scheme() == "https")
                .then(|| u.host_str().map(|h| ALLOWED_HOSTS.contains(&h)))
                .flatten()
        })
        .unwrap_or(false)
}

/// "g:a:v[:classifier]" -> "g/a/v/a-v[-classifier].jar"
fn maven_path(name: &str) -> Result<String> {
    let p: Vec<&str> = name.split(':').collect();
    if p.len() < 3 {
        bail!("nome maven inválido: {name}");
    }
    let (g, a, v) = (p[0].replace('.', "/"), p[1], p[2]);
    let cls = p.get(3).map(|c| format!("-{c}")).unwrap_or_default();
    Ok(format!("{g}/{a}/{v}/{a}-{v}{cls}.jar"))
}

/// Chave de dedupe do classpath: "g:a[:classifier]" (sem versão).
fn lib_key(name: &str) -> String {
    let p: Vec<&str> = name.split(':').collect();
    match p.get(3) {
        Some(c) => format!("{}:{}:{c}", p[0], p[1]),
        None => format!("{}:{}", p[0], p[1]),
    }
}

/// Regras da Mojang para este sistema.
fn rules_allow(rules: Option<&Value>) -> bool {
    // a Mojang chama o macOS de "osx"
    rules_allow_on(rules, if cfg!(target_os = "macos") { "osx" } else { std::env::consts::OS })
}

/// A Mojang só usa `arch` para "x86" (32 bits), então regra com `arch` não vale aqui.
/// Regras com `features` também não.
fn rules_allow_on(rules: Option<&Value>, os_name: &str) -> bool {
    let Some(rules) = rules.and_then(|r| r.as_array()) else {
        return true;
    };
    let mut allowed = false;
    for r in rules {
        let mut m = r.get("features").is_none();
        if let Some(os) = r.get("os") {
            if let Some(n) = os.get("name").and_then(|v| v.as_str()) {
                m &= n == os_name;
            }
            if os.get("arch").is_some() {
                m = false;
            }
        }
        if m {
            allowed = r["action"] == "allow";
        }
    }
    allowed
}

fn expand_args(args: Option<&Value>, vars: &HashMap<&str, String>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(arr) = args.and_then(|a| a.as_array()) else {
        return out;
    };
    let mut push = |s: &str| {
        let mut s = s.to_string();
        for (k, v) in vars {
            s = s.replace(&format!("${{{k}}}"), v);
        }
        out.push(s);
    };
    for a in arr {
        match a {
            Value::String(s) => push(s),
            Value::Object(o) if rules_allow(o.get("rules")) => match o.get("value") {
                Some(Value::String(s)) => push(s),
                Some(Value::Array(v)) => v.iter().filter_map(|x| x.as_str()).for_each(&mut push),
                _ => {}
            },
            _ => {}
        }
    }
    out
}

fn offline_uuid(name: &str) -> String {
    let mut h: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}").as_bytes()).into();
    h[6] = (h[6] & 0x0f) | 0x30;
    h[8] = (h[8] & 0x3f) | 0x80;
    let s = hex::encode(h);
    format!("{}-{}-{}-{}-{}", &s[..8], &s[8..12], &s[12..16], &s[16..20], &s[20..])
}

fn push_lib(cp: &mut Vec<(String, PathBuf)>, key: String, path: PathBuf) {
    match cp.iter_mut().find(|(k, _)| *k == key) {
        Some(e) => e.1 = path, // a versão que vem depois (Fabric) vence
        None => cp.push((key, path)),
    }
}

// ---------- etapas ----------

/// Baixa o `.mrpack` da versão escolhida para `cache/mrpack/<slug>/`. Cada pack no seu cantinho: o nome
/// do arquivo vem do pack e dois packs podem repetir o nome (o do Stardust é `RP.mrpack`).
async fn download_mrpack(client: &reqwest::Client, root: &Path, slug: &str, v: &Value) -> Result<PathBuf> {
    println!(
        "  versão: {} ({})",
        v["version_number"].as_str().unwrap_or("?"),
        v["name"].as_str().unwrap_or("?")
    );
    let files = v["files"].as_array().context("sem arquivos")?;
    let f = files
        .iter()
        .find(|f| f["primary"] == true)
        .or(files.first())
        .context("sem arquivos")?;
    let url = f["url"].as_str().context("sem url")?;
    if !host_allowed(url) {
        bail!("URL do .mrpack fora dos hosts permitidos: {url}");
    }
    let dest = mrpack_cache_path(root, slug, f["filename"].as_str().context("sem filename")?);
    let job = Job {
        urls: vec![url.to_string()],
        dest: dest.clone(),
        hash: Some((Algo::Sha512, f["hashes"]["sha512"].as_str().context("o .mrpack veio sem sha512")?.to_string())),
    };
    ensure_file(client, &job).await?;
    Ok(dest)
}

/// Os arquivos de `mods/` que vieram do pack e os sha1 com que podem estar no disco. É o que deixa uma
/// atualização tirar os mods da versão antiga sem tocar nos do jogador.
type PackMods = BTreeMap<String, Vec<String>>;

fn read_pack_mods(game_dir: &Path) -> PackMods {
    std::fs::read(game_dir.join("pack-mods.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_pack_mods(game_dir: &Path, mods: &PackMods) -> Result<()> {
    std::fs::create_dir_all(game_dir)?;
    let tmp = game_dir.join("pack-mods.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(mods)?)?;
    std::fs::rename(&tmp, game_dir.join("pack-mods.json"))?;
    Ok(())
}

fn add_index_mods(out: &mut PackMods, index: &Value) {
    for f in crate::modrinth::index_files(index) {
        if f.path.starts_with("mods/") && safe_rel(&f.path).is_ok() {
            out.entry(f.path).or_default().push(f.sha1.to_ascii_lowercase());
        }
    }
}

/// Os mods de um .mrpack: os do índice e os que vêm dentro dos overrides.
fn mods_in_pack(zip: &mut zip::ZipArchive<std::fs::File>, index: &Value) -> Result<PackMods> {
    let mut out = PackMods::new();
    add_index_mods(&mut out, index);
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        let Some(name) = f.enclosed_name() else { continue };
        if f.is_dir() {
            continue;
        }
        for prefix in ["overrides", "client-overrides"] {
            let Ok(rel) = name.strip_prefix(prefix) else { continue };
            let rel = rel.to_string_lossy().replace('\\', "/");
            if rel.starts_with("mods/") {
                let mut data = Vec::new();
                f.read_to_end(&mut data)?;
                out.entry(rel).or_default().push(hex_of(Algo::Sha1, &data));
            }
        }
    }
    Ok(out)
}

/// Instalações feitas antes de existir o `pack-mods.json`: monta o registro a partir do .mrpack guardado
/// cujo índice é o da instância. Tem que rodar antes de baixar o pack novo (o nome do arquivo pode repetir).
fn seed_pack_mods(game_dir: &Path, cache_dir: &Path) -> Result<()> {
    if game_dir.join("pack-mods.json").exists() {
        return Ok(());
    }
    let Ok(installed) = std::fs::read_to_string(game_dir.join("pack-index.json")) else { return Ok(()) };
    let index: Value = serde_json::from_str(&installed)?;
    for e in std::fs::read_dir(cache_dir).into_iter().flatten().flatten() {
        let Ok(mut zip) = std::fs::File::open(e.path()).map_err(anyhow::Error::from).and_then(|f| Ok(zip::ZipArchive::new(f)?)) else { continue };
        let mut text = String::new();
        let read = zip.by_name("modrinth.index.json").map(|mut f| f.read_to_string(&mut text));
        if matches!(read, Ok(Ok(_))) && text == installed {
            return write_pack_mods(game_dir, &mods_in_pack(&mut zip, &index)?);
        }
    }
    // sem o .mrpack antigo, o índice ainda cobre os mods baixados do Modrinth
    let mut mods = PackMods::new();
    add_index_mods(&mut mods, &index);
    write_pack_mods(game_dir, &mods)
}

/// Apaga os mods que eram do pack e não estão na versão nova, se o conteúdo ainda é o do pack.
fn remove_stale_mods(game_dir: &Path, owned: &PackMods, new: &PackMods) -> Result<()> {
    // no Windows e no macOS, `Foo.jar` e `foo.jar` são o mesmo arquivo
    let same = |a: &str, b: &str| if cfg!(any(windows, target_os = "macos")) { a.eq_ignore_ascii_case(b) } else { a == b };
    for (rel, hashes) in owned {
        if new.keys().any(|k| same(k, rel)) {
            continue;
        }
        let path = game_dir.join(safe_rel(rel)?);
        if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let data = std::fs::read(&path).with_context(|| format!("não consegui ler {}", path.display()))?;
        if hashes.contains(&hex_of(Algo::Sha1, &data)) {
            std::fs::remove_file(&path).with_context(|| format!("não consegui apagar {}", path.display()))?;
            println!("  removido (saiu do pack): {rel}");
        }
    }
    Ok(())
}

/// 2. Lê o index, baixa os mods e extrai overrides. Devolve (mc, fabric-loader).
async fn install_pack(
    client: &reqwest::Client,
    mrpack: &Path,
    game_dir: &Path,
) -> Result<(String, String)> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(mrpack)?)?;
    let index_text = {
        let mut s = String::new();
        zip.by_name("modrinth.index.json")
            .context("modrinth.index.json ausente")?
            .read_to_string(&mut s)?;
        s
    };
    let index: Value = serde_json::from_str(&index_text)?;
    let dep = |k: &str| -> Result<String> {
        index["dependencies"][k]
            .as_str()
            .map(String::from)
            .with_context(|| format!("o pack não declara '{k}' (só Fabric é suportado)"))
    };
    let (mc, loader) = (dep("minecraft")?, dep("fabric-loader")?);
    println!(
        "  pack: {} — Minecraft {mc}, Fabric {loader}",
        index["name"].as_str().unwrap_or("?")
    );

    let mut jobs = Vec::new();
    for f in index["files"].as_array().context("sem 'files'")? {
        if f["env"]["client"] == "unsupported" {
            continue;
        }
        let rel = safe_rel(f["path"].as_str().context("arquivo sem path")?)?;
        let urls: Vec<String> = f["downloads"]
            .as_array()
            .context("arquivo sem downloads")?
            .iter()
            .filter_map(|u| u.as_str())
            .filter(|u| host_allowed(u))
            .map(String::from)
            .collect();
        if urls.is_empty() {
            bail!("nenhuma URL permitida para {}", rel.display());
        }
        let hash = match (f["hashes"]["sha512"].as_str(), f["hashes"]["sha1"].as_str()) {
            (Some(h), _) => (Algo::Sha512, h.to_string()),
            (None, Some(h)) => (Algo::Sha1, h.to_string()),
            _ => bail!("{} sem hash", rel.display()),
        };
        jobs.push(Job { urls, dest: game_dir.join(rel), hash: Some(hash) });
    }
    // registra os mods novos ANTES de gravar qualquer um: se a instalação parar no meio, a próxima os conhece
    let new_mods = mods_in_pack(&mut zip, &index)?;
    let mut owned = read_pack_mods(game_dir);
    for (rel, hashes) in &new_mods {
        owned.entry(rel.clone()).or_default().extend(hashes.iter().cloned());
    }
    write_pack_mods(game_dir, &owned)?;
    ensure_all(client, "mods/arquivos do pack", jobs).await?;

    // overrides primeiro, client-overrides por cima
    let mut extracted = 0;
    for prefix in ["overrides", "client-overrides"] {
        for i in 0..zip.len() {
            let mut f = zip.by_index(i)?;
            let Some(name) = f.enclosed_name() else {
                bail!("entrada de zip insegura: {}", String::from_utf8_lossy(f.name_raw()));
            };
            let Ok(rel) = name.strip_prefix(prefix) else { continue };
            if f.is_dir() || rel.as_os_str().is_empty() {
                continue;
            }
            let dest = game_dir.join(rel);
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::io::copy(&mut f, &mut std::fs::File::create(&dest)?)?;
            extracted += 1;
        }
    }
    println!("  overrides extraídos: {extracted}");
    remove_stale_mods(game_dir, &owned, &new_mods)?;
    // cópia do índice na instância (depois dos overrides: um pack não pode sobrescrevê-la): a aba
    // Conteúdo lista os mods sem precisar do .mrpack nem da rede
    std::fs::create_dir_all(game_dir)?;
    std::fs::write(game_dir.join("pack-index.json"), &index_text)?;
    write_pack_mods(game_dir, &new_mods)?;
    Ok((mc, loader))
}


/// Cliente HTTP do launcher. `connect` limita DNS + conexão (sem internet o jogador recebe o erro em
/// segundos, não em minutos); `read` é o tempo máximo SEM chegar nenhum byte (downloads grandes seguem).
pub(crate) fn http_client_with(connect: std::time::Duration, read: std::time::Duration) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent(UA).connect_timeout(connect).read_timeout(read).build()?)
}

pub(crate) fn http_client() -> Result<reqwest::Client> {
    http_client_with(std::time::Duration::from_secs(10), std::time::Duration::from_secs(30))
}

/// Coletor de memória por versão do Java. O ZGC geracional limpa em paralelo com o jogo (menos travadinhas),
/// mas ocupa mais RAM. Antes do Java 21 ele não existe e a opção impediria o jogo de abrir; do 24 em diante é o padrão do ZGC.
fn gc_args(major: u32) -> &'static [&'static str] {
    match major {
        24.. => &["-XX:+UseZGC"],
        21.. => &["-XX:+UseZGC", "-XX:+ZGenerational"],
        // o jogo chama System.gc() ao carregar; sem isto cada chamada congela tudo por centenas de ms
        _ => &["-XX:+ExplicitGCInvokesConcurrent"],
    }
}

/// O que `prepare` recebe. `mc_override` escolhe a versão do pack para um Minecraft específico (só o
/// modo terminal usa); `reinstall` refaz a instalação mesmo com a instância pronta.
pub struct PrepareOpts<'a> {
    pub slug: &'a str,
    pub nick: &'a str,
    pub memory_gb: u32,
    pub java_override: &'a str,
    pub mc_override: Option<&'a str>,
    pub reinstall: bool,
    /// uuid da conta Microsoft em uso (jogo online); `None` = offline
    pub ms_uuid: Option<&'a str>,
}

/// Só instala se a instância não existe, se saiu outra versão do pack, se pediram outro Minecraft ou se
/// pediram reinstalar.
fn needs_install(info: Option<&crate::instance::InstanceInfo>, mc_override: Option<&str>, reinstall: bool, newest: Option<&str>) -> bool {
    info.is_none_or(|i| newest.is_some_and(|n| n != i.pack_version)) || mc_override.is_some() || reinstall
}

/// Versão do pack que o launcher deveria estar usando; `None` se o Modrinth não respondeu logo (joga a
/// instalada). O pack do servidor segue a versão mais nova; os outros só atualizam dentro do mesmo Minecraft.
async fn newest_version(slug: &str, mc: &str) -> Option<String> {
    use std::time::Duration;
    let client = http_client_with(Duration::from_secs(3), Duration::from_secs(5)).ok()?;
    let versions = tokio::time::timeout(Duration::from_secs(6), crate::modrinth::fetch_versions(&client, slug)).await.ok()?.ok()?;
    let v = if slug == crate::library::DEFAULT_SLUG {
        crate::modrinth::pick_version(&versions)
    } else {
        crate::modrinth::pick_version_for(&versions, mc)
    };
    Some(v?["version_number"].as_str()?.to_string())
}

/// `<base>/cache/mrpack/<slug>/<arquivo>`; o nome do arquivo vem do pack, então só o último trecho vale.
fn mrpack_cache_path(base: &Path, slug: &str, filename: &str) -> PathBuf {
    let name = Path::new(filename).file_name().map(|n| n.to_os_string()).unwrap_or_else(|| "pack.mrpack".into());
    base.join("cache").join("mrpack").join(slug).join(name)
}

/// Perfil do Fabric guardado em disco, para montar o comando sem rede.
fn fabric_profile_path(base: &Path, mc: &str, loader: &str) -> PathBuf {
    base.join("versions").join(mc).join(format!("fabric-loader-{loader}.json"))
}

/// JSON da versão do Minecraft: do disco se já existir e estiver legível; senão baixa.
async fn ensure_vanilla_json(client: &reqwest::Client, root: &Path, mc: &str) -> Result<Value> {
    let path = root.join("versions").join(mc).join(format!("{mc}.json"));
    if let Some(v) = fs::read(&path).await.ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
        return Ok(v);
    }
    let manifest = get_json(client, MC_MANIFEST).await?;
    let entry = manifest["versions"]
        .as_array()
        .and_then(|v| v.iter().find(|v| v["id"] == mc))
        .with_context(|| format!("Minecraft {mc} não existe no manifest"))?;
    let vurl = entry["url"].as_str().context("manifest sem url")?;
    ensure_file(client, &game_job(vurl.into(), path.clone(), entry["sha1"].as_str())?).await?;
    Ok(serde_json::from_slice(&fs::read(&path).await?)?)
}

/// Perfil do Fabric: do disco se já existir; senão baixa. O Fabric não manda o sha1 de todas as bibliotecas
/// (o loader vem sem): os que faltam são buscados no Maven e guardados no perfil, uma vez só.
async fn ensure_fabric_profile(client: &reqwest::Client, root: &Path, mc: &str, loader: &str) -> Result<Value> {
    let path = fabric_profile_path(root, mc, loader);
    let cached = fs::read(&path).await.ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let mut changed = cached.is_none();
    let mut v = match cached {
        Some(v) => v,
        None => get_json(client, &format!("https://meta.fabricmc.net/v2/versions/loader/{mc}/{loader}/profile/json")).await?,
    };
    for lib in v["libraries"].as_array_mut().into_iter().flatten() {
        if !lib["sha1"].is_null() {
            continue;
        }
        let (url, _) = fabric_lib_url(lib)?;
        game_job(url.clone(), PathBuf::new(), Some(&"0".repeat(40)))?; // confere o host antes de pedir o .sha1
        match maven_sha1(client, &url).await {
            Ok(h) => {
                lib["sha1"] = h.into();
                changed = true;
            }
            Err(e) => println!("  sem o sha1 de {url} por enquanto: {e:#}"),
        }
    }
    if changed {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).await?;
        }
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        fs::write(&tmp, serde_json::to_vec(&v)?).await?;
        fs::rename(&tmp, &path).await?;
    }
    Ok(v)
}

/// Instala o pack (precisa de rede): escolhe a versão, baixa o `.mrpack`, os mods e os overrides, lê o
/// JSON do Minecraft e grava o `instance.json` por ÚLTIMO (é ele que marca a instância como pronta).
async fn install_instance(
    client: &reqwest::Client,
    root: &Path,
    slug: &str,
    mc_override: Option<&str>,
    pin_version: Option<&str>,
) -> Result<crate::instance::InstanceInfo> {
    let versions = crate::modrinth::fetch_versions(client, slug).await?;
    let v = match mc_override {
        Some(mc) => crate::modrinth::pick_version_for(&versions, mc)
            .with_context(|| format!("o modpack não tem versão Fabric para Minecraft {mc}"))?,
        None => crate::modrinth::pick_version_pinned(&versions, pin_version)
            .context("este modpack não tem versão Fabric para Minecraft 1.19 ou mais novo")?,
    };
    let game_dir = crate::instance::instance_dir_in(root, slug);
    seed_pack_mods(&game_dir, &root.join("cache").join("mrpack").join(slug))?;
    let pack_version = v["version_number"].as_str().unwrap_or("?").to_string();
    let mrpack = download_mrpack(client, root, slug, v).await?;
    // a partir daqui os arquivos mudam: a instalação só volta a valer no fim
    let _ = std::fs::remove_file(game_dir.join("instance.json"));
    crate::mod_toggle::restore_in(&game_dir, read_pack_mods(&game_dir).keys())?;
    let (mc, loader) = install_pack(client, &mrpack, &game_dir).await?;
    safe_rel(&mc)?; // mc e loader viram nomes de pasta/arquivo: têm que ser um trecho só
    safe_rel(&loader)?;
    match mc_override {
        Some(want) if mc != want => bail!("o pack pede Minecraft {mc}, mas você pediu {want}"),
        None if !crate::modrinth::mc_supported(&mc) => bail!("o pack pede Minecraft {mc}, que ainda não é suportado"),
        _ => {}
    }
    let vanilla = ensure_vanilla_json(client, root, &mc).await?;
    let info = crate::instance::InstanceInfo {
        pack_version,
        mc,
        fabric_loader: loader,
        java_component: vanilla["javaVersion"]["component"].as_str().unwrap_or("jre-legacy").to_string(),
        java_major: vanilla["javaVersion"]["majorVersion"].as_u64().unwrap_or(8) as u32,
    };
    // um pack novo pode ter sobrescrito jars que o jogador tinha adicionado: tira do registro o que não é mais nosso
    let _ = crate::extra_mods::prune_in(root, slug);
    crate::mod_toggle::apply_in(root, slug)?;
    crate::instance::save_in(root, slug, &info)?;
    Ok(info)
}

pub struct Launch {
    pub args: Vec<String>,
    pub game_dir: PathBuf,
    /// Executável do Java a usar (caminho configurado, runtime da Mojang ou Java do sistema).
    pub java: String,
}

pub fn valid_nick(n: &str) -> bool {
    (3..=16).contains(&n.len()) && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Prepara o jogo e devolve o comando do Java.
/// - Pack ainda não instalado (ou `mc_override`/`reinstall`): baixa e instala (precisa de rede).
/// - Pack já instalado: pergunta ao Modrinth se saiu outra versão e, se saiu, atualiza. Sem resposta (offline),
///   monta o comando com o que está no disco.
/// `java_override` (do config) vence; vazio = o launcher baixa o Java certo da Mojang.
pub async fn prepare(o: &PrepareOpts<'_>) -> Result<Launch> {
    let (slug, nick) = (o.slug.to_string(), o.nick.to_string());
    if !valid_nick(&nick) {
        bail!("nick inválido (3–16 letras, números ou _)");
    }
    if !crate::library::valid_slug(&slug) {
        bail!("nome de modpack inválido: {slug:?} (use letras minúsculas, números, - e _)");
    }
    let (memory_gb, java_override) = (o.memory_gb, o.java_override);
    let root = crate::paths::data_dir();
    let (libs_dir, assets_dir) = (root.join("libraries"), root.join("assets"));
    let game_dir = crate::instance::instance_dir_in(&root, &slug);
    let client = http_client()?;

    let existing = crate::instance::load_in(&root, &slug);
    let existing_version = existing.as_ref().map(|i| i.pack_version.clone());
    let newest = match &existing {
        Some(i) if o.mc_override.is_none() && !o.reinstall => {
            set_stage(1, "Procurando atualização do modpack");
            newest_version(&slug, &i.mc).await
        }
        _ => None,
    };
    let installed = if needs_install(existing.as_ref(), o.mc_override, o.reinstall, newest.as_deref()) { None } else { existing };
    let pin = if o.reinstall { existing_version } else { newest };
    let info = match installed {
        Some(info) => {
            println!("[1/5] Modpack '{slug}' já instalado");
            set_stage(1, "Modpack instalado");
            info
        }
        None => {
            println!("[1/5] Modpack '{slug}' no Modrinth");
            set_stage(1, "Verificando o modpack");
            install_instance(&client, &root, &slug, o.mc_override, pin.as_deref())
                .await
                .with_context(|| format!("não consegui instalar o modpack '{slug}' (sem internet?)"))?
        }
    };
    let (mc, loader) = (info.mc.clone(), info.fabric_loader.clone());

    println!("[2/5] Minecraft {mc}");
    set_stage(2, "Conferindo os arquivos do jogo"); // vira "Baixando…" se algum arquivo faltar
    let vanilla = ensure_vanilla_json(&client, &root, &mc).await?;
    let component = vanilla["javaVersion"]["component"].as_str().unwrap_or("jre-legacy").to_string();
    let major = vanilla["javaVersion"]["majorVersion"].as_u64().unwrap_or(8) as u32;
    println!("  Java necessário: {major} ({component})");

    let client_jar = root.join("versions").join(&mc).join(format!("{mc}.jar"));
    let dl = &vanilla["downloads"]["client"];
    let mut jobs = vec![game_job(dl["url"].as_str().context("sem client url")?.into(), client_jar.clone(), dl["sha1"].as_str())?];
    let mut classpath: Vec<(String, PathBuf)> = Vec::new();
    for lib in vanilla["libraries"].as_array().context("sem libraries")? {
        if !rules_allow(lib.get("rules")) {
            continue;
        }
        let Some(art) = lib["downloads"].get("artifact") else { continue };
        let dest = libs_dir.join(safe_rel(art["path"].as_str().context("lib sem path")?)?);
        jobs.push(game_job(art["url"].as_str().context("lib sem url")?.into(), dest.clone(), art["sha1"].as_str())?);
        push_lib(&mut classpath, lib_key(lib["name"].as_str().unwrap_or("")), dest);
    }
    ensure_all_in(&client, "jar + bibliotecas", jobs, (0.0, 0.2)).await?; // os assets são a maior parte

    let ai = &vanilla["assetIndex"];
    let ai_id = ai["id"].as_str().context("sem assetIndex")?;
    let ai_path = assets_dir.join("indexes").join(format!("{ai_id}.json"));
    ensure_file(&client, &game_job(ai["url"].as_str().context("assetIndex sem url")?.into(), ai_path.clone(), ai["sha1"].as_str())?).await?;
    let ai_json: Value = serde_json::from_slice(&fs::read(&ai_path).await?)?;
    let mut seen = std::collections::HashSet::new();
    let mut jobs = Vec::new();
    for obj in ai_json["objects"].as_object().context("assets sem objects")?.values() {
        let h = obj["hash"].as_str().context("asset sem hash")?;
        if h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit()) && seen.insert(h.to_string()) {
            jobs.push(Job {
                urls: vec![format!("{ASSET_BASE}/{}/{h}", &h[..2])],
                dest: assets_dir.join("objects").join(&h[..2]).join(h),
                hash: Some((Algo::Sha1, h.into())),
            });
        }
    }
    ensure_all_in(&client, "assets", jobs, (0.2, 1.0)).await?;

    println!("[3/5] Java");
    set_stage(3, "Baixando o Java");
    let runtime = if java_override.trim().is_empty() && crate::java_runtime::supported_here() {
        Some(crate::java_runtime::ensure_runtime(&client, &component).await?)
    } else {
        None
    };
    let java = crate::java_runtime::choose_java(java_override, runtime, || system_java(major));
    println!("  Java: {java}");

    println!("[4/5] Fabric loader {loader}");
    set_stage(4, "Instalando o Fabric");
    let fabric = ensure_fabric_profile(&client, &root, &mc, &loader).await?;
    let mut jobs = Vec::new();
    for lib in fabric["libraries"].as_array().context("fabric sem libraries")? {
        let job = fabric_job(lib, &libs_dir)?;
        push_lib(&mut classpath, lib_key(lib["name"].as_str().unwrap_or("")), job.dest.clone());
        jobs.push(job);
    }
    ensure_all(&client, "bibliotecas do Fabric", jobs).await?;

    println!("[5/5] Montando o comando");
    set_stage(5, "Preparando o jogo");
    let natives = root.join("natives").join(&mc);
    std::fs::create_dir_all(&natives)?;
    let sep = if cfg!(windows) { ";" } else { ":" };
    let mut cp: Vec<String> = classpath.iter().map(|(_, p)| p.display().to_string()).collect();
    cp.push(client_jar.display().to_string());
    let (auth_name, auth_uuid, auth_token, user_type) = match o.ms_uuid {
        Some(u) => {
            let s = crate::msauth::session(&client, u).await?;
            (s.name, s.uuid, s.token, "msa")
        }
        None => (nick.clone(), offline_uuid(&nick), "0".to_string(), "legacy"),
    };
    let vars: HashMap<&str, String> = HashMap::from([
        ("auth_player_name", auth_name),
        ("version_name", mc.clone()),
        ("game_directory", game_dir.display().to_string()),
        ("assets_root", assets_dir.display().to_string()),
        ("assets_index_name", ai_id.to_string()),
        ("auth_uuid", auth_uuid),
        ("auth_access_token", auth_token),
        ("clientid", "0".into()),
        ("auth_xuid", "0".into()),
        ("user_type", user_type.into()),
        ("version_type", "Phalanx".into()),
        ("natives_directory", natives.display().to_string()),
        ("launcher_name", "phalanx-launcher".into()),
        ("launcher_version", crate::update::VERSION.into()),
        ("classpath", cp.join(sep)),
        ("classpath_separator", sep.into()),
        ("library_directory", libs_dir.display().to_string()),
    ]);
    let main_class = fabric["mainClass"].as_str().context("fabric sem mainClass")?;
    let mut cmd_args = vec![format!("-Xmx{}G", memory_gb.clamp(1, 64))];
    cmd_args.extend(gc_args(major).iter().map(|a| a.to_string()));
    cmd_args.extend(expand_args(vanilla["arguments"].get("jvm"), &vars));
    cmd_args.extend(expand_args(fabric["arguments"].get("jvm"), &vars));
    cmd_args.push(main_class.into());
    cmd_args.extend(expand_args(vanilla["arguments"].get("game"), &vars));
    cmd_args.extend(expand_args(fabric["arguments"].get("game"), &vars));

    Ok(Launch { args: cmd_args, game_dir, java })
}

/// Java do sistema para o `major` pedido: variável `JAVA`, depois `/usr/lib/jvm/java-<major>-*`,
/// por último `java` no PATH. Só é consultado quando não há caminho configurado nem runtime da Mojang.
fn system_java(major: u32) -> String {
    if let Ok(j) = std::env::var("JAVA") {
        return j;
    }
    if let Ok(rd) = std::fs::read_dir("/usr/lib/jvm") {
        let prefix = format!("java-{major}-");
        for e in rd.flatten() {
            let p = e.path().join("bin/java");
            if e.file_name().to_string_lossy().starts_with(&prefix) && p.exists() {
                return p.display().to_string();
            }
        }
    }
    "java".into()
}

/// Pedido da interface para matar o jogo aberto.
pub static STOP_GAME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Espera o processo terminar; se `stop` for ligado, mata o processo.
fn wait_or_kill(child: &mut std::process::Child, stop: &std::sync::atomic::AtomicBool) -> std::io::Result<std::process::ExitStatus> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            child.kill()?;
            return child.wait();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Abre o jogo com `l.java` e espera ele fechar (ou `STOP_GAME`). `log` redireciona a saída do jogo para um arquivo.
pub fn run_game(l: &Launch, log: Option<&Path>) -> Result<std::process::ExitStatus> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(&l.java);
    cmd.args(&l.args).current_dir(&l.game_dir);
    if let Some(p) = log {
        let f = std::fs::File::create(p)?;
        cmd.stdout(Stdio::from(f.try_clone()?)).stderr(Stdio::from(f));
        // a saída vai para o arquivo: o java.exe não precisa (nem deve) abrir um terminal
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.spawn()
        .and_then(|mut child| wait_or_kill(&mut child, &STOP_GAME))
        .with_context(|| format!("não consegui executar '{}' (o Java está acessível?)", l.java))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> crate::instance::InstanceInfo {
        crate::instance::InstanceInfo {
            pack_version: "1.0.0".into(), mc: "1.21.4".into(), fabric_loader: "0.19.3".into(),
            java_component: "java-runtime-delta".into(), java_major: 21,
        }
    }

    /// Sem limite de tempo, "Instalar" ficava pendurado minutos num Wi-Fi sem internet (o DNS demora a desistir).
    /// 192.0.2.1 (TEST-NET-1) é um endereço que ninguém responde: a conexão tem que falhar logo.
    #[tokio::test]
    async fn http_client_gives_up_on_a_dead_host_quickly() {
        let client = http_client_with(std::time::Duration::from_millis(300), std::time::Duration::from_secs(5)).unwrap();
        let t0 = std::time::Instant::now();
        let r = tokio::time::timeout(std::time::Duration::from_secs(4), client.get("http://192.0.2.1:81/").send()).await;
        assert!(r.is_ok(), "o cliente ficou pendurado (sem limite de tempo de conexão)");
        assert!(r.unwrap().is_err());
        assert!(t0.elapsed() < std::time::Duration::from_secs(4));
    }

    #[cfg(unix)]
    #[test]
    fn wait_or_kill_kills_when_asked() {
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let t0 = std::time::Instant::now();
        let status = wait_or_kill(&mut child, &std::sync::atomic::AtomicBool::new(true)).unwrap();
        assert!(!status.success());
        assert!(t0.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn rules_follow_the_operating_system() {
        let only = |os: &str| serde_json::json!([{"action": "allow", "os": {"name": os}}]);
        for os in ["linux", "windows", "osx"] {
            assert!(rules_allow_on(Some(&only(os)), os));
        }
        assert!(!rules_allow_on(Some(&only("linux")), "windows"));
        assert!(!rules_allow_on(Some(&only("windows")), "osx"));
        assert!(!rules_allow_on(Some(&serde_json::json!([{"action": "allow", "os": {"arch": "x86"}}])), "linux"));
    }

    #[test]
    fn gc_args_only_use_options_the_java_knows() {
        assert_eq!(gc_args(17), ["-XX:+ExplicitGCInvokesConcurrent"]);
        assert_eq!(gc_args(21), ["-XX:+UseZGC", "-XX:+ZGenerational"]);
        assert_eq!(gc_args(25), ["-XX:+UseZGC"]);
    }

    #[test]
    fn needs_install_table() {
        let i = info();
        assert!(needs_install(None, None, false, None), "nunca instalado");
        assert!(!needs_install(Some(&i), None, false, None), "instalado e sem resposta do Modrinth: joga offline");
        assert!(!needs_install(Some(&i), None, false, Some("1.0.0")), "já está na versão mais nova");
        assert!(needs_install(Some(&i), None, false, Some("1.0.1")), "saiu versão nova do pack");
        assert!(needs_install(Some(&i), Some("1.20.1"), false, None), "--mc força a instalação");
        assert!(needs_install(Some(&i), None, true, None), "Reinstalar");
    }

    /// Um .mrpack de mentira: `files` vai no índice e `overrides` são (nome no zip, conteúdo).
    fn fake_pack(path: &Path, files: &[(&str, &[u8])], overrides: &[(&str, &[u8])]) {
        use std::io::Write;
        let files: Vec<Value> = files
            .iter()
            .map(|(p, b)| serde_json::json!({"path": p, "downloads": ["https://cdn.modrinth.com/x"], "hashes": {"sha1": hex_of(Algo::Sha1, b)}}))
            .collect();
        let index = serde_json::json!({"dependencies": {"minecraft": "1.21.4", "fabric-loader": "0.19.3"}, "files": files});
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("modrinth.index.json", o).unwrap();
        z.write_all(index.to_string().as_bytes()).unwrap();
        for (name, b) in overrides {
            z.start_file(*name, o).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
    }

    fn put(dir: &Path, rel: &str, b: &[u8]) {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::write(dir.join(rel), b).unwrap();
    }

    #[tokio::test]
    async fn update_removes_old_override_mods_and_nothing_else() {
        let d = tempfile::tempdir().unwrap();
        let (game, c) = (d.path().join("inst"), http_client().unwrap());
        fake_pack(&d.path().join("1"), &[], &[
            ("overrides/mods/sodium-1.jar", b"s1"),
            ("overrides/mods/editado.jar", b"do pack"),
            ("overrides/config/velho.toml", b"cfg"),
        ]);
        install_pack(&c, &d.path().join("1"), &game).await.unwrap();
        put(&game, "mods/do-jogador.jar", b"meu");
        put(&game, "mods/editado.jar", b"trocado pelo jogador");
        fake_pack(&d.path().join("2"), &[], &[("overrides/mods/sodium-2.jar", b"s2")]);
        install_pack(&c, &d.path().join("2"), &game).await.unwrap();
        assert!(!game.join("mods/sodium-1.jar").exists(), "o mod da versão antiga tem que sair");
        assert!(game.join("mods/sodium-2.jar").exists());
        assert!(game.join("mods/do-jogador.jar").exists(), "mod posto pelo jogador fica");
        assert!(game.join("mods/editado.jar").exists(), "arquivo com conteúdo diferente do pack não é nosso");
        assert!(game.join("config/velho.toml").exists(), "a limpeza é só em mods/");
    }

    #[tokio::test]
    async fn update_removes_a_mod_dropped_from_the_index() {
        let d = tempfile::tempdir().unwrap();
        let (game, c) = (d.path().join("inst"), http_client().unwrap());
        // já no disco com o hash certo: o ensure_file não usa a rede
        put(&game, "mods/fica.jar", b"fica");
        put(&game, "mods/sai.jar", b"sai");
        fake_pack(&d.path().join("1"), &[("mods/fica.jar", b"fica"), ("mods/sai.jar", b"sai")], &[]);
        install_pack(&c, &d.path().join("1"), &game).await.unwrap();
        fake_pack(&d.path().join("2"), &[("mods/fica.jar", b"fica")], &[]);
        install_pack(&c, &d.path().join("2"), &game).await.unwrap();
        assert!(game.join("mods/fica.jar").exists());
        assert!(!game.join("mods/sai.jar").exists());
    }

    /// Quem instalou com um launcher antigo não tem o registro: ele sai do .mrpack guardado no cache.
    #[tokio::test]
    async fn update_from_an_old_launcher_install_uses_the_cached_mrpack() {
        let d = tempfile::tempdir().unwrap();
        let (game, cache, c) = (d.path().join("inst"), d.path().join("cache"), http_client().unwrap());
        std::fs::create_dir_all(&cache).unwrap();
        fake_pack(&cache.join("v1.mrpack"), &[], &[("overrides/mods/sodium-1.jar", b"s1")]);
        install_pack(&c, &cache.join("v1.mrpack"), &game).await.unwrap();
        let _ = std::fs::remove_file(game.join("pack-mods.json"));
        seed_pack_mods(&game, &cache).unwrap();
        fake_pack(&cache.join("v2.mrpack"), &[], &[("overrides/mods/sodium-2.jar", b"s2")]);
        install_pack(&c, &cache.join("v2.mrpack"), &game).await.unwrap();
        assert!(!game.join("mods/sodium-1.jar").exists());
        assert!(game.join("mods/sodium-2.jar").exists());
    }

    /// O mesmo que `install_instance` faz com os mods desligados, numa atualização do pack.
    #[tokio::test]
    async fn mod_choices_survive_a_pack_update() {
        use crate::mod_toggle::{apply_in, restore_in, set_in, tests::jar};
        let d = tempfile::tempdir().unwrap();
        let (game, c) = (d.path().join("instances/pack"), http_client().unwrap());
        let (a1, a2) = (jar(r#"{"id":"a","version":"1"}"#), jar(r#"{"id":"a","version":"2"}"#));
        let (fixo, opcional) = (jar(r#"{"id":"fixo"}"#), jar(r#"{"id":"opcional"}"#));
        // já no disco com o hash certo: o ensure_file não usa a rede
        put(&game, "mods/fixo.jar", &fixo);
        fake_pack(&d.path().join("1"), &[("mods/fixo.jar", &fixo)], &[
            ("overrides/mods/a-1.jar", &a1),
            ("overrides/mods/opcional.jar.disabled", &opcional),
        ]);
        install_pack(&c, &d.path().join("1"), &game).await.unwrap();
        let ch = |id: &str, file: &str, on| (id.to_string(), file.to_string(), on);
        set_in(d.path(), "pack", &[ch("a", "a-1.jar", false), ch("fixo", "fixo.jar", false), ch("opcional", "opcional.jar", true)]).unwrap();

        fake_pack(&d.path().join("2"), &[("mods/fixo.jar", &fixo)], &[
            ("overrides/mods/a-2.jar", &a2),
            ("overrides/mods/opcional.jar.disabled", &opcional),
        ]);
        restore_in(&game, read_pack_mods(&game).keys()).unwrap();
        install_pack(&c, &d.path().join("2"), &game).await.unwrap();
        apply_in(d.path(), "pack").unwrap();

        let mut names: Vec<String> = std::fs::read_dir(game.join("mods")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["a-2.jar.disabled", "fixo.jar.disabled", "opcional.jar"]);
    }

    #[test]
    fn game_job_requires_https_an_allowed_host_and_a_sha1() {
        let h = "354dfaa02d0552e11867f85dff7cdbfaf813ba3e";
        let ok = |url: &str, sha1: Option<&str>| game_job(url.into(), "x".into(), sha1).is_ok();
        for url in [
            "https://libraries.minecraft.net/a.jar",
            "https://maven.fabricmc.net/a.jar",
            "https://piston-data.mojang.com/a.jar",
            "https://piston-meta.mojang.com/a.json",
        ] {
            assert!(ok(url, Some(h)), "{url}");
        }
        for url in [
            "http://maven.fabricmc.net/a.jar",
            "https://evil.com/a.jar",
            "https://maven.fabricmc.net.evil.com/a.jar",
            "https://maven.fabricmc.net@evil.com/a.jar",
        ] {
            assert!(!ok(url, Some(h)), "{url}");
        }
        assert!(!ok("https://maven.fabricmc.net/a.jar", None), "sem sha1");
        assert!(!ok("https://maven.fabricmc.net/a.jar", Some("")), "sha1 vazio");
        assert!(!ok("https://maven.fabricmc.net/a.jar", Some("<html>")), "sha1 que não é sha1");
    }

    #[tokio::test]
    async fn maven_sha1_comes_from_the_file_next_to_the_jar() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else { break };
                let mut buf = [0u8; 1024];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let body = if buf[..n].starts_with(b"GET /bom.jar.sha1 ") {
                    "354DFAA02D0552E11867F85DFF7CDBFAF813BA3E  bom.jar\n"
                } else {
                    "<html>ops</html>"
                };
                let r = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = s.write_all(r.as_bytes()).await;
            }
        });
        let c = http_client().unwrap();
        assert_eq!(maven_sha1(&c, &format!("{base}/bom.jar")).await.unwrap(), "354dfaa02d0552e11867f85dff7cdbfaf813ba3e");
        assert!(maven_sha1(&c, &format!("{base}/ruim.jar")).await.is_err());
    }

    #[test]
    fn fabric_library_without_sha1_is_only_accepted_if_already_on_disk() {
        let d = tempfile::tempdir().unwrap();
        let lib = serde_json::json!({"name": "net.fabricmc:fabric-loader:0.19.3", "url": "https://maven.fabricmc.net/"});
        assert!(fabric_job(&lib, d.path()).is_err(), "não baixa jar sem hash");
        put(d.path(), "net/fabricmc/fabric-loader/0.19.3/fabric-loader-0.19.3.jar", b"jar");
        assert!(fabric_job(&lib, d.path()).unwrap().hash.is_none(), "offline, com o jar já instalado, o jogo abre");
        let mut with = lib.clone();
        with["sha1"] = "354dfaa02d0552e11867f85dff7cdbfaf813ba3e".into();
        assert!(fabric_job(&with, d.path()).unwrap().hash.is_some());
    }

    #[test]
    fn mrpack_cache_path_is_per_slug() {
        let b = Path::new("/d");
        assert_ne!(mrpack_cache_path(b, "pack-a", "RP.mrpack"), mrpack_cache_path(b, "pack-b", "RP.mrpack"));
        let evil = mrpack_cache_path(b, "a-pack", "../../x.mrpack");
        assert!(evil.starts_with(b) && evil.ends_with("x.mrpack"), "nome de arquivo malicioso não pode escapar: {evil:?}");
        assert!(mrpack_cache_path(b, "a-pack", "..").ends_with("pack.mrpack"), "nome sem arquivo usa um padrão");
    }

    #[test]
    fn fabric_profile_path_is_per_version_and_loader() {
        let b = Path::new("/d");
        let p = fabric_profile_path(b, "1.21.4", "0.19.3");
        assert!(p.starts_with(b.join("versions")));
        assert_ne!(p, fabric_profile_path(b, "1.20.1", "0.19.3"));
        assert_ne!(p, fabric_profile_path(b, "1.21.4", "0.18.0"));
    }

    #[test]
    fn java_stage_comes_after_the_minecraft_downloads() {
        // a etapa "Baixando o Java" não pode engolir o download do jar/bibliotecas/assets do Minecraft
        let src = include_str!("launcher.rs");
        let java = src.find("set_stage(3, \"Baixando o Java\")").expect("etapa do Java");
        let assets = src.find("ensure_all_in(&client, \"assets\"").expect("download dos assets");
        let fabric = src.find("set_stage(4, \"Instalando o Fabric\")").expect("etapa do Fabric");
        assert!(assets < java, "a etapa do Java começa antes de os assets terminarem de baixar");
        assert!(java < fabric, "a etapa do Java tem que vir antes da do Fabric");
    }

    #[test]
    fn overall_progress_spans_five_stages() {
        let p = |stage, sub| Progress { stage, text: String::new(), sub };
        assert_eq!(overall_progress(&p(3, 0.5)), 0.5);
        assert_eq!(overall_progress(&p(0, 0.0)), 0.0); // etapa 0 conta como o início da 1
        assert_eq!(overall_progress(&p(5, 1.0)), 1.0);
        assert_eq!(overall_progress(&p(1, 0.0)), 0.0);
    }
}
