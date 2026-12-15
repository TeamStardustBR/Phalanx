//! Lógica do launcher (sem interface).
//!
//! Uso: phalanx-launcher <slug-do-modpack> [nick] [--dry]
//!
//! Fluxo: Modrinth (.mrpack) -> Minecraft vanilla -> perfil Fabric -> java.
//! Linux, Windows e macOS, só login offline. Tudo fica na pasta de dados (ver `paths`).
use anyhow::{Context, Result, anyhow, bail};
use futures::{StreamExt, stream};
use md5::Md5;
use serde_json::Value;
use sha1::Sha1;
use sha2::{Digest, Sha512};
use std::{
    collections::HashMap,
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
    let total = jobs.len();
    println!("  {label}: {total} arquivo(s)");
    set_sub(0.0);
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
        set_sub(done as f32 / total.max(1) as f32);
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
        hash: f["hashes"]["sha512"]
            .as_str()
            .map(|h| (Algo::Sha512, h.to_string())),
    };
    ensure_file(client, &job).await?;
    Ok(dest)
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
    // cópia do índice na instância (depois dos overrides: um pack não pode sobrescrevê-la): a aba
    // Conteúdo lista os mods sem precisar do .mrpack nem da rede
    std::fs::create_dir_all(game_dir)?;
    std::fs::write(game_dir.join("pack-index.json"), &index_text)?;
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

/// O que `prepare` recebe. `mc_override` escolhe a versão do pack para um Minecraft específico (só o
/// modo terminal usa); `reinstall` refaz a instalação mesmo com a instância pronta.
pub struct PrepareOpts<'a> {
    pub slug: &'a str,
    pub nick: &'a str,
    pub memory_gb: u32,
    pub java_override: &'a str,
    pub mc_override: Option<&'a str>,
    pub reinstall: bool,
}

/// Só instala (usa a rede) se a instância não existe, se pediram outro Minecraft ou se pediram reinstalar.
fn needs_install(info: Option<&crate::instance::InstanceInfo>, mc_override: Option<&str>, reinstall: bool) -> bool {
    info.is_none() || mc_override.is_some() || reinstall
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
    ensure_file(
        client,
        &Job {
            urls: vec![vurl.into()],
            dest: path.clone(),
            hash: entry["sha1"].as_str().map(|h| (Algo::Sha1, h.into())),
        },
    )
    .await?;
    Ok(serde_json::from_slice(&fs::read(&path).await?)?)
}

/// Perfil do Fabric: do disco se já existir; senão baixa e guarda.
async fn ensure_fabric_profile(client: &reqwest::Client, root: &Path, mc: &str, loader: &str) -> Result<Value> {
    let path = fabric_profile_path(root, mc, loader);
    if let Some(v) = fs::read(&path).await.ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
        return Ok(v);
    }
    let v = get_json(client, &format!("https://meta.fabricmc.net/v2/versions/loader/{mc}/{loader}/profile/json")).await?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).await?;
    }
    let mut tmp = path.clone().into_os_string();
    tmp.push(".tmp");
    fs::write(&tmp, serde_json::to_vec(&v)?).await?;
    fs::rename(&tmp, &path).await?;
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
    // a instalação passa a valer só no fim: se esta falhar no meio, a próxima tentativa instala do zero
    let _ = std::fs::remove_file(crate::instance::instance_dir_in(root, slug).join("instance.json"));
    let pack_version = v["version_number"].as_str().unwrap_or("?").to_string();
    let mrpack = download_mrpack(client, root, slug, v).await?;
    let (mc, loader) = install_pack(client, &mrpack, &crate::instance::instance_dir_in(root, slug)).await?;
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
/// - Pack já instalado: monta o comando sem consultar o Modrinth nem a Mojang (só usa a rede se faltar algo).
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
    let installed = if needs_install(existing.as_ref(), o.mc_override, o.reinstall) { None } else { existing };
    let info = match installed {
        Some(info) => {
            println!("[1/5] Modpack '{slug}' já instalado (sem rede)");
            set_stage(1, "Modpack instalado");
            info
        }
        None => {
            println!("[1/5] Modpack '{slug}' no Modrinth");
            set_stage(1, "Verificando o modpack");
            install_instance(&client, &root, &slug, o.mc_override, o.reinstall.then(|| existing_version.as_deref()).flatten())
                .await
                .with_context(|| format!("não consegui instalar o modpack '{slug}' (sem internet?)"))?
        }
    };
    let (mc, loader) = (info.mc.clone(), info.fabric_loader.clone());

    println!("[2/5] Minecraft {mc}");
    set_stage(2, "Baixando o Minecraft");
    let vanilla = ensure_vanilla_json(&client, &root, &mc).await?;
    let component = vanilla["javaVersion"]["component"].as_str().unwrap_or("jre-legacy").to_string();
    let major = vanilla["javaVersion"]["majorVersion"].as_u64().unwrap_or(8) as u32;
    println!("  Java necessário: {major} ({component})");

    let client_jar = root.join("versions").join(&mc).join(format!("{mc}.jar"));
    let dl = &vanilla["downloads"]["client"];
    let mut jobs = vec![Job {
        urls: vec![dl["url"].as_str().context("sem client url")?.into()],
        dest: client_jar.clone(),
        hash: dl["sha1"].as_str().map(|h| (Algo::Sha1, h.into())),
    }];
    let mut classpath: Vec<(String, PathBuf)> = Vec::new();
    for lib in vanilla["libraries"].as_array().context("sem libraries")? {
        if !rules_allow(lib.get("rules")) {
            continue;
        }
        let Some(art) = lib["downloads"].get("artifact") else { continue };
        let dest = libs_dir.join(safe_rel(art["path"].as_str().context("lib sem path")?)?);
        jobs.push(Job {
            urls: vec![art["url"].as_str().context("lib sem url")?.into()],
            dest: dest.clone(),
            hash: art["sha1"].as_str().map(|h| (Algo::Sha1, h.into())),
        });
        push_lib(&mut classpath, lib_key(lib["name"].as_str().unwrap_or("")), dest);
    }
    ensure_all(&client, "jar + bibliotecas", jobs).await?;

    let ai = &vanilla["assetIndex"];
    let ai_id = ai["id"].as_str().context("sem assetIndex")?;
    let ai_path = assets_dir.join("indexes").join(format!("{ai_id}.json"));
    ensure_file(
        &client,
        &Job {
            urls: vec![ai["url"].as_str().context("assetIndex sem url")?.into()],
            dest: ai_path.clone(),
            hash: ai["sha1"].as_str().map(|h| (Algo::Sha1, h.into())),
        },
    )
    .await?;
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
    ensure_all(&client, "assets", jobs).await?;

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
        let name = lib["name"].as_str().context("lib sem name")?;
        let rel = maven_path(name)?;
        let base = lib["url"].as_str().unwrap_or("https://maven.fabricmc.net/");
        let dest = libs_dir.join(safe_rel(&rel)?);
        jobs.push(Job {
            urls: vec![format!("{}/{rel}", base.trim_end_matches('/'))],
            dest: dest.clone(),
            hash: lib["sha1"].as_str().map(|h| (Algo::Sha1, h.into())),
        });
        push_lib(&mut classpath, lib_key(name), dest);
    }
    ensure_all(&client, "bibliotecas do Fabric", jobs).await?;

    println!("[5/5] Montando o comando");
    set_stage(5, "Preparando o jogo");
    let natives = root.join("natives").join(&mc);
    std::fs::create_dir_all(&natives)?;
    let sep = if cfg!(windows) { ";" } else { ":" };
    let mut cp: Vec<String> = classpath.iter().map(|(_, p)| p.display().to_string()).collect();
    cp.push(client_jar.display().to_string());
    let vars: HashMap<&str, String> = HashMap::from([
        ("auth_player_name", nick.clone()),
        ("version_name", mc.clone()),
        ("game_directory", game_dir.display().to_string()),
        ("assets_root", assets_dir.display().to_string()),
        ("assets_index_name", ai_id.to_string()),
        ("auth_uuid", offline_uuid(&nick)),
        ("auth_access_token", "0".into()),
        ("clientid", "0".into()),
        ("auth_xuid", "0".into()),
        ("user_type", "legacy".into()),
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
    fn needs_install_table() {
        let i = info();
        assert!(needs_install(None, None, false), "nunca instalado");
        assert!(!needs_install(Some(&i), None, false), "instalado: sem rede");
        assert!(needs_install(Some(&i), Some("1.20.1"), false), "--mc força a instalação");
        assert!(needs_install(Some(&i), None, true), "Reinstalar");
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
        let assets = src.find("ensure_all(&client, \"assets\"").expect("download dos assets");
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
