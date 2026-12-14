//! Uma instância é a pasta de um modpack instalado: mods, mundos, logs e o `instance.json`.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// O que a instalação decidiu e o que `prepare` precisa depois, sem consultar a rede.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceInfo {
    pub pack_version: String,
    pub mc: String,
    pub fabric_loader: String,
    pub java_component: String,
    pub java_major: u32,
}

/// `<base>/instances/<slug>` (as variantes `_in` recebem a pasta de dados, para os testes).
pub fn instance_dir_in(base: &Path, slug: &str) -> PathBuf {
    base.join("instances").join(slug)
}

pub fn instance_dir(slug: &str) -> PathBuf {
    instance_dir_in(&crate::paths::data_dir(), slug)
}

pub fn pack_index_path_in(base: &Path, slug: &str) -> PathBuf {
    instance_dir_in(base, slug).join("pack-index.json")
}

/// Cópia do `modrinth.index.json` do pack, para a aba Conteúdo funcionar sem rede.
pub fn pack_index_path(slug: &str) -> PathBuf {
    pack_index_path_in(&crate::paths::data_dir(), slug)
}

fn info_path(base: &Path, slug: &str) -> PathBuf {
    instance_dir_in(base, slug).join("instance.json")
}

/// `None` se faltar, estiver ilegível ou o slug for inválido (um slug ruim nunca vira caminho).
pub fn load_in(base: &Path, slug: &str) -> Option<InstanceInfo> {
    if !crate::library::valid_slug(slug) {
        return None;
    }
    serde_json::from_slice(&std::fs::read(info_path(base, slug)).ok()?).ok()
}

pub fn load(slug: &str) -> Option<InstanceInfo> {
    load_in(&crate::paths::data_dir(), slug)
}

/// Grava o `instance.json` de forma atômica. É o ÚLTIMO passo da instalação: a existência dele é o
/// que marca a instância como pronta.
pub fn save_in(base: &Path, slug: &str, info: &InstanceInfo) -> Result<()> {
    if !crate::library::valid_slug(slug) {
        bail!("nome de modpack inválido: {slug:?}");
    }
    let dir = instance_dir_in(base, slug);
    std::fs::create_dir_all(&dir).with_context(|| format!("não consegui criar {}", dir.display()))?;
    let (path, tmp) = (dir.join("instance.json"), dir.join("instance.json.tmp"));
    std::fs::write(&tmp, serde_json::to_string_pretty(info)?).with_context(|| format!("não consegui gravar {}", path.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("não consegui gravar {}", path.display()))?;
    Ok(())
}

/// Apaga a pasta da instância (e só ela). `remove_dir_all` não segue links simbólicos.
pub fn remove_in(base: &Path, slug: &str) -> Result<()> {
    if !crate::library::valid_slug(slug) {
        bail!("nome de modpack inválido: {slug:?}");
    }
    let dir = instance_dir_in(base, slug);
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("não consegui remover {}", dir.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn info() -> InstanceInfo {
        InstanceInfo {
            pack_version: "1.0.0".into(),
            mc: "1.21.4".into(),
            fabric_loader: "0.19.3".into(),
            java_component: "java-runtime-delta".into(),
            java_major: 21,
        }
    }

    #[test]
    fn save_then_load_roundtrip() {
        let base = tempdir().unwrap();
        save_in(base.path(), "pack-a", &info()).unwrap();
        assert_eq!(load_in(base.path(), "pack-a"), Some(info()));
        let tmp: Vec<_> = std::fs::read_dir(instance_dir_in(base.path(), "pack-a")).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).collect();
        assert!(tmp.is_empty(), "sobrou arquivo temporário");
    }

    #[test]
    fn load_missing_or_corrupt_is_none() {
        let base = tempdir().unwrap();
        assert_eq!(load_in(base.path(), "pack-a"), None);
        std::fs::create_dir_all(instance_dir_in(base.path(), "pack-a")).unwrap();
        std::fs::write(instance_dir_in(base.path(), "pack-a").join("instance.json"), "{").unwrap();
        assert_eq!(load_in(base.path(), "pack-a"), None);
        assert_eq!(load_in(base.path(), "../x"), None, "slug inválido nunca é lido");
    }

    #[test]
    fn save_in_refuses_invalid_slug() {
        let base = tempdir().unwrap();
        assert!(save_in(base.path(), "../x", &info()).is_err());
        assert!(!base.path().join("x").exists());
    }

    #[test]
    fn remove_in_deletes_only_that_instance() {
        let base = tempdir().unwrap();
        for s in ["pack-a", "pack-b"] {
            std::fs::create_dir_all(instance_dir_in(base.path(), s).join("mods")).unwrap();
            std::fs::write(instance_dir_in(base.path(), s).join("mods/x.jar"), b"x").unwrap();
        }
        remove_in(base.path(), "pack-a").unwrap();
        assert!(!instance_dir_in(base.path(), "pack-a").exists());
        assert!(instance_dir_in(base.path(), "pack-b").join("mods/x.jar").is_file());
        remove_in(base.path(), "pack-a").unwrap(); // já removida: não é erro
    }

    #[test]
    fn remove_in_refuses_invalid_slugs() {
        let base = tempdir().unwrap();
        std::fs::create_dir_all(base.path().join("instances")).unwrap();
        for bad in ["../x", "a/b", "", "A"] {
            assert!(remove_in(base.path(), bad).is_err(), "aceitou {bad:?}");
        }
        assert!(base.path().join("instances").is_dir(), "a pasta instances/ não pode ser apagada");
    }

    #[cfg(unix)]
    #[test]
    fn remove_in_refuses_escape_and_symlink_target_survives() {
        let base = tempdir().unwrap();
        let outside = tempdir().unwrap();
        std::fs::write(outside.path().join("importante.txt"), b"nao apague").unwrap();
        std::fs::create_dir_all(base.path().join("instances")).unwrap();
        std::os::unix::fs::symlink(outside.path(), base.path().join("instances").join("link-pack")).unwrap();
        let _ = remove_in(base.path(), "link-pack"); // pode apagar o link ou recusar; o destino tem que sobreviver
        assert!(outside.path().join("importante.txt").is_file(), "o arquivo de fora foi apagado");
    }

    #[test]
    fn pack_index_lives_inside_the_instance() {
        assert!(pack_index_path_in(Path::new("/d"), "pack-a").ends_with("instances/pack-a/pack-index.json"));
    }
}
