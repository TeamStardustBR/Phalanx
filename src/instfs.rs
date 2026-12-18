//! Coisas da pasta de uma instância: final do log, tamanhos, mundos e arquivos.
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// `<base>/instances/<slug>/logs/latest.log`; `None` para slug inválido.
pub fn log_path_in(base: &Path, slug: &str) -> Option<PathBuf> {
    crate::library::valid_slug(slug).then(|| crate::instance::instance_dir_in(base, slug).join("logs").join("latest.log"))
}

/// Final de um arquivo de texto: lê no máximo `max_bytes` do fim (nunca o arquivo inteiro), descarta a
/// primeira linha se ela foi cortada ao meio e devolve no máximo `max_lines` linhas. UTF-8 inválido vira
/// `�`. `None` se o arquivo não existe ou não abre.
pub fn tail_text(path: &Path, max_lines: usize, max_bytes: u64) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(max_bytes);
    // lê um byte a mais antes do corte: se ele já for uma quebra de linha, a primeira linha está inteira
    let from = start.saturating_sub(1);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::new();
    f.take(max_bytes + (start - from)).read_to_end(&mut buf).ok()?;
    let mut bytes = buf.as_slice();
    if start > 0 {
        match bytes.iter().position(|b| *b == b'\n') {
            Some(i) => bytes = &bytes[i + 1..],
            None => bytes = &bytes[(start - from) as usize..], // sem quebra: só tira o byte extra
        }
    }
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().collect();
    Some(lines[lines.len().saturating_sub(max_lines)..].join("\n"))
}

/// "0 B", "512 B", "1,5 KB", "12,3 MB", "1 GB" (base 1024, uma casa, vírgula decimal).
pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let (mut v, mut i) = (n as f64 / 1024.0, 0);
    // compara o valor já arredondado: 1 048 575 B viraria "1024 KB" em vez de "1 MB"
    while (v * 10.0).round() / 10.0 >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    let text = format!("{v:.1}");
    format!("{} {}", text.trim_end_matches('0').trim_end_matches('.').replace('.', ","), UNITS[i])
}

fn saves_dir(base: &Path, slug: &str) -> Option<PathBuf> {
    crate::library::valid_slug(slug).then(|| crate::instance::instance_dir_in(base, slug).join("saves"))
}

fn is_real_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// Um mundo do Minecraft: uma pasta direta de `saves/`.
#[derive(Debug, Clone, PartialEq)]
pub struct World {
    pub name: String,
    /// Última modificação da pasta (segundos Unix).
    pub modified: Option<u64>,
}

/// Mundos do modpack, do mais recente para o mais antigo. Só pastas de verdade (links simbólicos e
/// arquivos soltos ficam de fora).
pub fn list_worlds_in(base: &Path, slug: &str) -> Vec<World> {
    let Some(saves) = saves_dir(base, slug) else { return Vec::new() };
    if !is_real_dir(&saves) {
        return Vec::new();
    }
    let Ok(rd) = std::fs::read_dir(&saves) else { return Vec::new() };
    let mut worlds: Vec<World> = rd
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| World {
            name: e.file_name().to_string_lossy().into_owned(),
            modified: e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs()),
        })
        .collect();
    worlds.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    worlds
}

/// Apaga UM mundo. O nome é um único trecho (nada de `..`, barras ou vazio); `saves/` e o mundo têm que
/// ser pastas de verdade, nunca links simbólicos (assim nada fora da instância é tocado).
pub fn remove_world_in(base: &Path, slug: &str, name: &str) -> anyhow::Result<()> {
    use anyhow::bail;
    let Some(saves) = saves_dir(base, slug) else { bail!("nome de modpack inválido: {slug:?}") };
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        bail!("nome de mundo inválido: {name:?}");
    }
    let target = saves.join(name);
    if !is_real_dir(&saves) || !is_real_dir(&target) {
        bail!("mundo não encontrado: {name}");
    }
    std::fs::remove_dir_all(&target).map_err(|e| anyhow::anyhow!("não consegui apagar o mundo {name}: {e}"))
}

/// Soma dos tamanhos dos arquivos (recursivo, sem seguir links simbólicos; erros contam como zero).
pub fn dir_size(path: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(path) else { return 0 };
    rd.filter_map(Result::ok)
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// Uma entrada do primeiro nível da instância.
#[derive(Debug, Clone, PartialEq)]
pub struct TopEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Quantidade de entradas diretas (só para pastas de verdade).
    pub items: Option<usize>,
}

/// Primeiro nível da pasta do modpack: pastas primeiro, depois arquivos, cada grupo por nome (sem
/// diferenciar maiúsculas). Calcula tamanhos, então pode demorar: chame fora da thread da interface.
/// Links simbólicos aparecem sem tamanho e sem contagem.
pub fn list_top_in(base: &Path, slug: &str) -> Vec<TopEntry> {
    if !crate::library::valid_slug(slug) {
        return Vec::new();
    }
    let Ok(rd) = std::fs::read_dir(crate::instance::instance_dir_in(base, slug)) else { return Vec::new() };
    let mut out: Vec<TopEntry> = rd
        .filter_map(Result::ok)
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            match e.file_type() {
                Ok(t) if t.is_dir() => TopEntry {
                    items: std::fs::read_dir(e.path()).ok().map(|r| r.count()),
                    size: dir_size(&e.path()),
                    name,
                    is_dir: true,
                },
                Ok(t) if t.is_file() => TopEntry { size: e.metadata().map_or(0, |m| m.len()), name, is_dir: false, items: None },
                Ok(t) => TopEntry { name, is_dir: t.is_symlink() && e.path().is_dir(), size: 0, items: None },
                Err(_) => TopEntry { name, is_dir: false, size: 0, items: None },
            }
        })
        .collect();
    out.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    fn write(dir: &std::path::Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let p = dir.join(name);
        std::fs::File::create(&p).unwrap().write_all(bytes).unwrap();
        p
    }

    #[test]
    fn tail_text_keeps_a_whole_first_line_when_the_cut_is_on_a_line_break() {
        let d = tempdir().unwrap();
        let p = d.path().join("a.log");
        std::fs::write(&p, "A\nB\nC\n").unwrap();
        // 4 bytes finais: "B\nC\n"; o corte cai logo depois do "\n" de A, então B está inteira
        assert_eq!(tail_text(&p, 500, 4).unwrap(), "B\nC");
    }

    #[test]
    fn tail_text_missing_is_none() {
        let d = tempdir().unwrap();
        assert_eq!(tail_text(&d.path().join("nada.log"), 500, 1024), None);
    }

    #[test]
    fn tail_text_short_file_returns_all_lines() {
        let d = tempdir().unwrap();
        let p = write(d.path(), "a.log", b"um\ndois\ntres\n");
        assert_eq!(tail_text(&p, 500, 1024).unwrap(), "um\ndois\ntres");
    }

    #[test]
    fn tail_text_keeps_only_last_n_lines() {
        let d = tempdir().unwrap();
        let text: String = (1..=1000).map(|i| format!("linha {i}\n")).collect();
        let p = write(d.path(), "a.log", text.as_bytes());
        let got = tail_text(&p, 500, 1 << 20).unwrap();
        assert!(got.starts_with("linha 501\n"), "{}", &got[..20]);
        assert!(got.ends_with("linha 1000"));
        assert_eq!(got.lines().count(), 500);
    }

    #[test]
    fn tail_text_huge_file_reads_only_the_end() {
        let d = tempdir().unwrap();
        let p = write(d.path(), "a.log", &b"x\n".repeat(1_500_000)); // 3 MB
        let got = tail_text(&p, 500, 1024).unwrap();
        assert!(got.len() <= 1024);
        assert!(got.lines().all(|l| l == "x"), "sem linha parcial no começo");
    }

    #[test]
    fn tail_text_no_newlines_at_all() {
        let d = tempdir().unwrap();
        let p = write(d.path(), "a.log", &vec![b'a'; 1 << 20]);
        let got = tail_text(&p, 500, 4096).unwrap();
        assert!(got.len() <= 4096);
    }

    #[test]
    fn tail_text_invalid_utf8_is_lossy() {
        let d = tempdir().unwrap();
        let p = write(d.path(), "a.log", &[b'o', b'k', b'\n', 0xff, 0xfe, b'\n', b'f', b'i', b'm']);
        let got = tail_text(&p, 500, 1024).unwrap();
        assert!(got.contains('\u{FFFD}'));
        assert!(got.ends_with("fim"));
    }

    #[test]
    fn human_bytes_examples() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1_048_575), "1 MB", "arredondar não pode dar \"1024 KB\"");
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1536), "1,5 KB");
        assert_eq!(human_bytes(12_897_484), "12,3 MB");
        assert_eq!(human_bytes(1 << 30), "1 GB");
    }

    #[test]
    fn log_path_rejects_bad_slug() {
        let b = std::path::Path::new("/d");
        assert_eq!(log_path_in(b, "../x"), None);
        assert_eq!(log_path_in(b, "pack-a").unwrap(), std::path::Path::new("/d/instances/pack-a/logs/latest.log"));
    }

    fn mkworld(base: &std::path::Path, slug: &str, name: &str) -> std::path::PathBuf {
        let p = base.join("instances").join(slug).join("saves").join(name);
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("level.dat"), b"12345").unwrap();
        p
    }

    #[test]
    fn list_worlds_only_real_dirs_newest_first() {
        let d = tempdir().unwrap();
        let old = mkworld(d.path(), "pack-a", "Antigo");
        let new = mkworld(d.path(), "pack-a", "Novo");
        let t = |s: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s);
        std::fs::File::open(&old).unwrap().set_modified(t(1_000)).unwrap();
        std::fs::File::open(&new).unwrap().set_modified(t(2_000)).unwrap();
        let saves = d.path().join("instances/pack-a/saves");
        std::fs::write(saves.join("solto.txt"), b"x").unwrap();
        #[cfg(unix)]
        {
            let outside = tempdir().unwrap();
            std::os::unix::fs::symlink(outside.path(), saves.join("link")).unwrap();
        }
        let names: Vec<_> = list_worlds_in(d.path(), "pack-a").into_iter().map(|w| (w.name, w.modified)).collect();
        assert_eq!(names, vec![("Novo".to_string(), Some(2_000)), ("Antigo".to_string(), Some(1_000))]);
        assert!(list_worlds_in(d.path(), "../x").is_empty());
        assert!(list_worlds_in(d.path(), "sem-pasta").is_empty());
    }

    #[test]
    fn remove_world_deletes_only_that_folder() {
        let d = tempdir().unwrap();
        let a = mkworld(d.path(), "pack-a", "A");
        let b = mkworld(d.path(), "pack-a", "B");
        remove_world_in(d.path(), "pack-a", "A").unwrap();
        assert!(!a.exists());
        assert!(b.exists());
    }

    #[test]
    fn remove_world_rejects_bad_names() {
        let d = tempdir().unwrap();
        let w = mkworld(d.path(), "pack-a", "A");
        for bad in ["", ".", "..", "a/b", "../x", "/etc", "a\\b", "x\0y"] {
            assert!(remove_world_in(d.path(), "pack-a", bad).is_err(), "{bad:?}");
        }
        assert!(remove_world_in(d.path(), "../pack-a", "A").is_err());
        assert!(w.exists());
    }

    #[cfg(unix)]
    #[test]
    fn remove_world_refuses_symlink_and_target_survives() {
        let d = tempdir().unwrap();
        let outside = tempdir().unwrap();
        std::fs::write(outside.path().join("keep.txt"), b"x").unwrap();
        let saves = d.path().join("instances/pack-a/saves");
        std::fs::create_dir_all(&saves).unwrap();
        std::os::unix::fs::symlink(outside.path(), saves.join("L")).unwrap();
        assert!(remove_world_in(d.path(), "pack-a", "L").is_err());
        assert!(outside.path().join("keep.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn remove_world_refuses_when_saves_itself_is_a_symlink() {
        let d = tempdir().unwrap();
        let outside = tempdir().unwrap();
        std::fs::create_dir_all(outside.path().join("Mundo")).unwrap();
        let inst = d.path().join("instances/pack-a");
        std::fs::create_dir_all(&inst).unwrap();
        std::os::unix::fs::symlink(outside.path(), inst.join("saves")).unwrap();
        assert!(remove_world_in(d.path(), "pack-a", "Mundo").is_err());
        assert!(outside.path().join("Mundo").exists());
    }

    #[test]
    fn remove_world_missing_is_error() {
        let d = tempdir().unwrap();
        mkworld(d.path(), "pack-a", "A");
        assert!(remove_world_in(d.path(), "pack-a", "Nao-existe").is_err());
    }

    #[test]
    fn dir_size_sums_files_and_ignores_symlinks() {
        let d = tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b")).unwrap();
        std::fs::write(d.path().join("a/x"), vec![0u8; 100]).unwrap();
        std::fs::write(d.path().join("a/b/y"), vec![0u8; 50]).unwrap();
        #[cfg(unix)]
        {
            let outside = tempdir().unwrap();
            std::fs::write(outside.path().join("big"), vec![0u8; 10_000]).unwrap();
            std::os::unix::fs::symlink(outside.path(), d.path().join("a/link")).unwrap();
        }
        assert_eq!(dir_size(&d.path().join("a")), 150);
        assert_eq!(dir_size(&d.path().join("nada")), 0);
    }

    #[test]
    fn list_top_dirs_first_then_files_sorted() {
        let d = tempdir().unwrap();
        let inst = d.path().join("instances/pack-a");
        for n in ["mods", "Config", "saves"] {
            std::fs::create_dir_all(inst.join(n)).unwrap();
        }
        std::fs::write(inst.join("options.txt"), b"x").unwrap();
        std::fs::write(inst.join("Apple.txt"), b"x").unwrap();
        let got: Vec<_> = list_top_in(d.path(), "pack-a").into_iter().map(|e| (e.name, e.is_dir)).collect();
        let want = [("Config", true), ("mods", true), ("saves", true), ("Apple.txt", false), ("options.txt", false)];
        assert_eq!(got, want.iter().map(|(n, d)| (n.to_string(), *d)).collect::<Vec<_>>());
    }

    #[test]
    fn list_top_counts_items_and_sizes() {
        let d = tempdir().unwrap();
        let inst = d.path().join("instances/pack-a");
        std::fs::create_dir_all(inst.join("mods")).unwrap();
        std::fs::write(inst.join("mods/a.jar"), vec![0u8; 100]).unwrap();
        std::fs::write(inst.join("mods/b.jar"), vec![0u8; 50]).unwrap();
        std::fs::write(inst.join("options.txt"), vec![0u8; 7]).unwrap();
        let top = list_top_in(d.path(), "pack-a");
        let mods = top.iter().find(|e| e.name == "mods").unwrap();
        assert_eq!((mods.items, mods.size), (Some(2), 150));
        let opt = top.iter().find(|e| e.name == "options.txt").unwrap();
        assert_eq!((opt.items, opt.size), (None, 7));
    }

    #[cfg(unix)]
    #[test]
    fn list_top_symlink_has_no_size() {
        let d = tempdir().unwrap();
        let outside = tempdir().unwrap();
        std::fs::write(outside.path().join("big"), vec![0u8; 5000]).unwrap();
        let inst = d.path().join("instances/pack-a");
        std::fs::create_dir_all(&inst).unwrap();
        std::os::unix::fs::symlink(outside.path(), inst.join("link")).unwrap();
        let top = list_top_in(d.path(), "pack-a");
        assert_eq!((top[0].size, top[0].items), (0, None));
    }

    #[test]
    fn list_top_missing_instance_is_empty() {
        let d = tempdir().unwrap();
        assert!(list_top_in(d.path(), "pack-a").is_empty());
        assert!(list_top_in(d.path(), "../x").is_empty());
    }
}
