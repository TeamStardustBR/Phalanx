//! Modrinth: o que o jogador digita, compatibilidade de um modpack e escolha da versão a instalar.
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputError {
    Empty,
    OtherSite,
    NotAModpackUrl,
    Invalid,
}

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            InputError::Empty => "cole o link ou o nome (slug) do modpack no Modrinth",
            InputError::OtherSite => "só aceito links do modrinth.com",
            InputError::NotAModpackUrl => "isso é um mod ou outro tipo de projeto, não um modpack",
            InputError::Invalid => "não entendi: use o link do modpack no Modrinth ou o nome dele (letras minúsculas, números, - e _)",
        })
    }
}

/// Extrai o slug (ou ID) do que o jogador digitou: um link `modrinth.com/modpack/<slug>` ou
/// `/project/<slug>`, ou o próprio slug. Nunca devolve nada que não passe em `valid_slug`, e nunca
/// aproveita outra parte do texto (o resto do link é ignorado).
pub fn parse_input(input: &str) -> Result<String, InputError> {
    let t = input.trim();
    if t.is_empty() {
        return Err(InputError::Empty);
    }
    let first = t.split('/').next().unwrap_or("");
    let is_url = t.starts_with("http://") || t.starts_with("https://") || (t.contains('/') && first.contains('.'));
    let candidate = if is_url {
        let full = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
        let url = reqwest::Url::parse(&full).map_err(|_| InputError::Invalid)?;
        if !matches!(url.host_str(), Some("modrinth.com" | "www.modrinth.com")) {
            return Err(InputError::OtherSite);
        }
        let mut seg = url.path_segments().map(|s| s.filter(|x| !x.is_empty())).ok_or(InputError::Invalid)?;
        match seg.next() {
            Some("modpack" | "project") => seg.next().ok_or(InputError::Invalid)?.to_string(),
            Some("mod" | "plugin" | "datapack" | "resourcepack" | "shader" | "server") => return Err(InputError::NotAModpackUrl),
            _ => return Err(InputError::Invalid),
        }
    } else {
        t.to_string()
    };
    let slug = candidate.to_ascii_lowercase();
    if crate::library::valid_slug(&slug) { Ok(slug) } else { Err(InputError::Invalid) }
}

/// Minecraft suportado: `1.19` ou mais novo, e as versões `26.x` em diante. Qualquer coisa que
/// não seja só números separados por ponto (`1.19-pre1`, vazio) não é suportada.
pub fn mc_supported(v: &str) -> bool {
    let parts: Option<Vec<u32>> = v.split('.').map(|p| p.parse().ok()).collect();
    match parts.as_deref() {
        Some([first, ..]) if *first >= 26 => true,
        Some([1, minor, ..]) => *minor >= 19,
        _ => false,
    }
}

/// O que o launcher precisa saber de um projeto do Modrinth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectMeta {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub project_type: String,
    pub loaders: Vec<String>,
}

impl ProjectMeta {
    /// Lê a resposta de `GET /v2/project/<slug>`; `None` se faltar id, slug ou título.
    pub fn from_json(v: &Value) -> Option<ProjectMeta> {
        let text = |k: &str| v[k].as_str().map(str::to_string);
        Some(ProjectMeta {
            id: text("id")?,
            slug: text("slug")?,
            title: text("title")?,
            description: text("description").unwrap_or_default(),
            icon_url: text("icon_url"),
            project_type: text("project_type").unwrap_or_default(),
            loaders: v["loaders"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        })
    }
}

/// A versão do pack a instalar: das mais novas para as mais antigas (a ordem da API), a primeira
/// `release` Fabric com Minecraft suportado; se não houver nenhuma release, a mais nova de qualquer tipo.
pub fn pick_version(versions: &Value) -> Option<&Value> {
    pick_where(versions, &mc_supported)
}

/// Para reinstalar: a versão do pack que já está instalada (se o Modrinth ainda a tem e ela serve);
/// senão a mais nova suportada. Reinstalar é consertar, não atualizar.
pub fn pick_version_pinned<'a>(versions: &'a Value, installed: Option<&str>) -> Option<&'a Value> {
    installed
        .and_then(|want| {
            versions.as_array()?.iter().find(|v| {
                v["version_number"].as_str() == Some(want)
                    && v["loaders"].as_array().is_some_and(|l| l.iter().any(|x| x == "fabric"))
                    // uma versão instalada com `--mc` antigo não pode ser refeita: o pack não rodaria
                    && v["game_versions"].as_array().is_some_and(|g| g.iter().filter_map(|x| x.as_str()).any(mc_supported))
            })
        })
        .or_else(|| pick_version(versions))
}

/// Como `pick_version`, mas para um Minecraft específico (a opção `--mc` do modo terminal).
pub fn pick_version_for<'a>(versions: &'a Value, mc: &str) -> Option<&'a Value> {
    pick_where(versions, &|g| g == mc)
}

fn pick_where<'a>(versions: &'a Value, wanted_game: &dyn Fn(&str) -> bool) -> Option<&'a Value> {
    let usable = |v: &&Value| {
        let has = |key: &str, f: &dyn Fn(&str) -> bool| v[key].as_array().is_some_and(|a| a.iter().filter_map(|x| x.as_str()).any(f));
        has("loaders", &|l| l == "fabric") && has("game_versions", wanted_game)
    };
    let all: Vec<&Value> = versions.as_array()?.iter().filter(usable).collect();
    all.iter().copied().find(|v| v["version_type"] == "release").or_else(|| all.first().copied())
}

/// Versões Fabric de um modpack, das mais novas para as mais antigas (`GET /v2/project/<slug>/version`).
pub async fn fetch_versions(client: &reqwest::Client, slug: &str) -> anyhow::Result<Value> {
    if !crate::library::valid_slug(slug) {
        bail!("nome de modpack inválido: {slug:?}");
    }
    let resp = client
        .get(format!("https://api.modrinth.com/v2/project/{slug}/version"))
        .query(&[("loaders", "[\"fabric\"]")])
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!(meta_error(resp.status().as_u16()));
    }
    resp.json().await.context("resposta inesperada do Modrinth")
}

/// Um arquivo do pack (`modrinth.index.json`) que o cliente usa.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexFile {
    pub path: String,
    pub sha1: String,
}

/// Arquivos do pack para o CLIENTE: ignora os `env.client == "unsupported"` (só de servidor) e os que
/// vierem sem caminho ou sem sha1. Aceita um índice sem `files` (devolve vazio).
pub fn index_files(index: &Value) -> Vec<IndexFile> {
    let Some(files) = index["files"].as_array() else { return Vec::new() };
    files
        .iter()
        .filter(|f| f["env"]["client"] != "unsupported")
        .filter_map(|f| {
            Some(IndexFile { path: f["path"].as_str()?.to_string(), sha1: f["hashes"]["sha1"].as_str()?.to_string() })
        })
        .collect()
}

/// Uma linha da lista de mods do pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModRow {
    pub title: String,
    pub version: String,
    pub file: String,
    pub icon_url: Option<String>,
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

/// Junta o que o Modrinth respondeu: `versions` = `{sha1: versão}` (de `POST /v2/version_files`) e
/// `projects` = lista de projetos (de `GET /v2/projects`). O que não foi reconhecido vira uma linha
/// com o nome do arquivo. Ordem alfabética sem diferenciar maiúsculas.
pub fn rows_from(files: &[IndexFile], versions: &Value, projects: &Value) -> Vec<ModRow> {
    let mut rows: Vec<ModRow> = files
        .iter()
        .map(|f| {
            let file = file_name(&f.path);
            let ver = &versions[f.sha1.as_str()];
            let project = ver["project_id"]
                .as_str()
                .and_then(|id| projects.as_array()?.iter().find(|p| p["id"].as_str() == Some(id)));
            ModRow {
                title: project.and_then(|p| p["title"].as_str()).map_or_else(|| file.clone(), str::to_string),
                version: ver["version_number"].as_str().unwrap_or("").to_string(),
                icon_url: project.and_then(|p| p["icon_url"].as_str()).map(str::to_string),
                file,
            }
        })
        .collect();
    rows.sort_by_key(|r| r.title.to_lowercase());
    rows
}

/// Divide os hashes em blocos de `n` (a API aceita muitos por vez, mas não infinitos). `n = 0`: um bloco só.
pub fn chunk_hashes(hashes: &[String], n: usize) -> Vec<Vec<String>> {
    if hashes.is_empty() {
        return Vec::new();
    }
    if n == 0 {
        return vec![hashes.to_vec()];
    }
    hashes.chunks(n).map(<[String]>::to_vec).collect()
}

/// Resolve os mods do pack: hashes → versões (`POST /v2/version_files`) → projetos (`GET /v2/projects`).
/// Se algum bloco de requisições falhar, devolve erro: assim linhas só com nome de arquivo (sem os
/// nomes dos mods) nunca vão para o cache, que vale até a versão do pack mudar.
pub async fn resolve_mods(client: &reqwest::Client, files: &[IndexFile]) -> anyhow::Result<Vec<ModRow>> {
    let hashes: Vec<String> = files.iter().map(|f| f.sha1.clone()).collect();
    let mut versions = serde_json::Map::new();
    let mut failed = false;
    for chunk in chunk_hashes(&hashes, 100) {
        let resp = client
            .post("https://api.modrinth.com/v2/version_files")
            .json(&json!({"hashes": chunk, "algorithm": "sha1"}))
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => match r.json::<Value>().await {
                Ok(Value::Object(m)) => versions.extend(m),
                _ => failed = true,
            },
            _ => failed = true,
        }
    }
    let mut ids: Vec<String> = versions.values().filter_map(|v| v["project_id"].as_str().map(str::to_string)).collect();
    ids.sort();
    ids.dedup();
    let mut projects = Vec::new();
    for chunk in ids.chunks(100) {
        let resp = client.get("https://api.modrinth.com/v2/projects").query(&[("ids", serde_json::to_string(chunk)?)]).send().await;
        match resp {
            Ok(r) if r.status().is_success() => match r.json::<Value>().await {
                Ok(Value::Array(a)) => projects.extend(a),
                _ => failed = true,
            },
            _ => failed = true,
        }
    }
    if failed {
        bail!("não consegui falar com o Modrinth (sem internet?)");
    }
    Ok(rows_from(files, &Value::Object(versions), &Value::Array(projects)))
}

/// `<base>/cache/packs/<slug>-<versão>.json`; a versão vem do pack, então só `[A-Za-z0-9._-]` passa
/// (o resto vira `_`). `None` para slug inválido.
pub fn rows_cache_path(base: &Path, slug: &str, pack_version: &str) -> Option<PathBuf> {
    let s = slug.to_ascii_lowercase();
    if !crate::library::valid_slug(&s) {
        return None;
    }
    let v: String = pack_version.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    Some(base.join("cache").join("packs").join(format!("{s}-{v}.json")))
}

pub fn save_rows_in(base: &Path, slug: &str, pack_version: &str, rows: &[ModRow]) -> anyhow::Result<()> {
    let path = rows_cache_path(base, slug, pack_version).with_context(|| format!("slug inválido: {slug:?}"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("não consegui criar {}", parent.display()))?;
    }
    let mut tmp = path.clone().into_os_string();
    tmp.push(".tmp");
    std::fs::write(&tmp, serde_json::to_vec(rows)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn load_rows_in(base: &Path, slug: &str, pack_version: &str) -> Option<Vec<ModRow>> {
    serde_json::from_slice(&std::fs::read(rows_cache_path(base, slug, pack_version)?).ok()?).ok()
}

pub fn save_rows(slug: &str, pack_version: &str, rows: &[ModRow]) -> anyhow::Result<()> {
    save_rows_in(&crate::paths::data_dir(), slug, pack_version, rows)
}

pub fn load_cached_rows(slug: &str, pack_version: &str) -> Option<Vec<ModRow>> {
    load_rows_in(&crate::paths::data_dir(), slug, pack_version)
}

/// Texto para o jogador quando o Modrinth responde com um código de erro.
pub fn meta_error(status: u16) -> String {
    match status {
        404 => "modpack não encontrado no Modrinth".to_string(),
        429 => "o Modrinth pediu para esperar; espere um minuto e tente de novo".to_string(),
        s => format!("o Modrinth respondeu com erro {s}"),
    }
}

/// `<base>/cache/meta/<slug>.json`; `None` para um slug inválido (nunca vira caminho).
pub fn meta_cache_path(base: &Path, slug: &str) -> Option<PathBuf> {
    let s = slug.to_ascii_lowercase();
    crate::library::valid_slug(&s).then(|| base.join("cache").join("meta").join(format!("{s}.json")))
}

pub fn save_meta_in(base: &Path, meta: &ProjectMeta) -> anyhow::Result<()> {
    let path = meta_cache_path(base, &meta.slug).with_context(|| format!("slug inválido: {:?}", meta.slug))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("não consegui criar {}", parent.display()))?;
    }
    let mut tmp = path.clone().into_os_string();
    tmp.push(".tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(meta)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn load_meta_in(base: &Path, slug: &str) -> Option<ProjectMeta> {
    serde_json::from_slice(&std::fs::read(meta_cache_path(base, slug)?).ok()?).ok()
}

pub fn save_meta(meta: &ProjectMeta) -> anyhow::Result<()> {
    save_meta_in(&crate::paths::data_dir(), meta)
}

/// Último título/ícone guardados, para a janela abrir já completa (e sem internet).
pub fn load_cached_meta(slug: &str) -> Option<ProjectMeta> {
    load_meta_in(&crate::paths::data_dir(), slug)
}

/// Dados públicos do projeto (`GET /v2/project/<slug ou ID>`).
pub async fn fetch_meta(client: &reqwest::Client, id_or_slug: &str) -> anyhow::Result<ProjectMeta> {
    let key = id_or_slug.trim().to_ascii_lowercase();
    if !crate::library::valid_slug(&key) {
        bail!("nome de modpack inválido: {id_or_slug:?}");
    }
    let resp = client.get(format!("https://api.modrinth.com/v2/project/{key}")).send().await?;
    if !resp.status().is_success() {
        bail!(meta_error(resp.status().as_u16()));
    }
    let v: Value = resp.json().await?;
    ProjectMeta::from_json(&v).context("resposta inesperada do Modrinth")
}

/// Confere se o projeto serve para o launcher; a mensagem de erro já vem em português para a tela.
pub fn check_compatible(meta: &ProjectMeta, versions: &Value) -> Result<(), String> {
    if meta.project_type != "modpack" {
        return Err(format!("\"{}\" não é um modpack (é do tipo {})", meta.title, meta.project_type));
    }
    if !meta.loaders.iter().any(|l| l == "fabric") {
        return Err("este modpack não é Fabric; o launcher só suporta modpacks Fabric".to_string());
    }
    if pick_version(versions).is_none() {
        return Err("este modpack não tem versão Fabric para Minecraft 1.19 ou mais novo".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::path::Path;

    #[test]
    fn parse_input_accepts_links_and_slugs() {
        assert_eq!(parse_input("stardust-rp-modpack").unwrap(), "stardust-rp-modpack");
        assert_eq!(parse_input("  Foo-Bar  ").unwrap(), "foo-bar");
        assert_eq!(parse_input("https://modrinth.com/modpack/Fabulously-Optimized").unwrap(), "fabulously-optimized");
        assert_eq!(parse_input("https://modrinth.com/modpack/foo-bar/versions?x=1#y").unwrap(), "foo-bar");
        assert_eq!(parse_input("modrinth.com/modpack/foo-bar/").unwrap(), "foo-bar"); // sem esquema, com barra final
        assert_eq!(parse_input("https://www.modrinth.com/project/foo-bar").unwrap(), "foo-bar");
        assert_eq!(parse_input("AbCdEfGh").unwrap(), "abcdefgh"); // ID de projeto (8 caracteres)
    }

    #[test]
    fn parse_input_rejects_the_rest() {
        assert_eq!(parse_input("   "), Err(InputError::Empty));
        assert_eq!(parse_input(""), Err(InputError::Empty));
        assert_eq!(parse_input("https://evil.com/modpack/foo-bar"), Err(InputError::OtherSite));
        assert_eq!(parse_input("https://modrinth.com.evil.com/modpack/foo-bar"), Err(InputError::OtherSite));
        assert_eq!(parse_input("https://modrinth.com@evil.com/modpack/foo-bar"), Err(InputError::OtherSite));
        assert_eq!(parse_input("javascript:alert(1)"), Err(InputError::Invalid));
        assert_eq!(parse_input("https://modrinth.com/mod/sodium"), Err(InputError::NotAModpackUrl));
        for bad in ["a/b", "..", "https://modrinth.com/modpack/..", "ab", "https://modrinth.com/"] {
            assert!(parse_input(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn mc_supported_table() {
        for ok in ["1.19", "1.19.4", "1.20.1", "1.21.4", "26.2"] {
            assert!(mc_supported(ok), "{ok}");
        }
        for bad in ["1.18.2", "1.16.5", "1.12.2", "1.19-pre1", "abc", "", "1"] {
            assert!(!mc_supported(bad), "{bad}");
        }
    }

    fn ver(id: &str, kind: &str, loaders: &[&str], games: &[&str]) -> Value {
        json!({"id": id, "version_type": kind, "loaders": loaders, "game_versions": games})
    }

    fn picked_id(v: &Value) -> Option<String> {
        pick_version(v).map(|x| x["id"].as_str().unwrap().to_string())
    }

    #[test]
    fn pinned_version_wins_over_newer_and_falls_back_when_gone() {
        let mk = |id: &str, num: &str| {
            let mut v = ver(id, "release", &["fabric"], &["1.21.4"]);
            v["version_number"] = json!(num);
            v
        };
        let v = json!([mk("new", "2.0.0"), mk("old", "1.0.0")]);
        assert_eq!(pick_version_pinned(&v, Some("1.0.0")).unwrap()["id"], "old");
        assert_eq!(pick_version_pinned(&v, Some("0.5.0")).unwrap()["id"], "new");
        assert_eq!(pick_version_pinned(&v, None).unwrap()["id"], "new");
        // instalada com um Minecraft que o launcher não suporta: não fixa, pega a mais nova que serve
        let mut stale = ver("stale", "release", &["fabric"], &["1.18.2"]);
        stale["version_number"] = json!("0.1.0");
        let v = json!([mk("new", "2.0.0"), stale]);
        assert_eq!(pick_version_pinned(&v, Some("0.1.0")).unwrap()["id"], "new");
    }

    #[test]
    fn pick_version_prefers_newest_supported_release() {
        let v = json!([
            ver("a", "alpha", &["fabric"], &["1.21.4"]),
            ver("r", "release", &["fabric"], &["1.21.4"]),
            ver("old", "release", &["fabric"], &["1.18.2"]),
            ver("forge", "release", &["forge"], &["1.21.4"]),
        ]);
        assert_eq!(picked_id(&v), Some("r".into()));
    }

    #[test]
    fn pick_version_skips_old_minecraft_and_falls_back_to_prerelease() {
        assert_eq!(picked_id(&json!([ver("old", "release", &["fabric"], &["1.18.2"])])), None);
        let v = json!([ver("old", "release", &["fabric"], &["1.18.2"]), ver("b", "beta", &["fabric"], &["1.20.1"])]);
        assert_eq!(picked_id(&v), Some("b".into()));
        // uma versão que serve a vários Minecrafts conta como suportada se UM deles for
        assert_eq!(picked_id(&json!([ver("m", "release", &["fabric"], &["1.18.2", "1.20.1"])])), Some("m".into()));
        assert_eq!(picked_id(&json!([])), None);
        assert_eq!(picked_id(&json!({"nao": "array"})), None);
    }

    #[test]
    fn pick_version_for_matches_the_requested_minecraft() {
        let v = json!([
            ver("a", "alpha", &["fabric"], &["1.21.4"]),
            ver("b", "release", &["fabric"], &["1.20.1"]),
            ver("c", "release", &["fabric"], &["1.21.4"]),
            ver("forge", "release", &["forge"], &["1.19"]),
        ]);
        let id = |mc: &str| pick_version_for(&v, mc).map(|x| x["id"].as_str().unwrap().to_string());
        assert_eq!(id("1.20.1"), Some("b".into()));
        assert_eq!(id("1.21.4"), Some("c".into()), "a release vence a alpha, mesmo vindo depois");
        assert_eq!(id("1.19"), None, "só existe para forge");
        assert_eq!(id("1.12.2"), None);
    }

    #[test]
    fn index_files_skips_client_unsupported() {
        let idx = json!({"files": [
            {"path": "mods/a.jar", "hashes": {"sha1": "aaa", "sha512": "x"}, "env": {"client": "required"}},
            {"path": "mods/server-only.jar", "hashes": {"sha1": "bbb"}, "env": {"client": "unsupported", "server": "required"}},
            {"path": "mods/b.jar", "hashes": {"sha1": "ccc"}},
            {"path": "mods/sem-hash.jar", "hashes": {}},
        ]});
        let f = index_files(&idx);
        assert_eq!(f.len(), 2, "o de servidor e o sem sha1 ficam de fora");
        assert_eq!((f[0].path.as_str(), f[0].sha1.as_str()), ("mods/a.jar", "aaa"));
        assert_eq!(f[1].path, "mods/b.jar");
        assert!(index_files(&json!({"nada": 1})).is_empty());
    }

    fn ifile(path: &str, sha1: &str) -> IndexFile {
        IndexFile { path: path.into(), sha1: sha1.into() }
    }

    #[test]
    fn rows_from_joins_hash_version_project_and_sorts_by_title() {
        // formato real: version_files = {sha1: versão}; projects = [projeto, ...]
        let files = vec![ifile("mods/zume-1.0.jar", "h1"), ifile("mods/fabric-api-0.119.jar", "h2")];
        let versions = json!({
            "h1": {"project_id": "P1", "name": "Zume 1.0", "version_number": "1.0.0"},
            "h2": {"project_id": "P2", "name": "x", "version_number": "0.119.0+1.21.4"},
        });
        let projects = json!([
            {"id": "P1", "title": "zume", "icon_url": "https://cdn.modrinth.com/data/P1/z.png"},
            {"id": "P2", "title": "Fabric API", "icon_url": null},
        ]);
        let rows = rows_from(&files, &versions, &projects);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "Fabric API", "ordem alfabética sem diferenciar maiúsculas");
        assert_eq!((rows[0].version.as_str(), rows[0].file.as_str()), ("0.119.0+1.21.4", "fabric-api-0.119.jar"));
        assert_eq!(rows[0].icon_url, None);
        assert_eq!(rows[1].title, "zume");
        assert_eq!(rows[1].icon_url.as_deref(), Some("https://cdn.modrinth.com/data/P1/z.png"));
    }

    #[test]
    fn rows_from_unresolved_hash_falls_back_to_the_file_name() {
        let rows = rows_from(&[ifile("mods/desconhecido.jar", "hx")], &json!({}), &json!([]));
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].title.as_str(), rows[0].version.as_str(), rows[0].file.as_str()), ("desconhecido.jar", "", "desconhecido.jar"));
        assert_eq!(rows[0].icon_url, None);
        // versão resolvida mas projeto ausente da resposta: também cai no nome do arquivo
        let v = json!({"hy": {"project_id": "PX", "version_number": "2.0"}});
        let r = rows_from(&[ifile("mods/a.jar", "hy")], &v, &json!([]));
        assert_eq!((r[0].title.as_str(), r[0].version.as_str()), ("a.jar", "2.0"));
    }

    #[test]
    fn chunk_hashes_splits_without_losing_any() {
        let h: Vec<String> = (0..250).map(|i| i.to_string()).collect();
        let c = chunk_hashes(&h, 100);
        assert_eq!(c.iter().map(Vec::len).collect::<Vec<_>>(), vec![100, 100, 50]);
        assert_eq!(c.concat(), h, "nenhum hash perdido nem fora de ordem");
        assert_eq!(chunk_hashes(&h, 0).len(), 1, "n = 0 vira um bloco só");
        assert!(chunk_hashes(&[], 100).is_empty());
    }

    #[test]
    fn rows_cache_roundtrip_and_is_per_pack_version() {
        let d = tempfile::tempdir().unwrap();
        let rows = vec![ModRow { title: "A".into(), version: "1".into(), file: "a.jar".into(), icon_url: None }];
        save_rows_in(d.path(), "pack-a", "1.0.0", &rows).unwrap();
        assert_eq!(load_rows_in(d.path(), "pack-a", "1.0.0"), Some(rows));
        assert_eq!(load_rows_in(d.path(), "pack-a", "2.0.0"), None, "outra versão do pack: outro cache");
        assert_eq!(load_rows_in(d.path(), "pack-b", "1.0.0"), None);
        let evil = rows_cache_path(d.path(), "pack-a", "../../x").unwrap();
        assert!(evil.starts_with(d.path()), "a versão vem do pack: não pode escapar: {evil:?}");
        assert_eq!(rows_cache_path(d.path(), "../x", "1"), None);
        std::fs::write(rows_cache_path(d.path(), "pack-a", "1.0.0").unwrap(), "{").unwrap();
        assert_eq!(load_rows_in(d.path(), "pack-a", "1.0.0"), None, "cache corrompido");
    }

    #[test]
    fn meta_cache_path_is_per_slug_and_stays_inside_base() {
        let b = Path::new("/d");
        assert_ne!(meta_cache_path(b, "pack-a"), meta_cache_path(b, "pack-b"));
        assert!(meta_cache_path(b, "pack-a").unwrap().starts_with(b));
        assert_eq!(meta_cache_path(b, "../x"), None, "slug inválido nunca vira caminho");
    }

    #[test]
    fn save_then_load_meta_roundtrip_and_corrupt_is_none() {
        let d = tempfile::tempdir().unwrap();
        let m = meta("modpack", &["fabric"]);
        save_meta_in(d.path(), &m).unwrap();
        assert_eq!(load_meta_in(d.path(), "algum-pack"), Some(m));
        assert_eq!(load_meta_in(d.path(), "outro-pack"), None, "nunca salvo");
        std::fs::write(meta_cache_path(d.path(), "algum-pack").unwrap(), "{").unwrap();
        assert_eq!(load_meta_in(d.path(), "algum-pack"), None, "cache corrompido");
        assert!(save_meta_in(d.path(), &ProjectMeta { slug: "../x".into(), ..meta("modpack", &[]) }).is_err());
    }

    #[test]
    fn meta_error_messages() {
        assert!(meta_error(404).contains("não encontrado"));
        assert!(meta_error(429).contains("espere"));
        assert!(meta_error(500).contains("500"));
    }

    fn meta(kind: &str, loaders: &[&str]) -> ProjectMeta {
        ProjectMeta {
            id: "abcdefgh".into(), slug: "algum-pack".into(), title: "Algum Pack".into(), description: String::new(),
            icon_url: None, project_type: kind.into(), loaders: loaders.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn check_compatible_explains_each_failure() {
        let ok = json!([ver("r", "release", &["fabric"], &["1.21.4"])]);
        assert_eq!(check_compatible(&meta("modpack", &["fabric"]), &ok), Ok(()));
        assert!(check_compatible(&meta("mod", &["fabric"]), &ok).unwrap_err().contains("não é um modpack"));
        assert!(check_compatible(&meta("modpack", &["forge"]), &ok).unwrap_err().contains("Fabric"));
        let old = json!([ver("o", "release", &["fabric"], &["1.18.2"])]);
        assert!(check_compatible(&meta("modpack", &["fabric"]), &old).unwrap_err().contains("1.19"));
    }

    #[test]
    fn project_meta_from_json_reads_the_api_shape() {
        let j = json!({"id": "vIwV18JX", "slug": "stardust-rp-modpack", "title": "Stardust RP",
            "description": "A modpack for brazilian Minecraft RP server.", "icon_url": "https://cdn.modrinth.com/data/vIwV18JX/x.webp",
            "project_type": "modpack", "loaders": ["fabric"], "downloads": 5});
        let m = ProjectMeta::from_json(&j).unwrap();
        assert_eq!((m.slug.as_str(), m.title.as_str(), m.project_type.as_str()), ("stardust-rp-modpack", "Stardust RP", "modpack"));
        assert_eq!(m.icon_url.as_deref(), Some("https://cdn.modrinth.com/data/vIwV18JX/x.webp"));
        assert_eq!(m.loaders, vec!["fabric".to_string()]);
        // sem ícone (null) e sem id → None quando falta campo obrigatório
        let sem_icone = json!({"id": "x1234567", "slug": "abc", "title": "T", "icon_url": null, "project_type": "modpack", "loaders": []});
        assert_eq!(ProjectMeta::from_json(&sem_icone).unwrap().icon_url, None);
        assert!(ProjectMeta::from_json(&json!({"slug": "abc"})).is_none());
    }
}
