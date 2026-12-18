//! Ícones dos modpacks: baixados em segundo plano, com cache em disco, nunca na thread da interface.
use anyhow::Result;
use eframe::egui;
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

/// Um ícone maior que isto (em bytes ou em pixels de lado) é recusado: o ícone de um modpack é pequeno.
const MAX_BYTES: usize = 2_000_000;
const MAX_SIDE: u32 = 512;
const ICON_HOST: &str = "cdn.modrinth.com";

/// Só `https` e só o CDN do Modrinth (nunca um host que o texto de um modpack escolheu).
pub fn icon_url_ok(url: &str) -> bool {
    reqwest::Url::parse(url).ok().is_some_and(|u| u.scheme() == "https" && u.host_str() == Some(ICON_HOST))
}

/// Arquivo de cache da URL: o sha1 dela dentro de `dir` (nunca sai da pasta, seja qual for a URL).
pub fn cache_file(dir: &Path, url: &str) -> PathBuf {
    dir.join(hex::encode(Sha1::digest(url.as_bytes())))
}

/// Decodifica o ícone. Confere o tamanho em bytes e as dimensões ANTES de decodificar de verdade.
pub fn decode_icon_bytes(bytes: &[u8]) -> Option<egui::ColorImage> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return None;
    }
    let rgba = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw()))
}

/// Bytes do ícone: do cache em disco, ou de `fetch` (que só é chamado se faltar e a URL for permitida).
pub fn load_icon_bytes(dir: &Path, url: &str, fetch: impl FnOnce(&str) -> Result<Vec<u8>>) -> Option<Vec<u8>> {
    if !icon_url_ok(url) {
        return None;
    }
    let path = cache_file(dir, url);
    if let Ok(bytes) = std::fs::read(&path) {
        if bytes.len() <= MAX_BYTES {
            return Some(bytes);
        }
    }
    let bytes = fetch(url).ok().filter(|b| b.len() <= MAX_BYTES)?;
    if std::fs::create_dir_all(dir).is_ok() {
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        if std::fs::write(&tmp, &bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
    Some(bytes)
}

enum Slot {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

/// Texturas de ícones por URL. `get` nunca bloqueia: o 1º pedido dispara a busca numa thread, os
/// seguintes devolvem `None` até a imagem chegar; uma falha não é tentada de novo a cada quadro.
pub struct IconCache {
    ctx: egui::Context,
    dir: PathBuf,
    slots: HashMap<String, Slot>,
    tx: Sender<(String, Option<egui::ColorImage>)>,
    rx: Receiver<(String, Option<egui::ColorImage>)>,
}

impl IconCache {
    pub fn new(ctx: &egui::Context) -> Self {
        Self::with_dir(ctx, crate::paths::data_dir().join("cache").join("icons"))
    }

    pub fn with_dir(ctx: &egui::Context, dir: PathBuf) -> Self {
        let (tx, rx) = channel();
        IconCache { ctx: ctx.clone(), dir, slots: HashMap::new(), tx, rx }
    }

    pub fn get(&mut self, url: &str) -> Option<egui::TextureHandle> {
        while let Ok((u, img)) = self.rx.try_recv() {
            let slot = match img {
                Some(ci) => Slot::Ready(self.ctx.load_texture(format!("icon:{u}"), ci, egui::TextureOptions::LINEAR)),
                None => Slot::Failed,
            };
            self.slots.insert(u, slot);
        }
        match self.slots.get(url) {
            Some(Slot::Ready(t)) => Some(t.clone()),
            Some(_) => None,
            None => {
                if icon_url_ok(url) {
                    self.slots.insert(url.to_string(), Slot::Loading);
                    spawn_fetch(self.dir.clone(), url.to_string(), self.tx.clone(), self.ctx.clone());
                } else {
                    self.slots.insert(url.to_string(), Slot::Failed);
                }
                None
            }
        }
    }

    #[cfg(test)]
    fn failed_count(&self) -> usize {
        self.slots.values().filter(|s| matches!(s, Slot::Failed)).count()
    }
}

/// Busca + decodifica numa thread de fundo e avisa a interface. Um ícone em cache que não decodifica é
/// apagado do cache (a próxima sessão baixa de novo).
fn spawn_fetch(dir: PathBuf, url: String, tx: Sender<(String, Option<egui::ColorImage>)>, ctx: egui::Context) {
    std::thread::spawn(move || {
        // um decoder que dê pânico numa imagem malformada não pode deixar o ícone "carregando" para sempre
        let img = std::panic::catch_unwind(|| load_icon_bytes(&dir, &url, fetch_blocking).and_then(|b| decode_icon_bytes(&b))).unwrap_or(None);
        if img.is_none() {
            let _ = std::fs::remove_file(cache_file(&dir, &url));
        }
        let _ = tx.send((url, img));
        ctx.request_repaint();
    });
}

fn fetch_blocking(url: &str) -> Result<Vec<u8>> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    rt.block_on(async {
        let client = crate::launcher::http_client()?;
        Ok(client.get(url).send().await?.error_for_status()?.bytes().await?.to_vec())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use tempfile::tempdir;

    const OK_URL: &str = "https://cdn.modrinth.com/data/vIwV18JX/icon.webp";

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::new(w, h))
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn icon_url_ok_table() {
        assert!(icon_url_ok(OK_URL));
        for bad in [
            "http://cdn.modrinth.com/data/x/y.webp",
            "https://evil.com/data/x/y.webp",
            "https://cdn.modrinth.com.evil.com/x.png",
            "https://cdn.modrinth.com@evil.com/x.png",
            "file:///etc/passwd",
            "",
        ] {
            assert!(!icon_url_ok(bad), "{bad}");
        }
    }

    #[test]
    fn cache_file_is_deterministic_and_distinct() {
        let d = Path::new("/c");
        assert_eq!(cache_file(d, OK_URL), cache_file(d, OK_URL));
        assert_ne!(cache_file(d, OK_URL), cache_file(d, "https://cdn.modrinth.com/data/other/icon.webp"));
        assert!(cache_file(d, "https://cdn.modrinth.com/../../etc/passwd").starts_with(d), "sempre dentro da pasta de cache");
    }

    #[test]
    fn decode_icon_bytes_accepts_png_and_rejects_garbage_and_oversize() {
        let img = decode_icon_bytes(&png(2, 2)).expect("png 2x2");
        assert_eq!(img.size, [2, 2]);
        assert!(decode_icon_bytes(b"lixo").is_none());
        assert!(decode_icon_bytes(&vec![0u8; 3_000_000]).is_none(), "mais de 2 MB");
        assert!(decode_icon_bytes(&png(1000, 1000)).is_none(), "mais de 512x512 pixels");
    }

    #[test]
    fn load_icon_bytes_hit_does_not_fetch() {
        let d = tempdir().unwrap();
        std::fs::write(cache_file(d.path(), OK_URL), b"do-cache").unwrap();
        let calls = Cell::new(0);
        let got = load_icon_bytes(d.path(), OK_URL, |_| {
            calls.set(calls.get() + 1);
            Ok(vec![1])
        });
        assert_eq!(got, Some(b"do-cache".to_vec()));
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn load_icon_bytes_miss_fetches_once_and_caches() {
        let d = tempdir().unwrap();
        let calls = Cell::new(0);
        let fetch = |_: &str| {
            calls.set(calls.get() + 1);
            Ok(b"baixado".to_vec())
        };
        assert_eq!(load_icon_bytes(d.path(), OK_URL, fetch), Some(b"baixado".to_vec()));
        assert_eq!(load_icon_bytes(d.path(), OK_URL, fetch), Some(b"baixado".to_vec()));
        assert_eq!(calls.get(), 1, "a 2ª vez sai do cache");
        assert!(cache_file(d.path(), OK_URL).is_file());
    }

    #[test]
    fn load_icon_bytes_offline() {
        let d = tempdir().unwrap();
        assert_eq!(load_icon_bytes(d.path(), OK_URL, |_| anyhow::bail!("sem rede")), None);
        assert!(!cache_file(d.path(), OK_URL).exists(), "falha não deixa arquivo no cache");
    }

    #[test]
    fn load_icon_bytes_refuses_foreign_host_without_fetching() {
        let d = tempdir().unwrap();
        let calls = Cell::new(0);
        let got = load_icon_bytes(d.path(), "https://evil.com/a.png", |_| {
            calls.set(calls.get() + 1);
            Ok(vec![1])
        });
        assert_eq!(got, None);
        assert_eq!(calls.get(), 0);
    }

    /// O ícone REAL do Stardust RP (webp sem perdas, 96×92 — não é quadrado): baixa, guarda em cache e decodifica.
    #[test]
    #[ignore = "usa a rede"]
    fn real_icon_downloads_caches_and_decodes() {
        let url = "https://cdn.modrinth.com/data/vIwV18JX/8c4839e0d89a42976c6c502cb69cbae4f9977e03_96.webp";
        let d = tempdir().unwrap();
        let bytes = load_icon_bytes(d.path(), url, fetch_blocking).expect("download");
        assert!(cache_file(d.path(), url).is_file());
        let img = decode_icon_bytes(&bytes).expect("decodificar o webp");
        assert_eq!(img.size, [96, 92]);
        // 2ª vez: sem rede (um fetch que falha não pode ser chamado)
        assert_eq!(load_icon_bytes(d.path(), url, |_| anyhow::bail!("não devia buscar")), Some(bytes));
    }

    #[test]
    fn load_icon_bytes_refuses_oversize_download() {
        let d = tempdir().unwrap();
        assert_eq!(load_icon_bytes(d.path(), OK_URL, |_| Ok(vec![0u8; 3_000_000])), None);
        assert!(!cache_file(d.path(), OK_URL).exists());
    }

    #[test]
    fn cache_turns_a_finished_decode_into_a_texture_and_never_retries_a_failure() {
        let d = tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut c = IconCache::with_dir(&ctx, d.path().to_path_buf());
        // um host proibido falha na hora, sem criar thread, e continua falho nos frames seguintes
        assert!(c.get("https://evil.com/a.png").is_none());
        assert!(c.get("https://evil.com/a.png").is_none());
        assert_eq!(c.failed_count(), 1);
        // uma decodificação pronta (vinda da thread de fundo) vira textura no próximo get
        c.tx.send((OK_URL.to_string(), decode_icon_bytes(&png(2, 2)))).unwrap();
        assert!(c.get(OK_URL).is_some());
        // uma decodificação que falhou marca a URL como falha, sem tentar de novo
        c.tx.send(("https://cdn.modrinth.com/data/z/x.png".to_string(), None)).unwrap();
        assert!(c.get("https://cdn.modrinth.com/data/z/x.png").is_none());
        assert_eq!(c.failed_count(), 2);
    }
}
