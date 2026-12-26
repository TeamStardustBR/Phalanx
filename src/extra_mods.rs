//! Mods individuais adicionados a um modpack: escolha da versão, dependências, download seguro e registro.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};

/// Profundidade máxima de dependências obrigatórias seguidas a partir do mod pedido.
const MAX_DEPTH: usize = 3;

/// Um mod adicionado pelo jogador (ou puxado como dependência de um que ele adicionou).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtraMod {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub version: String,
    pub file: String,
    pub sha1: String,
    pub dependency: bool,
    #[serde(default)]
    pub icon_url: Option<String>,
}

/// Nome de arquivo aceito para um mod: um único trecho, terminado em `.jar`, sem caracteres de controle.
pub fn safe_jar_name(name: &str) -> Option<String> {
    let ok = (5..=128).contains(&name.len())
        && name.to_ascii_lowercase().ends_with(".jar")
        && !name.starts_with('.')
        && !name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'));
    ok.then(|| name.to_string())
}

/// Slug ou ID de projeto do Modrinth (letras, números, `-` e `_`; 2 a 64).
pub fn valid_project_ref(s: &str) -> bool {
    (2..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Versão a instalar: Fabric + o Minecraft do pack; prefere `release`, depois `beta`, depois `alpha`
/// (dentro de cada tipo, a primeira da lista, que o Modrinth ordena da mais nova para a mais antiga).
pub fn pick_mod_version<'a>(versions: &'a Value, mc: &str) -> Option<&'a Value> {
    let usable: Vec<&Value> = versions
        .as_array()?
        .iter()
        .filter(|v| {
            let has = |k: &str, want: &str| v[k].as_array().is_some_and(|a| a.iter().any(|x| x == want));
            has("loaders", "fabric") && has("game_versions", mc)
        })
        .collect();
    ["release", "beta", "alpha"].iter().find_map(|kind| usable.iter().copied().find(|v| v["version_type"] == *kind))
}

/// Projetos que a versão exige (`dependency_type == "required"`), sem repetir.
pub fn required_deps(version: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for d in version["dependencies"].as_array().into_iter().flatten() {
        if d["dependency_type"] == "required" {
            if let Some(id) = d["project_id"].as_str() {
                if !out.iter().any(|x| x == id) {
                    out.push(id.to_string());
                }
            }
        }
    }
    out
}

/// Ordem de instalação (dependências antes de quem depende), sem repetir, sem o que já está em
/// `present`, sem passar de `max_depth` e sem se perder em ciclos.
pub fn plan_installs(root: &str, deps_of: &dyn Fn(&str) -> Vec<String>, present: &HashSet<String>, max_depth: usize) -> Vec<String> {
    fn visit(p: &str, depth: usize, deps_of: &dyn Fn(&str) -> Vec<String>, present: &HashSet<String>, max: usize, seen: &mut HashSet<String>, out: &mut Vec<String>) {
        if depth > max || present.contains(p) || !seen.insert(p.to_string()) {
            return;
        }
        for d in deps_of(p) {
            visit(&d, depth + 1, deps_of, present, max, seen, out);
        }
        out.push(p.to_string());
    }
    let (mut seen, mut out) = (HashSet::new(), Vec::new());
    visit(root, 0, deps_of, present, max_depth, &mut seen, &mut out);
    out
}

/// `<base>/instances/<slug>/extra-mods.json`; `None` para slug inválido.
pub fn registry_path_in(base: &Path, slug: &str) -> Option<PathBuf> {
    crate::library::valid_slug(slug).then(|| crate::instance::instance_dir_in(base, slug).join("extra-mods.json"))
}

/// Lê o registro; ausente ou corrompido vira lista vazia.
pub fn load_in(base: &Path, slug: &str) -> Vec<ExtraMod> {
    registry_path_in(base, slug).and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Grava o registro de forma atômica (`.tmp` + rename).
pub fn save_in(base: &Path, slug: &str, list: &[ExtraMod]) -> Result<()> {
    let path = registry_path_in(base, slug).with_context(|| format!("nome de modpack inválido: {slug:?}"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.clone().into_os_string();
    tmp.push(".tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(list)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Remove um mod extra: apaga só o arquivo listado no registro (se o nome ainda for seguro e o arquivo
/// existir) e tira a entrada. Mod que não está no registro é erro.
pub fn remove_extra_in(base: &Path, slug: &str, project_id: &str) -> Result<()> {
    let mut list = load_in(base, slug);
    let Some(pos) = list.iter().position(|m| m.project_id == project_id) else { bail!("este mod não foi adicionado por você") };
    let entry = list.remove(pos);
    if let Some(name) = safe_jar_name(&entry.file) {
        let path = crate::instance::instance_dir_in(base, slug).join("mods").join(name);
        // só apaga se o arquivo ainda é o que baixamos (um pack novo pode ter sobrescrito o nome)
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) && sha1_of_file(&path).as_deref() == Some(entry.sha1.as_str()) {
            std::fs::remove_file(&path).with_context(|| format!("não consegui apagar {}", path.display()))?;
        }
    }
    save_in(base, slug, &list)
}

/// Tira do registro o que não é mais nosso: arquivo que sumiu ou que mudou de conteúdo (um pack novo
/// pode ter sobrescrito). Não apaga nenhum arquivo.
pub fn prune_in(base: &Path, slug: &str) -> Result<()> {
    let list = load_in(base, slug);
    let mods = crate::instance::instance_dir_in(base, slug).join("mods");
    let kept: Vec<ExtraMod> = list
        .iter()
        .filter(|m| safe_jar_name(&m.file).is_some_and(|n| [n.clone(), format!("{n}.disabled")].iter().any(|n| sha1_of_file(&mods.join(n)).as_deref() == Some(m.sha1.as_str()))))
        .cloned()
        .collect();
    if kept.len() != list.len() {
        save_in(base, slug, &kept)?;
    }
    Ok(())
}

/// sha1 de cada `.jar` de verdade (não link, não pasta) dentro de `dir`.
pub fn jar_hashes_in(dir: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && e.file_name().to_string_lossy().to_ascii_lowercase().ends_with(".jar"))
        .filter_map(|e| sha1_of_file(&e.path()))
        .collect()
}

/// O destino de um mod novo tem que estar livre: um arquivo que já existe (igual ou não) não é nosso.
fn check_dest_free(dest: &Path) -> Result<()> {
    if std::fs::symlink_metadata(dest).is_ok() {
        bail!("já existe um arquivo chamado {} na pasta mods (faz parte do modpack ou foi colocado por você)", dest.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()));
    }
    Ok(())
}

/// Percorre as dependências obrigatórias em LARGURA (cada mod é visto na menor profundidade), até
/// `max_depth`, buscando a versão de cada uma com `fetch`. Devolve as versões escolhidas e a ordem de
/// instalação (dependências antes), que só inclui o que foi de fato escolhido.
async fn walk<F, Fut>(root_id: &str, root_v: Value, fetch: F, present: &HashSet<String>, max_depth: usize) -> Result<(HashMap<String, Value>, Vec<String>)>
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Result<Value>>,
{
    let mut queue: VecDeque<(String, usize)> = required_deps(&root_v).into_iter().map(|d| (d, 1)).collect();
    let mut picked: HashMap<String, Value> = HashMap::from([(root_id.to_string(), root_v)]);
    while let Some((p, depth)) = queue.pop_front() {
        if depth > max_depth || picked.contains_key(&p) || present.contains(&p) {
            continue;
        }
        let v = fetch(p.clone()).await?;
        queue.extend(required_deps(&v).into_iter().map(|d| (d, depth + 1)));
        picked.insert(p, v);
    }
    let order = plan_installs(
        root_id,
        &|p| picked.get(p).map(|v| required_deps(v).into_iter().filter(|d| picked.contains_key(d)).collect()).unwrap_or_default(),
        present,
        usize::MAX,
    );
    Ok((picked, order))
}

/// Baixa `url` para `dest` conferindo o sha1 (nada é gravado se não bater; o arquivo vem de `.part`).
pub(crate) async fn download_verified(client: &reqwest::Client, url: &str, dest: &Path, sha1: &str) -> Result<()> {
    let job = crate::launcher::Job { urls: vec![url.to_string()], dest: dest.to_path_buf(), hash: Some((crate::launcher::Algo::Sha1, sha1.to_string())) };
    crate::launcher::ensure_file(client, &job).await
}

async fn fetch_versions(client: &reqwest::Client, project: &str, mc: &str) -> Result<Value> {
    let resp = client
        .get(format!("https://api.modrinth.com/v2/project/{project}/version"))
        .query(&[("loaders", json!(["fabric"]).to_string()), ("game_versions", json!([mc]).to_string())])
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!(crate::modrinth::meta_error(resp.status().as_u16()));
    }
    Ok(resp.json().await?)
}

/// IDs dos projetos dos mods que já fazem parte do pack (pelos hashes do `pack-index.json`). Se não der
/// para descobrir (sem internet), é erro: instalar sem saber arriscaria duplicar um mod do pack.
async fn pack_project_ids(client: &reqwest::Client, base: &Path, slug: &str) -> Result<HashSet<String>> {
    let index: Value = serde_json::from_slice(&std::fs::read(crate::instance::pack_index_path_in(base, slug)).context("o modpack não tem o índice dos mods; use Reinstalar")?)?;
    let mut hashes: Vec<String> = crate::modrinth::index_files(&index).into_iter().map(|f| f.sha1).collect();
    // os jars que estão de fato na pasta (inclui os dos `overrides/` do pack, que o índice não lista)
    hashes.extend(jar_hashes_in(&crate::instance::instance_dir_in(base, slug).join("mods")));
    hashes.sort();
    hashes.dedup();
    let mut ids = HashSet::new();
    for chunk in crate::modrinth::chunk_hashes(&hashes, 100) {
        let resp = client.post("https://api.modrinth.com/v2/version_files").json(&json!({"hashes": chunk, "algorithm": "sha1"})).send().await?;
        if !resp.status().is_success() {
            bail!(crate::modrinth::meta_error(resp.status().as_u16()));
        }
        let map: Value = resp.json().await?;
        ids.extend(map.as_object().into_iter().flatten().filter_map(|(_, v)| v["project_id"].as_str().map(str::to_string)));
    }
    Ok(ids)
}

fn sha1_of_file(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| hex::encode(Sha1::digest(b)))
}

/// Instala um mod (e as dependências obrigatórias que o pack ainda não tem) em `mods/` do modpack.
/// Recusa mod que já faz parte do pack (duplicar quebra o Fabric) e arquivo com nome já ocupado por
/// outro conteúdo. Se algo falhar no meio, apaga o que esta chamada já tinha baixado.
pub async fn install_mod(client: &reqwest::Client, base: &Path, pack_slug: &str, mc: &str, project: &str) -> Result<Vec<ExtraMod>> {
    if !crate::library::valid_slug(pack_slug) || !valid_project_ref(project) {
        bail!("modpack ou mod inválido");
    }
    if pack_slug == crate::library::DEFAULT_SLUG {
        bail!("este modpack é do servidor e não aceita mods extras");
    }
    let inst = crate::instance::instance_dir_in(base, pack_slug);
    if !inst.is_dir() {
        bail!("instale o modpack primeiro");
    }
    let mut present = pack_project_ids(client, base, pack_slug).await?;
    let registry = load_in(base, pack_slug);
    present.extend(registry.iter().map(|m| m.project_id.clone()));

    let root_versions = fetch_versions(client, project, mc).await?;
    let root_v = pick_mod_version(&root_versions, mc).with_context(|| format!("este mod não tem versão Fabric para Minecraft {mc}"))?.clone();
    let root_id = root_v["project_id"].as_str().context("resposta do Modrinth sem project_id")?.to_string();
    if present.contains(&root_id) {
        bail!("este mod já está no modpack");
    }
    let fetch = |p: String| async move {
        if !valid_project_ref(&p) {
            bail!("dependência com identificador inválido");
        }
        let vs = fetch_versions(client, &p, mc).await?;
        pick_mod_version(&vs, mc).cloned().with_context(|| format!("uma dependência obrigatória ({p}) não tem versão para Minecraft {mc}"))
    };
    let (picked, order) = walk(&root_id, root_v, fetch, &present, MAX_DEPTH).await?;

    // títulos e slugs para o registro (se falhar, usa o nome do arquivo)
    let ids: Vec<&String> = order.iter().collect();
    let mut names: HashMap<String, (String, String, Option<String>)> = HashMap::new();
    if let Ok(resp) = client.get("https://api.modrinth.com/v2/projects").query(&[("ids", serde_json::to_string(&ids)?)]).send().await {
        if let Ok(Value::Array(list)) = resp.json::<Value>().await {
            for p in list {
                if let (Some(id), Some(slug), Some(title)) = (p["id"].as_str(), p["slug"].as_str(), p["title"].as_str()) {
                    names.insert(id.to_string(), (slug.to_string(), title.to_string(), p["icon_url"].as_str().map(str::to_string)));
                }
            }
        }
    }

    let mods_dir = inst.join("mods");
    let mut created: Vec<PathBuf> = Vec::new();
    let mut done: Vec<ExtraMod> = Vec::new();
    let result: Result<()> = async {
        for id in &order {
            let v = picked.get(id).context("dependência sem versão escolhida")?;
            let files = v["files"].as_array().context("versão sem arquivos")?;
            let f = files.iter().find(|f| f["primary"] == true).or(files.first()).context("versão sem arquivos")?;
            let file = safe_jar_name(f["filename"].as_str().unwrap_or("")).context("nome de arquivo do mod não é seguro")?;
            let url = f["url"].as_str().context("arquivo sem url")?;
            if !crate::launcher::host_allowed(url) {
                bail!("endereço do mod fora dos hosts permitidos: {url}");
            }
            let sha1 = f["hashes"]["sha1"].as_str().context("arquivo sem sha1")?.to_ascii_lowercase();
            let dest = mods_dir.join(&file);
            check_dest_free(&dest)?;
            download_verified(client, url, &dest, &sha1).await?;
            created.push(dest);
            let (slug, title, icon_url) = names.get(id).cloned().unwrap_or_else(|| (id.clone(), file.clone(), None));
            done.push(ExtraMod { project_id: id.clone(), slug, title, version: v["version_number"].as_str().unwrap_or("").to_string(), file, sha1, dependency: *id != root_id, icon_url });
        }
        Ok(())
    }
    .await;
    if let Err(e) = result {
        for p in &created {
            let _ = std::fs::remove_file(p);
        }
        return Err(e);
    }
    // relê o registro: o jogador pode ter removido algo enquanto baixávamos
    let mut registry = load_in(base, pack_slug);
    registry.retain(|m| !done.iter().any(|d| d.project_id == m.project_id));
    registry.extend(done.iter().cloned());
    if let Err(e) = save_in(base, pack_slug, &registry) {
        for p in &created {
            let _ = std::fs::remove_file(p);
        }
        return Err(e);
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::{HashMap, HashSet};
    use tempfile::tempdir;

    #[test]
    fn safe_jar_name_accepts_and_rejects() {
        assert_eq!(safe_jar_name("sodium-1.0.jar").as_deref(), Some("sodium-1.0.jar"));
        assert_eq!(safe_jar_name("X.JAR").as_deref(), Some("X.JAR"));
        for bad in ["../x.jar", "a/b.jar", "a\\b.jar", "x.exe", "", "x.jar\n", ".jar", &"a".repeat(200)] {
            assert_eq!(safe_jar_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn valid_project_ref_examples() {
        assert!(valid_project_ref("sodium"));
        assert!(valid_project_ref("AANobbMI"));
        assert!(valid_project_ref("fabric-api"));
        for bad in ["", "a", "../x", "a/b", "a b", &"a".repeat(65)] {
            assert!(!valid_project_ref(bad), "{bad:?}");
        }
    }

    fn ver(kind: &str, loaders: &[&str], games: &[&str], id: &str) -> serde_json::Value {
        json!({"id": id, "version_type": kind, "loaders": loaders, "game_versions": games})
    }

    #[test]
    fn pick_mod_version_prefers_release_then_beta_and_matches_mc() {
        let v = json!([
            ver("alpha", &["fabric"], &["1.21.4"], "alpha-new"),
            ver("beta", &["fabric"], &["1.21.4"], "beta"),
            ver("release", &["forge"], &["1.21.4"], "forge"),
            ver("release", &["fabric"], &["1.20.1"], "old-mc"),
            ver("release", &["fabric"], &["1.21.4", "1.21.3"], "rel"),
        ]);
        assert_eq!(pick_mod_version(&v, "1.21.4").unwrap()["id"], "rel");
        let only_alpha_beta = json!([ver("alpha", &["fabric"], &["1.21.4"], "a"), ver("beta", &["fabric"], &["1.21.4"], "b")]);
        assert_eq!(pick_mod_version(&only_alpha_beta, "1.21.4").unwrap()["id"], "b");
        assert!(pick_mod_version(&v, "1.19.4").is_none());
    }

    #[test]
    fn required_deps_only_required_and_deduped() {
        let v = json!({"dependencies": [
            {"project_id": "AAA", "dependency_type": "required"},
            {"project_id": "BBB", "dependency_type": "optional"},
            {"project_id": "AAA", "dependency_type": "required"},
            {"project_id": null, "dependency_type": "required"},
            {"project_id": "CCC", "dependency_type": "incompatible"},
            {"project_id": "DDD", "dependency_type": "required"},
        ]});
        assert_eq!(required_deps(&v), vec!["AAA".to_string(), "DDD".to_string()]);
        assert!(required_deps(&json!({})).is_empty());
    }

    fn graph(edges: &[(&str, &[&str])]) -> HashMap<String, Vec<String>> {
        edges.iter().map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect())).collect()
    }

    #[test]
    fn deps_come_first_skip_present_and_cycles() {
        let g = graph(&[("a", &["b", "c"]), ("b", &["c"]), ("c", &["a"])]); // ciclo c -> a
        let order = plan_installs("a", &|p| g.get(p).cloned().unwrap_or_default(), &HashSet::new(), 3);
        assert_eq!(order, vec!["c", "b", "a"]);
        let present: HashSet<String> = ["c".to_string()].into();
        let order = plan_installs("a", &|p| g.get(p).cloned().unwrap_or_default(), &present, 3);
        assert_eq!(order, vec!["b", "a"]);
    }

    #[test]
    fn deps_stop_at_depth_3() {
        let g = graph(&[("a", &["b"]), ("b", &["c"]), ("c", &["d"]), ("d", &["e"]), ("e", &[])]);
        let order = plan_installs("a", &|p| g.get(p).cloned().unwrap_or_default(), &HashSet::new(), 3);
        assert_eq!(order, vec!["d", "c", "b", "a"], "e está na profundidade 4: fica de fora");
    }

    fn extra(id: &str, file: &str) -> ExtraMod {
        ExtraMod { project_id: id.into(), slug: id.into(), title: id.into(), version: "1".into(), file: file.into(), sha1: "00".into(), dependency: false, icon_url: None }
    }

    #[test]
    fn registry_roundtrip_and_corrupt_is_empty() {
        let d = tempdir().unwrap();
        assert!(load_in(d.path(), "pack-a").is_empty());
        let list = vec![extra("sodium", "sodium.jar")];
        std::fs::create_dir_all(d.path().join("instances/pack-a")).unwrap();
        save_in(d.path(), "pack-a", &list).unwrap();
        assert_eq!(load_in(d.path(), "pack-a"), list);
        std::fs::write(registry_path_in(d.path(), "pack-a").unwrap(), "{{ não é json").unwrap();
        assert!(load_in(d.path(), "pack-a").is_empty());
    }

    #[test]
    fn registry_path_rejects_bad_slug() {
        assert!(registry_path_in(std::path::Path::new("/d"), "../x").is_none());
        assert!(save_in(std::path::Path::new("/d"), "../x", &[]).is_err());
    }

    #[test]
    fn remove_extra_deletes_only_listed_file() {
        let d = tempdir().unwrap();
        let mods = d.path().join("instances/pack-a/mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("a.jar"), b"x").unwrap();
        std::fs::write(mods.join("b.jar"), b"x").unwrap();
        save_in(d.path(), "pack-a", &[extra_with("a", "a.jar", b"x")]).unwrap();
        remove_extra_in(d.path(), "pack-a", "a").unwrap();
        assert!(!mods.join("a.jar").exists());
        assert!(mods.join("b.jar").exists());
        assert!(load_in(d.path(), "pack-a").is_empty());
    }

    #[test]
    fn remove_extra_missing_file_is_ok_and_tampered_name_is_ignored() {
        let d = tempdir().unwrap();
        let inst = d.path().join("instances/pack-a");
        std::fs::create_dir_all(inst.join("mods")).unwrap();
        std::fs::write(inst.join("options.txt"), b"keep").unwrap();
        save_in(d.path(), "pack-a", &[extra("gone", "gone.jar"), extra("evil", "../options.txt")]).unwrap();
        remove_extra_in(d.path(), "pack-a", "gone").unwrap();
        remove_extra_in(d.path(), "pack-a", "evil").unwrap();
        assert!(inst.join("options.txt").exists(), "nome adulterado no registro não apaga nada fora de mods/");
        assert!(remove_extra_in(d.path(), "pack-a", "nao-existe").is_err());
    }

    #[test]
    fn download_with_wrong_sha1_writes_nothing() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                loop {
                    let Ok((mut s, _)) = listener.accept().await else { break };
                    let mut buf = [0u8; 1024];
                    let _ = s.read(&mut buf).await;
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc").await;
                }
            });
            let d = tempdir().unwrap();
            let dest = d.path().join("mods/x.jar");
            let client = crate::launcher::http_client().unwrap();
            let wrong = "0000000000000000000000000000000000000000";
            let res = download_verified(&client, &format!("http://127.0.0.1:{port}/x.jar"), &dest, wrong).await;
            assert!(res.is_err());
            assert!(!dest.exists());
            let leftovers: Vec<_> = std::fs::read_dir(d.path().join("mods")).map(|r| r.filter_map(Result::ok).collect()).unwrap_or_default();
            assert!(leftovers.is_empty(), "{leftovers:?}");
        });
    }

    #[test]
    #[ignore = "usa a rede"]
    fn install_real_small_mod() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let d = tempdir().unwrap();
        let inst = d.path().join("instances/pack-a");
        std::fs::create_dir_all(inst.join("mods")).unwrap();
        std::fs::write(inst.join("pack-index.json"), r#"{"files":[]}"#).unwrap();
        let client = crate::launcher::http_client().unwrap();
        let done = rt.block_on(install_mod(&client, d.path(), "pack-a", "1.21.4", "lithium")).unwrap();
        assert!(done.iter().any(|m| m.slug == "lithium"));
        for m in &done {
            assert!(inst.join("mods").join(&m.file).is_file());
        }
        assert!(!load_in(d.path(), "pack-a").is_empty());
    }

    fn extra_with(id: &str, file: &str, content: &[u8]) -> ExtraMod {
        ExtraMod { sha1: hex::encode(Sha1::digest(content)), ..extra(id, file) }
    }

    #[test]
    fn walk_uses_shortest_depth_and_never_panics_on_odd_graphs() {
        // R -> X, B, C ; C -> D ; D -> B ; B -> E  (B é alcançado cedo por R e tarde por D)
        let g = graph(&[("R", &["X", "B", "C"]), ("X", &[]), ("B", &["E"]), ("C", &["D"]), ("D", &["B"]), ("E", &[])]);
        let make = |p: &str| json!({"dependencies": g.get(p).unwrap().iter().map(|d| json!({"project_id": d, "dependency_type": "required"})).collect::<Vec<_>>()});
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (picked, order) = rt
            .block_on(walk("R", make("R"), |p: String| { let v = make(&p); async move { Ok(v) } }, &HashSet::new(), 3))
            .unwrap();
        for id in ["R", "X", "B", "C", "D", "E"] {
            assert!(picked.contains_key(id), "{id} faltou");
            assert!(order.iter().any(|o| o == id), "{id} fora da ordem");
        }
        let pos = |id: &str| order.iter().position(|o| o == id).unwrap();
        for (from, to) in [("R", "X"), ("R", "B"), ("R", "C"), ("C", "D"), ("B", "E")] {
            assert!(pos(to) < pos(from), "{to} deve vir antes de {from}: {order:?}");
        }
        assert_eq!(order.last().map(String::as_str), Some("R"));
    }

    #[test]
    fn walk_skips_present_and_too_deep() {
        let g = graph(&[("R", &["A"]), ("A", &["B"]), ("B", &["C"]), ("C", &["D"]), ("D", &[])]);
        let make = |p: &str| json!({"dependencies": g.get(p).unwrap().iter().map(|d| json!({"project_id": d, "dependency_type": "required"})).collect::<Vec<_>>()});
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, order) = rt.block_on(walk("R", make("R"), |p: String| { let v = make(&p); async move { Ok(v) } }, &HashSet::new(), 3)).unwrap();
        assert_eq!(order, vec!["C", "B", "A", "R"], "D está na profundidade 4");
        let present: HashSet<String> = ["B".to_string()].into();
        let (_, order) = rt.block_on(walk("R", make("R"), |p: String| { let v = make(&p); async move { Ok(v) } }, &present, 3)).unwrap();
        assert_eq!(order, vec!["A", "R"]);
    }

    #[test]
    fn install_refuses_the_default_pack() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let d = tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("instances").join(crate::library::DEFAULT_SLUG)).unwrap();
        let client = crate::launcher::http_client().unwrap();
        let err = rt.block_on(install_mod(&client, d.path(), crate::library::DEFAULT_SLUG, "1.21.4", "sodium")).unwrap_err();
        assert!(format!("{err:#}").contains("servidor"), "{err:#}");
    }

    #[test]
    fn remove_extra_keeps_file_when_hash_differs() {
        let d = tempdir().unwrap();
        let mods = d.path().join("instances/pack-a/mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("a.jar"), b"conteudo-do-pack-novo").unwrap();
        save_in(d.path(), "pack-a", &[extra_with("a", "a.jar", b"conteudo-original")]).unwrap();
        remove_extra_in(d.path(), "pack-a", "a").unwrap();
        assert!(mods.join("a.jar").exists(), "arquivo mudou (o pack sobrescreveu): não é mais nosso");
        assert!(load_in(d.path(), "pack-a").is_empty());
    }

    #[test]
    fn prune_drops_entries_whose_file_changed_or_vanished() {
        let d = tempdir().unwrap();
        let mods = d.path().join("instances/pack-a/mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("ok.jar"), b"ok").unwrap();
        std::fs::write(mods.join("mudou.jar"), b"novo").unwrap();
        save_in(d.path(), "pack-a", &[extra_with("ok", "ok.jar", b"ok"), extra_with("mudou", "mudou.jar", b"antigo"), extra_with("sumiu", "sumiu.jar", b"x")]).unwrap();
        prune_in(d.path(), "pack-a").unwrap();
        let left: Vec<_> = load_in(d.path(), "pack-a").into_iter().map(|m| m.project_id).collect();
        assert_eq!(left, vec!["ok".to_string()]);
        assert!(mods.join("mudou.jar").exists());
    }

    #[test]
    fn jar_hashes_in_lists_only_real_jars() {
        let d = tempdir().unwrap();
        std::fs::write(d.path().join("a.jar"), b"x").unwrap();
        std::fs::write(d.path().join("B.JAR"), b"y").unwrap();
        std::fs::write(d.path().join("leia.txt"), b"z").unwrap();
        std::fs::create_dir(d.path().join("pasta.jar")).unwrap();
        let mut got = jar_hashes_in(d.path());
        got.sort();
        let mut want = vec![hex::encode(Sha1::digest(b"x")), hex::encode(Sha1::digest(b"y"))];
        want.sort();
        assert_eq!(got, want);
        assert!(jar_hashes_in(&d.path().join("nao-existe")).is_empty());
    }

    #[test]
    fn check_dest_free_refuses_any_existing_file() {
        let d = tempdir().unwrap();
        let p = d.path().join("a.jar");
        assert!(check_dest_free(&p).is_ok());
        std::fs::write(&p, b"x").unwrap();
        assert!(check_dest_free(&p).is_err(), "idêntico ou não, não é nosso");
    }
}
