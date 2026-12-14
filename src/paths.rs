//! Onde o launcher guarda seus arquivos (a pasta de dados do aplicativo).
use std::path::{Path, PathBuf};

/// Torna o caminho absoluto a partir de `cwd`. O jogo roda com a pasta do modpack como diretório
/// atual, então um caminho relativo (ex.: `PHALANX_DATA_DIR=run`) quebraria o classpath.
pub fn absolutize(p: PathBuf, cwd: &Path) -> PathBuf {
    if p.is_absolute() { p } else { cwd.join(p) }
}

/// Regra da pasta de dados (pura, para testar): a variável de ambiente vence (se não for vazia);
/// senão a pasta de dados do sistema + `Phalanx`; sem isso, `./Phalanx`.
pub fn resolve_data_dir(env: Option<&str>, platform: Option<PathBuf>) -> PathBuf {
    if let Some(e) = env.filter(|e| !e.is_empty()) {
        return PathBuf::from(e);
    }
    match platform {
        Some(p) => p.join("Phalanx"),
        None => PathBuf::from("Phalanx"),
    }
}

/// Pasta de dados do aplicativo: `PHALANX_DATA_DIR`, ou `<dados do sistema>/Phalanx`
/// (Linux `~/.local/share`, Windows `%APPDATA%`, macOS `~/Library/Application Support`).
pub fn data_dir() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_default();
    absolutize(resolve_data_dir(std::env::var("PHALANX_DATA_DIR").ok().as_deref(), dirs::data_dir()), &cwd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn env_wins() {
        assert_eq!(
            resolve_data_dir(Some("/x/y"), Some("/home/u/.local/share".into())),
            PathBuf::from("/x/y")
        );
    }

    #[test]
    fn platform_dir_gets_app_folder() {
        assert_eq!(
            resolve_data_dir(None, Some("/home/u/.local/share".into())),
            PathBuf::from("/home/u/.local/share/Phalanx")
        );
    }

    #[test]
    fn empty_env_is_ignored() {
        assert_eq!(resolve_data_dir(Some(""), Some("/d".into())), PathBuf::from("/d/Phalanx"));
    }

    #[test]
    fn relative_data_dir_is_made_absolute() {
        // o jogo roda com a pasta do modpack como diretório atual: caminho relativo quebraria o classpath
        assert_eq!(absolutize(PathBuf::from("run"), Path::new("/home/u/proj")), PathBuf::from("/home/u/proj/run"));
        assert_eq!(absolutize(PathBuf::from("/abs/x"), Path::new("/home/u/proj")), PathBuf::from("/abs/x"));
        assert_eq!(absolutize(resolve_data_dir(None, None), Path::new("/c")), PathBuf::from("/c/Phalanx"));
    }

    #[test]
    fn data_dir_fallback_without_home() {
        assert_eq!(resolve_data_dir(None, None), PathBuf::from("Phalanx"));
    }
}
