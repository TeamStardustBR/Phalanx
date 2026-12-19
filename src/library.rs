//! Biblioteca de modpacks: a lista, as regras (o Stardust RP fixo e irremovível) e a persistência.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// O modpack padrão do launcher: sempre o primeiro da lista e nunca removível.
pub const DEFAULT_SLUG: &str = "stardust-rp-modpack";

const FORMAT_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub slug: String,
    pub added_at: u64,
    pub last_played: Option<u64>,
    pub playtime_secs: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryError {
    Invalid,
    Duplicate,
    IsDefault,
    NotFound,
}

impl std::fmt::Display for LibraryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LibraryError::Invalid => "nome de modpack inválido",
            LibraryError::Duplicate => "este modpack já está na biblioteca",
            LibraryError::IsDefault => "o Stardust RP é o modpack padrão e não pode ser removido",
            LibraryError::NotFound => "modpack não encontrado na biblioteca",
        })
    }
}

impl std::error::Error for LibraryError {}

#[derive(Serialize, Deserialize)]
struct FileFormat {
    version: u32,
    entries: Vec<Entry>,
}

/// A única regra de slug do programa: 3 a 64 caracteres `[a-z0-9_-]`. Como o slug vira nome de
/// pasta, isto também barra `..`, `/` e `\`.
pub fn valid_slug(s: &str) -> bool {
    (3..=64).contains(&s.len()) && s.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-' | '_'))
}

/// `library.json` na pasta de dados do launcher.
pub fn library_path() -> PathBuf {
    crate::paths::data_dir().join("library.json")
}

fn default_entry() -> Entry {
    Entry { slug: DEFAULT_SLUG.to_string(), added_at: 0, last_played: None, playtime_secs: 0 }
}

pub struct Library {
    entries: Vec<Entry>,
    /// o arquivo existe mas não foi lido (permissão, arquivo travado): não grava por cima dele
    unreadable: bool,
}

impl Library {
    fn only_default() -> Library {
        Library { entries: vec![default_entry()], unreadable: false }
    }

    /// Lê a biblioteca. Nunca falha: arquivo ausente ou de versão desconhecida vira só o Stardust (e o
    /// original é copiado para `<arquivo>.bak`). Se o arquivo existe mas não pôde ser lido, a
    /// biblioteca fica protegida contra gravação.
    pub fn load(path: &Path) -> Library {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Library::only_default(),
            Err(_) => return Library { unreadable: true, ..Library::only_default() },
        };
        let parsed: Option<FileFormat> = serde_json::from_slice(&bytes).ok().filter(|f: &FileFormat| f.version == FORMAT_VERSION);
        let Some(file) = parsed else {
            if !bytes.is_empty() {
                let mut bak = path.as_os_str().to_owned();
                bak.push(".bak");
                let _ = std::fs::write(bak, &bytes);
            }
            return Library::only_default();
        };
        let mut entries: Vec<Entry> = Vec::new();
        for e in file.entries {
            if valid_slug(&e.slug) && !entries.iter().any(|x| x.slug == e.slug) {
                entries.push(e);
            }
        }
        if !entries.iter().any(|e| e.slug == DEFAULT_SLUG) {
            entries.insert(0, default_entry());
        }
        Library { entries, unreadable: false }
    }

    /// Grava em um arquivo temporário e renomeia (a biblioteca nunca fica pela metade).
    pub fn save(&self, path: &Path) -> Result<()> {
        if self.unreadable {
            anyhow::bail!("não consegui ler {}; não vou sobrescrevê-lo", path.display());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("não consegui criar {}", parent.display()))?;
        }
        let file = FileFormat { version: FORMAT_VERSION, entries: self.entries.clone() };
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&file)?)
            .with_context(|| format!("não consegui gravar {}", path.display()))?;
        std::fs::rename(&tmp, path).with_context(|| format!("não consegui gravar {}", path.display()))?;
        Ok(())
    }

    /// O padrão primeiro; os outros por data de adição (e, em empate, por nome).
    pub fn entries(&self) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self.entries.iter().collect();
        v.sort_by(|a, b| {
            (a.slug != DEFAULT_SLUG, a.added_at, &a.slug).cmp(&(b.slug != DEFAULT_SLUG, b.added_at, &b.slug))
        });
        v
    }

    pub fn get(&self, slug: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.slug == slug)
    }

    /// O slug é guardado em minúsculas.
    pub fn add(&mut self, slug: &str, now: u64) -> Result<(), LibraryError> {
        let s = slug.trim().to_ascii_lowercase();
        if !valid_slug(&s) {
            return Err(LibraryError::Invalid);
        }
        if self.get(&s).is_some() {
            return Err(LibraryError::Duplicate);
        }
        self.entries.push(Entry { slug: s, added_at: now, last_played: None, playtime_secs: 0 });
        Ok(())
    }

    pub fn remove(&mut self, slug: &str) -> Result<(), LibraryError> {
        let s = slug.trim().to_ascii_lowercase();
        if s == DEFAULT_SLUG {
            return Err(LibraryError::IsDefault);
        }
        let before = self.entries.len();
        self.entries.retain(|e| e.slug != s);
        if self.entries.len() == before { Err(LibraryError::NotFound) } else { Ok(()) }
    }

    /// Soma `secs` ao tempo jogado (com saturação) e marca a última jogada. Slug desconhecido: nada.
    pub fn record_play(&mut self, slug: &str, ended_at: u64, secs: u64) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.slug == slug) {
            e.playtime_secs = e.playtime_secs.saturating_add(secs);
            e.last_played = Some(ended_at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn unreadable_file_is_never_overwritten() {
        let d = tempdir().unwrap();
        let dir_as_file = d.path().join("library.json");
        std::fs::create_dir(&dir_as_file).unwrap(); // ler uma pasta falha, mas não com "não encontrado"
        let l = Library::load(&dir_as_file);
        assert!(l.save(&dir_as_file).is_err());
    }

    fn slugs(l: &Library) -> Vec<String> {
        l.entries().iter().map(|e| e.slug.clone()).collect()
    }

    fn only_default() -> Vec<String> {
        vec![DEFAULT_SLUG.to_string()]
    }

    #[test]
    fn valid_slug_rules() {
        for ok in ["stardust-rp-modpack", "my_pack-2", "abc"] {
            assert!(valid_slug(ok), "{ok}");
        }
        for bad in ["", "ab", "a/b", "../x", "A b", "x.y", "Maiúscula"] {
            assert!(!valid_slug(bad), "{bad}");
        }
        assert!(valid_slug(&"a".repeat(64)));
        assert!(!valid_slug(&"a".repeat(65)));
    }

    #[test]
    fn load_missing_file_has_only_the_default() {
        let d = tempdir().unwrap();
        assert_eq!(slugs(&Library::load(&d.path().join("nao-existe.json"))), only_default());
    }

    #[test]
    fn load_corrupt_file_falls_back_and_keeps_backup() {
        let d = tempdir().unwrap();
        let p = d.path().join("library.json");
        std::fs::write(&p, "isto não é json{{").unwrap();
        assert_eq!(slugs(&Library::load(&p)), only_default());
        assert_eq!(std::fs::read_to_string(d.path().join("library.json.bak")).unwrap(), "isto não é json{{");
    }

    #[test]
    fn load_non_utf8_file_keeps_backup_bytes() {
        let d = tempdir().unwrap();
        let p = d.path().join("library.json");
        std::fs::write(&p, [0xff, 0xfe, b'{', 0x80]).unwrap();
        assert_eq!(slugs(&Library::load(&p)), only_default());
        assert_eq!(std::fs::read(d.path().join("library.json.bak")).unwrap(), vec![0xff, 0xfe, b'{', 0x80]);
    }

    #[test]
    fn load_missing_file_makes_no_backup() {
        let d = tempdir().unwrap();
        let p = d.path().join("library.json");
        assert_eq!(slugs(&Library::load(&p)), only_default());
        assert!(!d.path().join("library.json.bak").exists());
    }

    #[test]
    fn load_future_version_falls_back() {
        let d = tempdir().unwrap();
        let p = d.path().join("library.json");
        std::fs::write(&p, r#"{"version":99,"entries":[{"slug":"abc","added_at":1,"last_played":null,"playtime_secs":0}]}"#).unwrap();
        assert_eq!(slugs(&Library::load(&p)), only_default());
        assert!(d.path().join("library.json.bak").is_file());
    }

    #[test]
    fn load_drops_invalid_and_duplicate_slugs() {
        let d = tempdir().unwrap();
        let p = d.path().join("library.json");
        let e = |s: &str, secs: u64| format!(r#"{{"slug":"{s}","added_at":5,"last_played":null,"playtime_secs":{secs}}}"#);
        let json = format!(
            r#"{{"version":1,"entries":[{},{},{},{},{}]}}"#,
            e("../x", 0), e("a/b", 0), e("pack-a", 10), e("pack-a", 99), e("Pack-B", 0)
        );
        std::fs::write(&p, json).unwrap();
        let l = Library::load(&p);
        assert_eq!(slugs(&l), vec![DEFAULT_SLUG.to_string(), "pack-a".to_string()]);
        assert_eq!(l.get("pack-a").unwrap().playtime_secs, 10, "vale a primeira ocorrência");
    }

    #[test]
    fn default_is_always_first() {
        let d = tempdir().unwrap();
        let mut l = Library::load(&d.path().join("x.json"));
        l.add("zeta", 20).unwrap();
        l.add("alfa", 10).unwrap();
        assert_eq!(slugs(&l), vec![DEFAULT_SLUG.to_string(), "alfa".to_string(), "zeta".to_string()]);
    }

    #[test]
    fn add_rejects_duplicate_and_invalid() {
        let d = tempdir().unwrap();
        let mut l = Library::load(&d.path().join("x.json"));
        assert_eq!(l.add("Pack-A", 5), Ok(()));
        assert!(l.get("pack-a").is_some(), "o slug é guardado em minúsculas");
        assert_eq!(l.add("pack-a", 6), Err(LibraryError::Duplicate));
        assert_eq!(l.add(DEFAULT_SLUG, 7), Err(LibraryError::Duplicate));
        assert_eq!(l.add("../x", 8), Err(LibraryError::Invalid));
    }

    #[test]
    fn remove_default_refused() {
        let d = tempdir().unwrap();
        let mut l = Library::load(&d.path().join("x.json"));
        assert_eq!(l.remove(DEFAULT_SLUG), Err(LibraryError::IsDefault));
        assert_eq!(slugs(&l), only_default());
    }

    #[test]
    fn remove_unknown_not_found_and_known_ok() {
        let d = tempdir().unwrap();
        let mut l = Library::load(&d.path().join("x.json"));
        assert_eq!(l.remove("nao-existe"), Err(LibraryError::NotFound));
        l.add("pack-a", 1).unwrap();
        assert_eq!(l.remove("pack-a"), Ok(()));
        assert_eq!(slugs(&l), only_default());
    }

    #[test]
    fn record_play_accumulates_and_saturates() {
        let d = tempdir().unwrap();
        let mut l = Library::load(&d.path().join("x.json"));
        l.add("pack-a", 1).unwrap();
        l.record_play("pack-a", 100, 60);
        l.record_play("pack-a", 200, 30);
        let e = l.get("pack-a").unwrap();
        assert_eq!((e.playtime_secs, e.last_played), (90, Some(200)));
        l.record_play("pack-a", 300, u64::MAX); // não pode estourar nem dar pânico
        assert_eq!(l.get("pack-a").unwrap().playtime_secs, u64::MAX);
        l.record_play("desconhecido", 400, 5); // slug desconhecido: nada muda
        assert_eq!(slugs(&l).len(), 2);
    }

    #[test]
    fn save_then_load_roundtrip_leaves_no_tmp() {
        let d = tempdir().unwrap();
        let p = d.path().join("sub").join("library.json");
        let mut l = Library::load(&p);
        l.add("pack-a", 5).unwrap();
        l.record_play("pack-a", 50, 7);
        l.save(&p).unwrap();
        let back = Library::load(&p);
        assert_eq!(back.get("pack-a"), l.get("pack-a"));
        assert_eq!(slugs(&back), slugs(&l));
        let leftovers: Vec<_> = std::fs::read_dir(p.parent().unwrap()).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).collect();
        assert!(leftovers.is_empty(), "sobrou arquivo temporário");
    }
}
