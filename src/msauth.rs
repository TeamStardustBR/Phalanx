//! Login com conta Microsoft (código de dispositivo): Microsoft → Xbox Live → XSTS → Minecraft.
//! Só fala com os hosts fixos abaixo; o refresh token fica em `<dados>/msa/<uuid>.token` (0600 no Unix).
use anyhow::{Context, Result, bail};
use reqwest::Client;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// ID do aplicativo registrado no Microsoft Entra (público, não é segredo).
const CLIENT_ID: &str = "44d5b768-93a5-4652-a228-6148506ff553";
const SCOPE: &str = "XboxLive.signin offline_access";
const OAUTH: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0";

pub struct DeviceCode {
    pub user_code: String,
    pub url: String,
    device_code: String,
    interval: u64,
    expires_in: u64,
}

/// Sessão pronta para o jogo.
pub struct Session {
    pub uuid: String,
    pub name: String,
    pub token: String,
}

/// Estado do login em andamento, lido pela interface.
pub enum LoginState {
    Idle,
    Code { user_code: String, url: String },
    Working,
    /// terminou: `(uuid, nome)` ou a mensagem de erro (consumida uma vez pela interface)
    Done(Result<(String, String), String>),
}

pub struct Login {
    pub state: Mutex<LoginState>,
    pub cancel: AtomicBool,
}

impl Default for Login {
    fn default() -> Self {
        Login { state: Mutex::new(LoginState::Idle), cancel: AtomicBool::new(false) }
    }
}

/// UUID do Minecraft: 32 hex. Vira nome de arquivo, então nada além disso passa.
pub fn valid_uuid(u: &str) -> bool {
    u.len() == 32 && u.chars().all(|c| c.is_ascii_hexdigit())
}

fn token_path(uuid: &str) -> Result<PathBuf> {
    if !valid_uuid(uuid) {
        bail!("uuid inválido");
    }
    Ok(crate::paths::data_dir().join("msa").join(format!("{uuid}.token")))
}

fn save_refresh(uuid: &str, token: &str) -> Result<()> {
    let p = token_path(uuid)?;
    std::fs::create_dir_all(p.parent().unwrap())?;
    let mut tmp = p.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, token)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, p)?;
    Ok(())
}

/// Apaga o token guardado (ao remover a conta).
pub fn forget(uuid: &str) {
    if let Ok(p) = token_path(uuid) {
        let _ = std::fs::remove_file(p);
    }
}

fn xsts_error(code: u64) -> &'static str {
    match code {
        2148916233 => "essa conta Microsoft não tem perfil Xbox; entre em minecraft.net uma vez para criá-lo",
        2148916235 => "o Xbox Live não está disponível no país dessa conta",
        2148916238 => "conta de menor de idade: um adulto precisa adicioná-la a uma Família da Microsoft",
        _ => "a Xbox recusou o login",
    }
}

async fn post_form(c: &Client, url: &str, form: &[(&str, &str)]) -> Result<(u16, Value)> {
    let r = c.post(url).form(form).send().await.context("sem resposta da Microsoft")?;
    let status = r.status().as_u16();
    Ok((status, r.json().await.unwrap_or(Value::Null)))
}

pub async fn start_device(c: &Client) -> Result<DeviceCode> {
    let (st, v) = post_form(c, &format!("{OAUTH}/devicecode"), &[("client_id", CLIENT_ID), ("scope", SCOPE)]).await?;
    if st != 200 {
        bail!("a Microsoft recusou o pedido de código ({})", v["error_description"].as_str().unwrap_or("?"));
    }
    Ok(DeviceCode {
        user_code: v["user_code"].as_str().context("resposta sem user_code")?.into(),
        url: v["verification_uri"].as_str().unwrap_or("https://microsoft.com/link").into(),
        device_code: v["device_code"].as_str().context("resposta sem device_code")?.into(),
        interval: v["interval"].as_u64().unwrap_or(5).clamp(1, 30),
        expires_in: v["expires_in"].as_u64().unwrap_or(900),
    })
}

/// Espera o usuário autorizar na página; devolve `(access, refresh)`.
async fn wait_for_user(c: &Client, d: &DeviceCode, cancel: &AtomicBool) -> Result<(String, String)> {
    let end = Instant::now() + Duration::from_secs(d.expires_in);
    let mut every = d.interval;
    while Instant::now() < end {
        tokio::time::sleep(Duration::from_secs(every)).await;
        if cancel.load(Ordering::Relaxed) {
            bail!("login cancelado");
        }
        let form = [("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("client_id", CLIENT_ID), ("device_code", &d.device_code)];
        let (_, v) = post_form(c, &format!("{OAUTH}/token"), &form).await?;
        if let (Some(a), Some(r)) = (v["access_token"].as_str(), v["refresh_token"].as_str()) {
            return Ok((a.into(), r.into()));
        }
        match v["error"].as_str().unwrap_or("") {
            "authorization_pending" => {}
            "slow_down" => every += 5,
            "authorization_declined" => bail!("você recusou o login"),
            "expired_token" => break,
            e => bail!("a Microsoft recusou o login ({e})"),
        }
    }
    bail!("o código expirou; tente de novo")
}

async fn refresh(c: &Client, refresh_token: &str) -> Result<(String, String)> {
    let form = [("grant_type", "refresh_token"), ("client_id", CLIENT_ID), ("refresh_token", refresh_token), ("scope", SCOPE)];
    let (_, v) = post_form(c, &format!("{OAUTH}/token"), &form).await?;
    match (v["access_token"].as_str(), v["refresh_token"].as_str()) {
        (Some(a), Some(r)) => Ok((a.into(), r.into())),
        _ => bail!("a sessão da Microsoft expirou; entre de novo no menu da conta"),
    }
}

async fn post_json(c: &Client, url: &str, body: Value) -> Result<(u16, Value)> {
    let r = c.post(url).json(&body).send().await.context("sem resposta do Xbox/Minecraft")?;
    let status = r.status().as_u16();
    Ok((status, r.json().await.unwrap_or(Value::Null)))
}

/// Token da Microsoft → sessão do Minecraft.
async fn minecraft_session(c: &Client, ms_access: &str) -> Result<Session> {
    let (st, xbl) = post_json(
        c,
        "https://user.auth.xboxlive.com/user/authenticate",
        json!({"Properties": {"AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": format!("d={ms_access}")},
               "RelyingParty": "http://auth.xboxlive.com", "TokenType": "JWT"}),
    )
    .await?;
    let xbl_token = xbl["Token"].as_str().filter(|_| st == 200).context("o Xbox Live recusou o login")?;
    let (st, xsts) = post_json(
        c,
        "https://xsts.auth.xboxlive.com/xsts/authorize",
        json!({"Properties": {"SandboxId": "RETAIL", "UserTokens": [xbl_token]},
               "RelyingParty": "rp://api.minecraftservices.com/", "TokenType": "JWT"}),
    )
    .await?;
    if st != 200 {
        bail!(xsts_error(xsts["XErr"].as_u64().unwrap_or(0)));
    }
    let xsts_token = xsts["Token"].as_str().context("XSTS sem token")?;
    let uhs = xsts["DisplayClaims"]["xui"][0]["uhs"].as_str().context("XSTS sem uhs")?;
    let (st, mc) = post_json(
        c,
        "https://api.minecraftservices.com/authentication/login_with_xbox",
        json!({"identityToken": format!("XBL3.0 x={uhs};{xsts_token}")}),
    )
    .await?;
    if st == 403 {
        bail!("o Minecraft recusou este aplicativo (a Mojang ainda não aprovou o Client ID)");
    }
    let token = mc["access_token"].as_str().filter(|_| st == 200).context("o Minecraft recusou o login")?;
    let r = c.get("https://api.minecraftservices.com/minecraft/profile").bearer_auth(token).send().await.context("sem resposta do Minecraft")?;
    if r.status().as_u16() == 404 {
        bail!("essa conta Microsoft não tem o Minecraft Java");
    }
    let p: Value = r.json().await.context("perfil ilegível")?;
    let uuid = p["id"].as_str().filter(|u| valid_uuid(u)).context("perfil sem uuid")?;
    let name = p["name"].as_str().context("perfil sem nome")?;
    Ok(Session { uuid: uuid.into(), name: name.into(), token: token.into() })
}

/// Login completo: `on_code` recebe o código para mostrar ao usuário. Guarda o refresh token.
pub async fn login(c: &Client, on_code: impl Fn(&DeviceCode), cancel: &AtomicBool) -> Result<(String, String)> {
    let d = start_device(c).await?;
    on_code(&d);
    let (access, refresh_token) = wait_for_user(c, &d, cancel).await?;
    let s = minecraft_session(c, &access).await?;
    save_refresh(&s.uuid, &refresh_token)?;
    Ok((s.uuid, s.name))
}

/// Sessão nova para uma conta já conectada (usa e renova o refresh token guardado).
pub async fn session(c: &Client, uuid: &str) -> Result<Session> {
    let saved = std::fs::read_to_string(token_path(uuid)?).context("a conta Microsoft perdeu o login; entre de novo no menu da conta")?;
    let (access, new_refresh) = refresh(c, saved.trim()).await?;
    save_refresh(uuid, &new_refresh)?;
    let s = minecraft_session(c, &access).await?;
    if s.uuid != uuid {
        bail!("o login devolveu outra conta");
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_becomes_a_file_name_so_only_hex_passes() {
        assert!(valid_uuid("069a79f444e94726a5befca90e38aaf5"));
        assert!(!valid_uuid("../../etc/passwd"));
        assert!(!valid_uuid("069a79f4-44e9-4726-a5be-fca90e38aaf5"));
        assert!(token_path("../x").is_err());
    }

    #[test]
    fn known_xsts_errors_are_explained_in_portuguese() {
        assert!(xsts_error(2148916233).contains("perfil Xbox"));
        assert!(xsts_error(2148916238).contains("menor"));
        assert_eq!(xsts_error(1), "a Xbox recusou o login");
    }
}
