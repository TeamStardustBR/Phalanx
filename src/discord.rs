//! Presença do Discord ("Jogando Stardust RP"). Tudo é feito em segundo plano pela thread do jogo
//! e qualquer falha (Discord fechado, sem ID) é ignorada: a presença nunca atrapalha o launcher.
use discord_rich_presence::{DiscordIpc, DiscordIpcClient, activity::{Activity, Timestamps}};
use std::sync::Mutex;

/// ID da aplicação no Discord Developer Portal. Vazio = presença desligada.
const APP_ID: &str = "1583698225343369266";

static CLIENT: Mutex<Option<DiscordIpcClient>> = Mutex::new(None);

static OPENED: std::sync::OnceLock<i64> = std::sync::OnceLock::new();

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Launcher aberto, sem jogo: "No launcher" com o tempo desde que ele abriu.
pub fn idle() {
    show("No launcher", *OPENED.get_or_init(now));
}

/// Jogo aberto: "Jogando {modpack}" com o tempo de jogo.
pub fn playing(modpack: &str) {
    show(&format!("Jogando {modpack}"), now());
}

fn show(details: &str, start: i64) {
    if APP_ID.is_empty() {
        return;
    }
    let mut guard = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let mut c = DiscordIpcClient::new(APP_ID);
        if c.connect().is_err() {
            return;
        }
        *guard = Some(c);
    }
    let a = Activity::new().details(details).timestamps(Timestamps::new().start(start));
    // se falhar (Discord foi fechado), descarta o cliente para reconectar na próxima vez
    if guard.as_mut().is_some_and(|c| c.set_activity(a).is_err()) {
        *guard = None;
    }
}
