# Perfil e contas Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (inline). Steps use checkbox syntax.

**Goal:** Contas offline com menu de perfil e barra lateral com Perfil + engrenagem embaixo.
**Architecture:** `src/accounts.rs` (dados, regras, persistência), `src/ui_profile.rs` (`impl App`: página Perfil), mudanças em `nav` e no painel direito de `src/main.rs`.
**Tech Stack:** Rust 2024, egui 0.37, serde_json, tempfile (dev).
**Spec:** `docs/superpowers/specs/2026-11-27-perfil-contas-design.md`

## Global Constraints
- Nick válido = `launcher::valid_nick` (3–16, `[A-Za-z0-9_]`). Última conta nunca é removida. Zero warnings, sem `allow(dead_code)`. Textos em português. Commits na branch `perfil-contas`.

## Review Focus
1. `accounts.json` ausente/corrompido/vazio/com nick inválido ou duplicado: nunca derruba; sempre sobra ao menos uma conta (Task 1 `load_*`).
2. Remover a conta ativa passa a ativa para outra; remover a última é recusado (Task 1).
3. Trocar/remover conta durante jogo ou instalação é bloqueado (Task 3 `can_switch_account`).

### Task 1: Dados das contas (`src/accounts.rs`)
**Files:** Create `src/accounts.rs`; Modify `src/main.rs` (`mod accounts;`).
**Interfaces — Produces:** `Kind { Offline }` (serde `lowercase`); `Account { id: String, name: String, kind: Kind }`; `Accounts` com `load_in(path, fallback_nick: &str) -> Accounts` (ausente/corrompido → uma conta offline com `fallback_nick` (se inválido, "Player")); `save_in(&self, path) -> Result<()>` (atômico); `list() -> &[Account]`; `active() -> &Account`; `set_active(id) -> Result<(), AccountError>`; `add_offline(name) -> Result<String /*id*/, AccountError>`; `remove(id) -> Result<(), AccountError>`; `accounts_path() -> PathBuf`; `AccountError { InvalidName, Duplicate, NotFound, LastOne }` com `Display` em português; `initial(name) -> char` (primeira letra maiúscula).
- [ ] Step 1: testes (RED): `load_missing_uses_fallback_nick`, `load_corrupt_or_empty_or_invalid_keeps_one_account`, `load_drops_invalid_and_duplicate_names_keeps_active`, `add_offline_validates_and_rejects_duplicates_case_insensitive`, `remove_active_moves_active`, `remove_last_refused`, `set_active_unknown_is_error`, `save_roundtrip_is_atomic`, `initial_examples`.
- [ ] Step 2: `cargo test accounts::` → FAIL. Step 3: implementar. Step 4: PASS. Step 5: commit `feat: contas do jogador`.

### Task 2: Barra lateral (Perfil + engrenagem embaixo)
**Files:** Modify `src/main.rs` (`nav`, `Page::Profile`, estado `accounts: accounts::Accounts`), `src/ui_profile.rs` (placeholder).
**Interfaces — Produces:** `Page::Profile`; `nav` com topo [Jogar, Descobrir] e rodapé [Perfil, Ajustes] (layout `bottom_up`), ícone de engrenagem (círculo + dentes) para Ajustes, círculo com a inicial para Perfil; cápsula de seleção funciona nos 4 itens; gancho `PHALANX_PAGE=profile`.
- [ ] Steps: implementar; `cargo test`; screenshot da barra nos 4 estados; commit `feat: perfil e engrenagem na barra lateral`.

### Task 3: Tela Perfil e painel direito
**Files:** Create `src/ui_profile.rs`; Modify `src/main.rs` (painel direito, sincronia nick↔conta ativa).
**Interfaces — Produces:** `ui_profile::can_switch_account(busy: bool) -> bool`; `App::profile_page(ui)`; ao mudar a conta ativa: `cfg.nick = active.name` + `save_config` + `accounts.save_in`.
- [ ] Step 1: teste (RED) `can_switch_account_blocked_while_busy`. Step 2: FAIL. Step 3: implementar a página (lista, Usar, Remover… com confirmação e Cancelar, adicionar offline com erro em português, Microsoft desligado com a nota) e trocar "Jogando como" por nome da conta ativa clicável. Step 4: `cargo test`; screenshots (lista, erro de nick, confirmação de remover, estreito). Step 5: commit `feat: tela de perfil com contas offline`.

### Task 4: Verificação final
- [ ] `cargo build` sem warnings, `cargo test` verde, primeiro uso migra o nick de `config.json` (rodar com `PHALANX_DATA_DIR` novo e `config.json` com nick "Lucas"); jogar com a conta ativa usa o nick certo (`--dry` mostra `auth_player_name`).
