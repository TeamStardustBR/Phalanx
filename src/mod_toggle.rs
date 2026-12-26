//! Ligar e desligar mods. O Fabric só carrega `mods/*.jar`: desligado é o mesmo arquivo com `.disabled` no fim.
use crate::extra_mods::safe_jar_name;
use anyhow::{Context, Result, bail};
use eframe::egui::ColorImage;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const MAX_JSON: u64 = 1 << 20;
const MAX_ICON: u64 = 2_000_000;
/// lado máximo do ícone guardado: na lista ele aparece com 32 px
const ICON_SIDE: u32 = 64;

#[derive(Clone, Debug, Default)]
pub struct ModEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    /// nome do arquivo sem `.disabled` (sempre termina em `.jar`)
    pub file: String,
    pub on: bool,
    pub provides: Vec<String>,
    pub depends: Vec<String>,
    pub icon: Option<ColorImage>,
}

impl ModEntry {
    fn satisfies(&self, dep: &str) -> bool {
        self.id == dep || self.provides.iter().any(|p| p == dep)
    }
}

/// Mods que o jogador não pode desligar.
pub fn locked(id: &str) -> bool {
    id == "fabric-api"
}

/// Uma renomeação por vez: a interface e a instalação mexem nos mesmos arquivos.
static RENAMING: Mutex<()> = Mutex::new(());

fn renaming() -> MutexGuard<'static, ()> {
    RENAMING.lock().unwrap_or_else(|e| e.into_inner())
}

fn mods_dir(base: &Path, slug: &str) -> Result<PathBuf> {
    if !crate::library::valid_slug(slug) {
        bail!("nome de modpack inválido: {slug:?}");
    }
    Ok(crate::instance::instance_dir_in(base, slug).join("mods"))
}

/// Lê uma entrada do jar; `None` se não existir ou passar do limite.
fn read_entry(zip: &mut zip::ZipArchive<std::fs::File>, name: &str, max: u64) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    zip.by_name(name).ok()?.take(max + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 <= max).then_some(data)
}

fn parse_json(data: &[u8]) -> Option<Value> {
    let text = String::from_utf8_lossy(data);
    let text = text.trim_start_matches('\u{feff}');
    // há fabric.mod.json com quebra de linha crua dentro de textos, que o serde_json recusa
    serde_json::from_str(text).ok().or_else(|| serde_json::from_str(&text.replace(|c: char| c.is_control(), " ")).ok())
}

fn icon_of(zip: &mut zip::ZipArchive<std::fs::File>, json: &Value) -> Option<ColorImage> {
    let path = match &json["icon"] {
        Value::String(s) => s.as_str(),
        Value::Object(o) => o.iter().max_by_key(|(k, _)| k.parse::<u32>().unwrap_or(0))?.1.as_str()?,
        _ => return None,
    };
    let data = read_entry(zip, path.trim_start_matches("./").trim_start_matches('/'), MAX_ICON)?;
    // um decoder que dê pânico numa imagem malformada não pode derrubar a lista inteira
    let img = std::panic::catch_unwind(|| crate::icons::decode_icon_bytes(&data)).ok()??;
    let [w, h] = img.size;
    if w <= ICON_SIDE as usize && h <= ICON_SIDE as usize {
        return Some(img);
    }
    let raw = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    let full = image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w as u32, h as u32, raw)?);
    let small = full.thumbnail(ICON_SIDE, ICON_SIDE).into_rgba8();
    Some(ColorImage::from_rgba_premultiplied([small.width() as usize, small.height() as usize], small.as_raw()))
}

fn read_jar(path: &Path, file: &str, on: bool, icon: bool) -> ModEntry {
    let mut m = ModEntry { id: file.to_string(), name: file.to_string(), file: file.to_string(), on, ..Default::default() };
    let Some(mut zip) = std::fs::File::open(path).ok().and_then(|f| zip::ZipArchive::new(f).ok()) else { return m };
    let Some(j) = read_entry(&mut zip, "fabric.mod.json", MAX_JSON).and_then(|d| parse_json(&d)) else { return m };
    let Some(id) = j["id"].as_str().filter(|s| !s.is_empty()) else { return m };
    m.id = id.to_string();
    m.name = j["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(id).to_string();
    m.version = j["version"].as_str().unwrap_or("").to_string();
    m.depends = j["depends"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
    m.provides = j["provides"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
    if icon {
        m.icon = icon_of(&mut zip, &j);
    }
    m
}

/// Todos os jars da pasta, ligados antes dos desligados (só arquivos comuns, sem atalhos).
fn scan(dir: &Path, icons: bool) -> Vec<ModEntry> {
    let mut files: Vec<(bool, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let (base, on) = match name.strip_suffix(".disabled") {
                Some(b) => (b, false),
                None => (name.as_str(), true),
            };
            Some((!on, safe_jar_name(base)?))
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|(off, file)| {
            let path = dir.join(if off { format!("{file}.disabled") } else { file.clone() });
            read_jar(&path, &file, !off, icons)
        })
        .collect()
}

/// Um por id (vale o ligado), em ordem de nome.
fn dedup(mut all: Vec<ModEntry>) -> Vec<ModEntry> {
    let mut seen = HashSet::new();
    all.retain(|m| seen.insert(m.id.clone()));
    all.sort_by_cached_key(|m| m.name.to_lowercase());
    all
}

/// Os mods do modpack instalado.
pub fn list_in(base: &Path, slug: &str) -> Vec<ModEntry> {
    mods_dir(base, slug).map_or_else(|_| Vec::new(), |d| dedup(scan(&d, true)))
}

/// Mods ligados que param de funcionar se `id` for desligado (direta ou indiretamente).
pub fn dependents(list: &[ModEntry], id: &str) -> Vec<String> {
    let mut off: HashSet<&str> = HashSet::from([id]);
    let mut out = Vec::new();
    loop {
        let before = out.len();
        for m in list {
            if !m.on || off.contains(m.id.as_str()) {
                continue;
            }
            let broken = m.depends.iter().any(|d| {
                list.iter().any(|x| off.contains(x.id.as_str()) && x.satisfies(d))
                    && !list.iter().any(|x| x.on && !off.contains(x.id.as_str()) && x.satisfies(d))
            });
            if broken {
                off.insert(&m.id);
                out.push(m.id.clone());
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// Mods desligados da lista que `id` precisa (direta ou indiretamente).
pub fn missing_deps(list: &[ModEntry], id: &str) -> Vec<String> {
    let mut chosen: HashSet<&str> = HashSet::from([id]);
    let mut queue: Vec<&ModEntry> = list.iter().filter(|m| m.id == id).collect();
    let mut out = Vec::new();
    while let Some(m) = queue.pop() {
        for d in &m.depends {
            if list.iter().any(|x| (x.on || chosen.contains(x.id.as_str())) && x.satisfies(d)) {
                continue;
            }
            // o que não está na lista (minecraft, java, módulos do Fabric, jars embutidos) é ignorado
            if let Some(x) = list.iter().find(|x| x.satisfies(d)) {
                chosen.insert(&x.id);
                out.push(x.id.clone());
                queue.push(x);
            }
        }
    }
    out
}

/// As escolhas do jogador, por id do mod (valem mesmo quando o pack troca a versão).
type Choices = BTreeMap<String, bool>;

fn choices_path(base: &Path, slug: &str) -> PathBuf {
    crate::instance::instance_dir_in(base, slug).join("mod-toggles.json")
}

fn load_choices(base: &Path, slug: &str) -> Choices {
    std::fs::read(choices_path(base, slug)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_choices(base: &Path, slug: &str, c: &Choices) -> Result<()> {
    let path = choices_path(base, slug);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(c)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Liga ou desliga todos os jars de um id. `done` guarda o que foi renomeado, para desfazer.
fn switch(dir: &Path, all: &[ModEntry], id: &str, file: Option<&str>, on: bool, done: &mut Vec<(PathBuf, PathBuf)>) -> Result<()> {
    let same: Vec<&str> = all.iter().filter(|m| m.id == id).map(|m| m.file.as_str()).collect();
    let is_file = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
    let files: Vec<&str> = if on {
        // nunca dois jars do mesmo mod ligados
        if same.iter().any(|f| is_file(&dir.join(f))) {
            return Ok(());
        }
        file.or(same.first().copied()).into_iter().collect()
    } else {
        same.into_iter().chain(file).collect()
    };
    for f in files {
        let (live, off) = (dir.join(f), dir.join(format!("{f}.disabled")));
        let (from, to) = if on { (off, live) } else { (live, off) };
        if is_file(&from) {
            std::fs::rename(&from, &to).with_context(|| format!("não consegui renomear {f}"))?;
            done.push((from, to));
        } else if !is_file(&to) {
            bail!("o arquivo {f} não está mais na pasta de mods");
        }
    }
    Ok(())
}

/// Liga/desliga a pedido do jogador: `(id, arquivo, ligado)`. Se algo falhar, nada muda.
pub fn set_in(base: &Path, slug: &str, changes: &[(String, String, bool)]) -> Result<()> {
    let dir = mods_dir(base, slug)?;
    for (id, file, on) in changes {
        if !on && locked(id) {
            bail!("este mod não pode ser desligado");
        }
        if safe_jar_name(file).as_deref() != Some(file.as_str()) {
            bail!("nome de arquivo de mod inválido: {file:?}");
        }
    }
    let _guard = renaming();
    let all = scan(&dir, false);
    let mut done = Vec::new();
    let result = (|| -> Result<()> {
        let mut choices = load_choices(base, slug);
        for (id, file, on) in changes {
            switch(&dir, &all, id, Some(file), *on, &mut done)?;
            choices.insert(id.clone(), *on);
        }
        save_choices(base, slug, &choices).context("não consegui gravar a escolha dos mods")
    })();
    if result.is_err() {
        for (from, to) in done.iter().rev() {
            let _ = std::fs::rename(to, from);
        }
    }
    result
}

/// Antes de atualizar o pack: devolve os mods dele ao nome com que vieram, para a instalação não baixar de
/// novo o que foi desligado e apagar de verdade o que saiu do pack.
pub fn restore_in<'a>(game_dir: &Path, pack: impl Iterator<Item = &'a String>) -> Result<()> {
    let pack: HashSet<&str> = pack.map(String::as_str).collect();
    let _guard = renaming();
    for rel in pack.iter().filter(|r| r.starts_with("mods/")) {
        let other = rel.strip_suffix(".disabled").map_or_else(|| format!("{rel}.disabled"), String::from);
        let (Ok(want), Ok(have)) = (crate::launcher::safe_rel(rel), crate::launcher::safe_rel(&other)) else { continue };
        let (want, have) = (game_dir.join(want), game_dir.join(have));
        if !pack.contains(other.as_str()) && std::fs::symlink_metadata(&want).is_err() && std::fs::symlink_metadata(&have).is_ok_and(|m| m.is_file()) {
            std::fs::rename(&have, &want).with_context(|| format!("não consegui restaurar {rel}"))?;
        }
    }
    Ok(())
}

/// Depois de instalar o pack: reaplica as escolhas do jogador nos jars novos.
pub fn apply_in(base: &Path, slug: &str) -> Result<()> {
    let choices = load_choices(base, slug);
    if choices.is_empty() {
        return Ok(());
    }
    let dir = mods_dir(base, slug)?;
    let _guard = renaming();
    let all = scan(&dir, false);
    let mut done = Vec::new();
    for (id, on) in &choices {
        if all.iter().any(|m| &m.id == id) && (*on || !locked(id)) {
            switch(&dir, &all, id, None, *on, &mut done)?;
        }
    }
    // a versão nova de um mod ligado pode precisar de um que foi desligado: sem ele o jogo não abre
    let list = dedup(scan(&dir, false));
    for m in list.iter().filter(|m| m.on) {
        for d in missing_deps(&list, &m.id) {
            switch(&dir, &list, &d, None, true, &mut done)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    /// Um jar de mentira com o `fabric.mod.json` dado.
    pub(crate) fn jar(json: &str) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(json.as_bytes()).unwrap();
        z.finish().unwrap().into_inner()
    }

    fn put(base: &Path, file: &str, json: &str) {
        let dir = base.join("instances/pack/mods");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), jar(json)).unwrap();
    }

    fn has(base: &Path, file: &str) -> bool {
        base.join("instances/pack/mods").join(file).exists()
    }

    fn entry(id: &str, on: bool, depends: &[&str], provides: &[&str]) -> ModEntry {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect();
        ModEntry { id: id.into(), on, depends: v(depends), provides: v(provides), ..Default::default() }
    }

    fn change(id: &str, file: &str, on: bool) -> (String, String, bool) {
        (id.into(), file.into(), on)
    }

    #[test]
    fn toggle_roundtrip_and_choice_is_saved() {
        let d = tempdir().unwrap();
        put(d.path(), "a.jar", r#"{"id":"a","name":"Alfa","version":"1"}"#);
        set_in(d.path(), "pack", &[change("a", "a.jar", false)]).unwrap();
        assert!(has(d.path(), "a.jar.disabled") && !has(d.path(), "a.jar"));
        let l = list_in(d.path(), "pack");
        assert_eq!((l[0].name.as_str(), l[0].file.as_str(), l[0].on), ("Alfa", "a.jar", false));
        set_in(d.path(), "pack", &[change("a", "a.jar", true)]).unwrap();
        assert!(has(d.path(), "a.jar") && !has(d.path(), "a.jar.disabled"));
        assert_eq!(load_choices(d.path(), "pack").get("a"), Some(&true));
    }

    #[test]
    fn locked_and_unsafe_names_are_refused_and_a_failure_undoes_the_batch() {
        let d = tempdir().unwrap();
        put(d.path(), "fabric.jar", r#"{"id":"fabric-api"}"#);
        put(d.path(), "a.jar", r#"{"id":"a"}"#);
        assert!(set_in(d.path(), "pack", &[change("fabric-api", "fabric.jar", false)]).is_err());
        for bad in ["../a.jar", "x/a.jar", "a.jar.disabled", ".a.jar"] {
            assert!(set_in(d.path(), "pack", &[change("a", bad, false)]).is_err(), "{bad}");
        }
        assert!(set_in(d.path(), "../pack", &[change("a", "a.jar", false)]).is_err());
        assert!(set_in(d.path(), "pack", &[change("a", "a.jar", false), change("b", "sumiu.jar", false)]).is_err());
        assert!(has(d.path(), "a.jar") && has(d.path(), "fabric.jar"));
    }

    #[test]
    fn same_id_twice_never_ends_with_two_enabled() {
        let d = tempdir().unwrap();
        put(d.path(), "a-1.jar", r#"{"id":"a"}"#);
        put(d.path(), "a-2.jar.disabled", r#"{"id":"a"}"#);
        assert_eq!(list_in(d.path(), "pack").len(), 1);
        set_in(d.path(), "pack", &[change("a", "a-2.jar", true)]).unwrap();
        assert!(has(d.path(), "a-1.jar") && !has(d.path(), "a-2.jar"));
    }

    #[test]
    fn json_with_raw_newline_and_jar_without_metadata_are_listed() {
        let d = tempdir().unwrap();
        put(d.path(), "a.jar", "{\"id\":\"a\",\n\"name\":\"A\",\"description\":\"uma\nduas\"}");
        std::fs::write(d.path().join("instances/pack/mods/quebrado.jar"), b"nada").unwrap();
        let l = list_in(d.path(), "pack");
        let ids: Vec<&str> = l.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["a", "quebrado.jar"]);
    }

    #[test]
    fn dependents_and_missing_deps_follow_provides_and_survive_cycles() {
        let l = [
            entry("sodium", true, &["minecraft", "iris"], &["rendering"]),
            entry("iris", true, &["rendering"], &[]),
            entry("extra", true, &["iris"], &[]),
        ];
        assert_eq!(dependents(&l, "sodium"), ["iris", "extra"]);
        // outro mod ligado também fornece: nada quebra
        let mut two = l.to_vec();
        two.push(entry("embeddium", true, &[], &["rendering"]));
        assert!(dependents(&two, "sodium").is_empty());
        let off: Vec<ModEntry> = l.iter().cloned().map(|mut m| { m.on = false; m }).collect();
        assert_eq!(missing_deps(&off, "extra"), ["iris", "sodium"]);
        assert!(missing_deps(&l, "extra").is_empty());
    }

    #[test]
    fn apply_enables_a_dependency_the_player_disabled() {
        let d = tempdir().unwrap();
        put(d.path(), "lib.jar", r#"{"id":"lib"}"#);
        set_in(d.path(), "pack", &[change("lib", "lib.jar", false)]).unwrap();
        put(d.path(), "novo.jar", r#"{"id":"novo","depends":{"lib":"*"}}"#);
        apply_in(d.path(), "pack").unwrap();
        assert!(has(d.path(), "lib.jar"));
    }
}
