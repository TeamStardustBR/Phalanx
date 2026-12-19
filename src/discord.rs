//! Presença do Discord ("Jogando Stardust RP"). Tudo é feito em segundo plano pela thread do jogo
//! e qualquer falha (Discord fechado, sem ID) é ignorada: a presença nunca atrapalha o launcher.
use discord_rich_presence::{DiscordIpc, DiscordIpcClient, activity::{Activity, Timestamps}};
use std::sync::Mutex;

/// ID da aplicação no Discord Developer Portal. Vazio = presença desligada.
const APP_ID: &str = "1583698225343369266";

static CLIENT: Mutex<Option<DiscordIpcClient>> = Mutex::new(None);

/// Mostra "Jogando {modpack}" com o tempo desde `start` (segundos Unix).
pub fn playing(modpack: &str, start: i64) {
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
    let a = Activity::new()
        .details(format!("Jogando {modpack}"))
        .timestamps(Timestamps::new().start(start));
    // se falhar (Discord foi fechado), descarta o cliente para reconectar na próxima vez
    if guard.as_mut().is_some_and(|c| c.set_activity(a).is_err()) {
        *guard = None;
    }
}

/// Tira a presença e fecha a conexão.
pub fn clear() {
    if let Some(mut c) = CLIENT.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = c.clear_activity();
        let _ = c.close();
    }
}
