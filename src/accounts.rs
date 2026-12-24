//! Contas do jogador: offline e Microsoft (o token da Microsoft fica em `msauth`, não aqui).
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Tipo da conta. Na Microsoft o id é `ms-<uuid>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Offline,
    Microsoft,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountError {
    InvalidName,
    Duplicate,
    NotFound,
}

impl std::fmt::Display for AccountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AccountError::InvalidName => "o nome deve ter de 3 a 16 letras, números ou _",
            AccountError::Duplicate => "já existe uma conta com esse nome",
            AccountError::NotFound => "conta não encontrada",
        })
    }
}

#[derive(Serialize, Deserialize)]
struct FileFormat {
    active: String,
    accounts: Vec<Account>,
}

/// As contas e qual está em uso. Sempre tem pelo menos uma.
#[derive(Debug, Clone, PartialEq)]
pub struct Accounts {
    list: Vec<Account>,
    active: String,
    /// o arquivo existe mas não foi lido: não grava por cima dele
    unreadable: bool,
}

pub fn accounts_path() -> PathBuf {
    crate::paths::data_dir().join("accounts.json")
}

/// Primeira letra em maiúscula (para o círculo do avatar); `?` se o nome está vazio.
pub fn initial(name: &str) -> char {
    name.chars().next().map_or('?', |c| c.to_uppercase().next().unwrap_or(c))
}

fn offline_account(name: &str) -> Account {
    Account { id: format!("offline-{}", name.to_ascii_lowercase()), name: name.to_string(), kind: Kind::Offline }
}

impl Accounts {
    /// Uma conta offline só (nick inválido vira `Player`).
    pub fn default_with(nick: &str) -> Accounts {
        let name = if crate::launcher::valid_nick(nick) { nick } else { "Player" };
        let acc = offline_account(name);
        Accounts { active: acc.id.clone(), list: vec![acc], unreadable: false }
    }

    /// Lê o arquivo; ausente, corrompido ou sem conta válida vira uma conta com `fallback_nick`.
    /// Nomes inválidos e repetidos (sem diferenciar maiúsculas) são descartados.
    pub fn load_in(path: &Path, fallback_nick: &str) -> Accounts {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Accounts::default_with(fallback_nick),
            Err(_) => return Accounts { unreadable: true, ..Accounts::default_with(fallback_nick) },
        };
        // lê conta por conta: uma entrada que esta versão não entende (ex.: um tipo futuro) não leva as outras junto
        let value: Option<serde_json::Value> = serde_json::from_slice(&bytes).ok();
        let entries: Vec<serde_json::Value> = value.as_ref().and_then(|v| v["accounts"].as_array().cloned()).unwrap_or_default();
        let parsed: Vec<Option<Account>> = entries.into_iter().map(|e| serde_json::from_value(e).ok()).collect();
        let active_id = value.as_ref().and_then(|v| v["active"].as_str()).unwrap_or("").to_string();
        let mut list: Vec<Account> = Vec::new();
        let mut lost = value.is_none() || parsed.iter().any(Option::is_none);
        for a in parsed.into_iter().flatten() {
            let dup = list.iter().any(|x| x.name.eq_ignore_ascii_case(&a.name) || x.id == a.id);
            if crate::launcher::valid_nick(&a.name) && !dup {
                list.push(a);
            } else {
                lost = true;
            }
        }
        if lost && !bytes.is_empty() {
            // algo não foi aproveitado: guarda o original antes que a próxima gravação o sobrescreva
            let mut bak = path.as_os_str().to_owned();
            bak.push(".bak");
            let _ = std::fs::write(bak, &bytes);
        }
        if list.is_empty() {
            return Accounts::default_with(fallback_nick);
        }
        let active = if list.iter().any(|a| a.id == active_id) { active_id } else { list[0].id.clone() };
        Accounts { list, active, unreadable: false }
    }

    /// Grava em `.tmp` e renomeia.
    pub fn save_in(&self, path: &Path) -> anyhow::Result<()> {
        if self.unreadable {
            anyhow::bail!("não consegui ler {}; não vou sobrescrevê-lo", path.display());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = FileFormat { active: self.active.clone(), accounts: self.list.clone() };
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&file)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn list(&self) -> &[Account] {
        &self.list
    }

    pub fn active(&self) -> &Account {
        self.list.iter().find(|a| a.id == self.active).unwrap_or(&self.list[0])
    }

    pub fn set_active(&mut self, id: &str) -> Result<(), AccountError> {
        if !self.list.iter().any(|a| a.id == id) {
            return Err(AccountError::NotFound);
        }
        self.active = id.to_string();
        Ok(())
    }

    /// Adiciona uma conta offline (não vira a ativa). Devolve o id.
    pub fn add_offline(&mut self, name: &str) -> Result<String, AccountError> {
        if !crate::launcher::valid_nick(name) {
            return Err(AccountError::InvalidName);
        }
        if self.list.iter().any(|a| a.name.eq_ignore_ascii_case(name)) {
            return Err(AccountError::Duplicate);
        }
        let acc = offline_account(name);
        let id = acc.id.clone();
        self.list.push(acc);
        Ok(id)
    }

    /// Adiciona (ou atualiza o nome de) uma conta Microsoft; substitui a offline de mesmo nick. Devolve o id.
    pub fn add_microsoft(&mut self, uuid: &str, name: &str) -> Result<String, AccountError> {
        if !crate::launcher::valid_nick(name) || !crate::msauth::valid_uuid(uuid) {
            return Err(AccountError::InvalidName);
        }
        let id = format!("ms-{uuid}");
        if self.list.iter().any(|a| a.kind == Kind::Microsoft && a.id != id && a.name.eq_ignore_ascii_case(name)) {
            return Err(AccountError::Duplicate);
        }
        if let Some(pos) = self.list.iter().position(|a| a.kind == Kind::Offline && a.name.eq_ignore_ascii_case(name)) {
            if self.list.remove(pos).id == self.active {
                self.active = id.clone();
            }
        }
        match self.list.iter_mut().find(|a| a.id == id) {
            Some(a) => a.name = name.to_string(),
            None => self.list.push(Account { id: id.clone(), name: name.to_string(), kind: Kind::Microsoft }),
        }
        Ok(id)
    }

    /// Remove uma conta; se era a ativa, a primeira restante passa a ser. No lugar da última entra a offline `Player`.
    pub fn remove(&mut self, id: &str) -> Result<(), AccountError> {
        let Some(pos) = self.list.iter().position(|a| a.id == id) else { return Err(AccountError::NotFound) };
        self.list.remove(pos);
        if self.list.is_empty() {
            self.list.push(offline_account("Player"));
        }
        if self.active == id {
            self.active = self.list[0].id.clone();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn unreadable_file_is_never_overwritten() {
        let d = tempdir().unwrap();
        let dir_as_file = d.path().join("accounts.json");
        std::fs::create_dir(&dir_as_file).unwrap();
        let a = Accounts::load_in(&dir_as_file, "Stella");
        assert!(a.save_in(&dir_as_file).is_err());
    }

    fn names(a: &Accounts) -> Vec<&str> {
        a.list().iter().map(|x| x.name.as_str()).collect()
    }

    #[test]
    fn load_missing_uses_fallback_nick() {
        let d = tempdir().unwrap();
        let a = Accounts::load_in(&d.path().join("accounts.json"), "Lucas");
        assert_eq!(names(&a), vec!["Lucas"]);
        assert_eq!(a.active().name, "Lucas");
        let a = Accounts::load_in(&d.path().join("accounts.json"), "x!");
        assert_eq!(names(&a), vec!["Player"], "fallback inválido vira Player");
    }

    #[test]
    fn load_corrupt_or_empty_or_invalid_keeps_one_account() {
        let d = tempdir().unwrap();
        let p = d.path().join("accounts.json");
        for body in ["{{ nao e json", r#"{"active":"x","accounts":[]}"#, r#"{"active":"x","accounts":[{"id":"x","name":"a b","kind":"offline"}]}"#] {
            std::fs::write(&p, body).unwrap();
            let a = Accounts::load_in(&p, "Lucas");
            assert_eq!(names(&a), vec!["Lucas"], "{body}");
        }
    }

    #[test]
    fn load_drops_invalid_and_duplicate_names_keeps_active() {
        let d = tempdir().unwrap();
        let p = d.path().join("accounts.json");
        let body = r#"{"active":"offline-bob","accounts":[
            {"id":"offline-ana","name":"Ana","kind":"offline"},
            {"id":"offline-ana2","name":"ana","kind":"offline"},
            {"id":"offline-bad","name":"..","kind":"offline"},
            {"id":"offline-bob","name":"Bob","kind":"offline"}]}"#;
        std::fs::write(&p, body).unwrap();
        let a = Accounts::load_in(&p, "Lucas");
        assert_eq!(names(&a), vec!["Ana", "Bob"]);
        assert_eq!(a.active().name, "Bob");
        std::fs::write(&p, body.replace("offline-bob\",\"accounts", "nao-existe\",\"accounts")).unwrap();
        assert_eq!(Accounts::load_in(&p, "Lucas").active().name, "Ana", "ativa inexistente cai na primeira");
    }

    #[test]
    fn add_offline_validates_and_rejects_duplicates_case_insensitive() {
        let mut a = Accounts::default_with("Lucas");
        assert_eq!(a.add_offline("ab"), Err(AccountError::InvalidName));
        assert_eq!(a.add_offline("com espaco"), Err(AccountError::InvalidName));
        assert_eq!(a.add_offline("lucas"), Err(AccountError::Duplicate));
        let id = a.add_offline("Ana_1").unwrap();
        assert_eq!(names(&a), vec!["Lucas", "Ana_1"]);
        assert_eq!(a.active().name, "Lucas", "adicionar não troca a conta ativa");
        a.set_active(&id).unwrap();
        assert_eq!(a.active().name, "Ana_1");
    }

    #[test]
    fn remove_active_moves_active() {
        let mut a = Accounts::default_with("Lucas");
        let ana = a.add_offline("Ana").unwrap();
        let lucas = a.list()[0].id.clone();
        a.remove(&lucas).unwrap();
        assert_eq!(names(&a), vec!["Ana"]);
        assert_eq!(a.active().id, ana);
    }

    #[test]
    fn remove_last_becomes_player_and_unknown_is_error() {
        let mut a = Accounts::default_with("Lucas");
        let id = a.list()[0].id.clone();
        a.remove(&id).unwrap();
        assert_eq!((names(&a), a.active().name.as_str()), (vec!["Player"], "Player"));
        a.add_offline("Ana").unwrap();
        assert_eq!(a.remove("nao-existe"), Err(AccountError::NotFound));
        assert_eq!(a.set_active("nao-existe"), Err(AccountError::NotFound));
    }

    #[test]
    fn save_roundtrip_is_atomic() {
        let d = tempdir().unwrap();
        let p = d.path().join("sub/accounts.json");
        let mut a = Accounts::default_with("Lucas");
        let ana = a.add_offline("Ana").unwrap();
        a.set_active(&ana).unwrap();
        a.save_in(&p).unwrap();
        assert!(!d.path().join("sub/accounts.json.tmp").exists());
        let b = Accounts::load_in(&p, "x");
        assert_eq!((names(&b), b.active().name.as_str()), (vec!["Lucas", "Ana"], "Ana"));
    }

    #[test]
    fn initial_examples() {
        assert_eq!(initial("lucas"), 'L');
        assert_eq!(initial("_x"), '_');
        assert_eq!(initial(""), '?');
    }

    #[test]
    fn error_messages_are_in_portuguese() {
        assert!(AccountError::InvalidName.to_string().contains("3 a 16"));
    }

    #[test]
    fn load_unknown_kind_keeps_the_other_accounts_and_backs_up_the_file() {
        let d = tempdir().unwrap();
        let p = d.path().join("accounts.json");
        let json = r#"{"active":"offline-lucas","accounts":[
            {"id":"offline-lucas","name":"Lucas","kind":"offline"},
            {"id":"x-1","name":"Fulano","kind":"futuro"},
            {"id":"offline-amigo","name":"Amigo","kind":"offline"}]}"#;
        std::fs::write(&p, json).unwrap();
        let a = Accounts::load_in(&p, "Player");
        assert_eq!(names(&a), vec!["Lucas", "Amigo"]);
        assert_eq!(a.active().name, "Lucas");
        assert_eq!(std::fs::read_to_string(d.path().join("accounts.json.bak")).unwrap(), json, "o original fica guardado antes de qualquer gravação");
    }

    #[test]
    fn add_microsoft_rejects_bad_uuid_and_name_clash_and_updates_renamed() {
        let mut a = Accounts::default_with("Lucas");
        let u = "069a79f444e94726a5befca90e38aaf5";
        assert_eq!(a.add_microsoft("../x", "Notch"), Err(AccountError::InvalidName));
        let id = a.add_microsoft(u, "Notch").unwrap();
        assert_eq!(id, format!("ms-{u}"));
        assert_eq!(a.add_microsoft(u, "Notch2").unwrap(), id);
        assert_eq!(names(&a), vec!["Lucas", "Notch2"]);
    }

    #[test]
    fn add_microsoft_replaces_offline_with_same_nick() {
        let (u, u2) = ("069a79f444e94726a5befca90e38aaf5", "169a79f444e94726a5befca90e38aaf5");
        let mut a = Accounts::default_with("lucas");
        a.add_offline("Ana").unwrap();
        let id = a.add_microsoft(u, "Lucas").unwrap();
        assert_eq!(names(&a), vec!["Ana", "Lucas"]);
        assert_eq!(a.active().id, id, "a offline estava em uso: a Microsoft assume");
        assert_eq!(a.add_microsoft(u2, "Lucas"), Err(AccountError::Duplicate), "outra conta Microsoft não é substituída");
        // conta já conectada que mudou de nick para o de uma offline que não está em uso
        a.add_offline("Bob").unwrap();
        a.set_active("offline-ana").unwrap();
        a.add_microsoft(u, "Bob").unwrap();
        assert_eq!((names(&a), a.active().name.as_str()), (vec!["Ana", "Bob"], "Ana"));
    }

    #[test]
    fn load_unparseable_file_is_backed_up_but_missing_file_is_not() {
        let d = tempdir().unwrap();
        let p = d.path().join("accounts.json");
        assert_eq!(names(&Accounts::load_in(&p, "Lucas")), vec!["Lucas"]);
        assert!(!d.path().join("accounts.json.bak").exists());
        std::fs::write(&p, "{{ quebrado").unwrap();
        assert_eq!(names(&Accounts::load_in(&p, "Lucas")), vec!["Lucas"]);
        assert_eq!(std::fs::read_to_string(d.path().join("accounts.json.bak")).unwrap(), "{{ quebrado");
    }
}
