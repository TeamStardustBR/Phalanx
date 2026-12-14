# Etapa 1 — Pasta de dados e Java automático: plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** O launcher passa a guardar tudo numa pasta de dados do sistema (`Phalanx`) e a baixar sozinho o Java certo da Mojang, sem o jogador instalar nada.

**Architecture:** Um módulo `paths` resolve a pasta de dados; um módulo `java_runtime` baixa o runtime oficial (catálogo → manifesto → arquivos verificados por sha1) para `runtime/<componente>/` com instalação atômica; `launcher::prepare` passa a escolher o Java (caminho configurado > runtime da Mojang > Java do sistema) e devolve o caminho em `Launch.java`.

**Tech Stack:** Rust 2024, tokio, reqwest, serde_json, sha1 (já no projeto); novo: `dirs`; só em testes: `tempfile`.

**Spec:** `docs/superpowers/specs/2026-11-26-modpack-library-design.md` (seções 1 e 2 e “Etapas”, linha 1).

## Global Constraints

- Plataformas-alvo: Linux, Windows e macOS; usar a chave de plataforma da Mojang, nunca `linux` fixo.
- Pasta de dados: `PHALANX_DATA_DIR` se definida; senão `dirs::data_dir()/Phalanx`; sem isso, `./Phalanx`. Sem migração automática de `./run`.
- Hosts permitidos para o Java: `launchermeta.mojang.com`, `piston-meta.mojang.com`, `piston-data.mojang.com` (só `https`).
- Cada arquivo do runtime é verificado por sha1; caminho com `..` ou absoluto vindo do manifesto é rejeitado.
- Ordem de escolha do Java: caminho configurado pelo jogador > runtime da Mojang > Java do sistema.
- Executável: `bin/java` (Linux), `bin/java.exe` (Windows), `jre.bundle/Contents/Home/bin/java` (macOS).
- Instalação atômica: baixa em `runtime/<componente>.part`, grava `.complete`, renomeia. Runtime já completo **não usa a rede**.
- A barra de progresso ganha a etapa “Baixando o Java” (total passa de 4 para 5 etapas).
- Dependências novas: `dirs` (e `tempfile` só como dev-dependency).
- O usuário ainda não pediu commits e o repositório não tem nenhum commit: **confirmar com ele antes do primeiro commit** (Task 1, passo 1).
- `Cargo.toml` já contém dependências que este plano não usa (`window-vibrancy`, `wayland-*`, `raw-window-handle`): não mexer nelas.

## Review Focus

Entradas e falhas que o desenho implica e que um jogador encontraria; cada uma tem seu teste na task indicada.

1. Download interrompido deixa `runtime/<comp>.part` ou uma pasta sem `.complete`: na próxima vez não pode ser tratado como instalado (Task 3, `reset_install_dirs_*`).
2. Manifesto com caminho `../x`, absoluto, URL de host não permitido, ou link que escapa da pasta do runtime (Task 2, `parse_manifest_rejects_*`, `link_target_ok_*`).
3. Plataforma sem runtime da Mojang (Linux ARM64): cai no Java do sistema, sem travar (Task 2, `platform_key_unsupported`, `choose_java_falls_back_to_system`).
4. Pasta de dados inexistente, sem `HOME`, ou não gravável: erro dizendo qual caminho falhou (Task 1 `data_dir_fallback_without_home`; Task 3 `ensure_runtime_in_reports_unwritable_base`).
5. Sem internet com o runtime já instalado: jogar não pode falhar por rede (Task 3, `ensure_runtime_in_is_offline_when_complete`).
6. O Java configurado em Ajustes continua mandando mesmo existindo o runtime (Task 2, `choose_java_prefers_custom`).

## Estrutura de arquivos

- Criar `src/paths.rs` — resolve a pasta de dados. Uma responsabilidade: onde ficam os arquivos.
- Criar `src/java_runtime.rs` — plataforma, manifesto, instalação e escolha do Java.
- Modificar `src/launcher.rs` — visibilidade de `Job`/`Algo`/`ensure_all`/`safe_rel`, `prepare`, `Launch`, `run_game`, progresso, `cache_dir`.
- Modificar `src/main.rs` — `mod`s, `root()`, chamadas a `prepare`/`run_game`, barra de progresso, rótulo do campo Java.
- Modificar `Cargo.toml`, `.gitignore`.

---

### Task 1: Pasta de dados do aplicativo

**Files:**
- Create: `src/paths.rs`
- Modify: `Cargo.toml`, `.gitignore`, `src/main.rs:5,57-58,254`, `src/launcher.rs:406,593`

**Interfaces:**
- Produces: `paths::resolve_data_dir(env: Option<&str>, platform: Option<PathBuf>) -> PathBuf` e `paths::data_dir() -> PathBuf`. Todo código que antes usava `current_dir()/run` passa a chamar `paths::data_dir()`.

- [ ] **Step 1: Pedir autorização e fazer o commit-base**

Perguntar ao usuário se pode commitar. Se sim: acrescentar `/run` e `*.log` ao `.gitignore` (já tem `/target`) e rodar `git add -A && git commit -m "chore: baseline do protótipo do launcher"`. Se não, seguir sem commits (pular os passos “Commit” de todas as tasks).

- [ ] **Step 2: Escrever os testes que falham** em `src/paths.rs` (`#[cfg(test)] mod tests`)

```rust
#[test] fn env_wins() { assert_eq!(resolve_data_dir(Some("/x/y"), Some("/home/u/.local/share".into())), PathBuf::from("/x/y")); }
#[test] fn platform_dir_gets_app_folder() { assert_eq!(resolve_data_dir(None, Some("/home/u/.local/share".into())), PathBuf::from("/home/u/.local/share/Phalanx")); }
#[test] fn empty_env_is_ignored() { assert_eq!(resolve_data_dir(Some(""), Some("/d".into())), PathBuf::from("/d/Phalanx")); }
#[test] fn data_dir_fallback_without_home() { assert_eq!(resolve_data_dir(None, None), PathBuf::from("Phalanx")); }
```

- [ ] **Step 3: Rodar e ver falhar**

Run: `cargo test paths:: 2>&1 | tail -5` — Expected: erro de compilação (função não existe).

- [ ] **Step 4: Implementar** `resolve_data_dir` (função pura, regra da Global Constraints) e `data_dir()` (lê `PHALANX_DATA_DIR` e `dirs::data_dir()`). `cargo add dirs`; `cargo add --dev tempfile`. Declarar `mod paths;` em `main.rs`.

- [ ] **Step 5: Trocar os usos**: `main.rs` `fn root()` passa a devolver `paths::data_dir()`; `launcher.rs` `prepare` (`let root = …`) e `cache_dir()` usam `crate::paths::data_dir()` (este com `.join("cache")`).

- [ ] **Step 6: Verificar**

Run: `cargo test paths:: && cargo build && grep -rn '"run"' src`
Expected: 4 testes passam, compila, e o `grep` não imprime nada.

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml Cargo.lock .gitignore src/paths.rs src/main.rs src/launcher.rs
git commit -m "feat: pasta de dados do aplicativo (PHALANX_DATA_DIR ou dirs/Phalanx)"
```

---

### Task 2: Java — plataforma, manifesto e escolha (funções puras)

**Files:**
- Create: `src/java_runtime.rs`
- Modify: `src/main.rs` (declarar `mod java_runtime;`), `src/launcher.rs` (`fn safe_rel` → `pub(crate) fn safe_rel`)
- Test: dentro de `src/java_runtime.rs`

**Interfaces:**
- Produces:
```rust
pub const MOJANG_HOSTS: &[&str] = &["launchermeta.mojang.com", "piston-meta.mojang.com", "piston-data.mojang.com"];
pub fn platform_key(os: &str, arch: &str) -> Option<&'static str>;
pub fn java_exe_rel(os: &str) -> &'static str;
pub enum Entry { Dir { path: String }, File { path: String, url: String, sha1: String, executable: bool }, Link { path: String, target: String } }
pub fn parse_manifest(manifest: &serde_json::Value) -> anyhow::Result<Vec<Entry>>;
pub fn link_target_ok(link_path: &str, target: &str) -> bool;
pub fn choose_java(custom: &str, runtime: Option<PathBuf>, system: impl FnOnce() -> String) -> String;
```

- [ ] **Step 1: Escrever os testes que falham**

```rust
#[test] fn platform_key_table() {
    assert_eq!(platform_key("linux","x86_64"), Some("linux"));
    assert_eq!(platform_key("windows","x86_64"), Some("windows-x64"));
    assert_eq!(platform_key("windows","aarch64"), Some("windows-arm64"));
    assert_eq!(platform_key("macos","x86_64"), Some("mac-os"));
    assert_eq!(platform_key("macos","aarch64"), Some("mac-os-arm64"));
}
#[test] fn platform_key_unsupported() { assert_eq!(platform_key("linux","aarch64"), None); assert_eq!(platform_key("freebsd","x86_64"), None); }
#[test] fn java_exe_per_os() {
    assert_eq!(java_exe_rel("linux"), "bin/java");
    assert_eq!(java_exe_rel("windows"), "bin/java.exe");
    assert_eq!(java_exe_rel("macos"), "jre.bundle/Contents/Home/bin/java");
}
#[test] fn parse_manifest_reads_all_kinds() {
    // JSON mínimo com 1 directory, 1 file (downloads.raw.{sha1,size,url}, executable:true) e 1 link com target
    // esperado: 3 entradas, o File com executable == true e sha1 preservado
}
#[test] fn parse_manifest_rejects_traversal_absolute_and_foreign_host() {
    // "../evil" e "/etc/x" como path → Err;  url "https://evil.example.com/a" → Err;  url "http://piston-data.mojang.com/a" (não-https) → Err
}
#[test] fn link_target_ok_stays_inside_root() {
    assert!(link_target_ok("legal/java.compiler/LICENSE", "../java.base/LICENSE"));
    assert!(!link_target_ok("a", "../../etc/passwd"));
    assert!(!link_target_ok("a/b", "/etc/passwd"));
}
#[test] fn choose_java_prefers_custom() { assert_eq!(choose_java(" /meu/java ", Some("/rt/java".into()), || "sys".into()), "/meu/java"); }
#[test] fn choose_java_uses_runtime_then_system() {
    assert_eq!(choose_java("", Some("/rt/java".into()), || "sys".into()), "/rt/java");
    assert_eq!(choose_java("  ", None, || "sys".into()), "sys");
}
#[test] fn choose_java_falls_back_to_system() { assert_eq!(choose_java("", None, || "java-do-sistema".into()), "java-do-sistema"); }
```

- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test java_runtime:: 2>&1 | tail -5` — Expected: erro de compilação.

- [ ] **Step 3: Implementar** as funções acima. `parse_manifest` valida cada `path` com `crate::launcher::safe_rel`, só aceita `type` ∈ {directory, file, link}, e exige `downloads.raw.url` em `MOJANG_HOSTS` com esquema `https`. `link_target_ok` normaliza `link_path`-pai + `target` componente a componente e devolve `false` se o resultado sair da raiz ou se `target` for absoluto.

- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test java_runtime::` — Expected: 8 testes passam.

- [ ] **Step 5: Commit**

```bash
git add src/java_runtime.rs src/main.rs src/launcher.rs
git commit -m "feat: java_runtime — plataforma, manifesto seguro e escolha do Java"
```

---

### Task 3: Java — instalação atômica e offline

**Files:**
- Modify: `src/java_runtime.rs`, `src/launcher.rs` (`Job`, `Algo`, `ensure_all` passam a `pub(crate)`)
- Test: dentro de `src/java_runtime.rs`

**Interfaces:**
- Consumes: Task 1 `paths::data_dir()`; Task 2 `platform_key`, `java_exe_rel`, `parse_manifest`, `Entry`; `launcher::{Job, Algo, ensure_all}` (`Job { urls: Vec<String>, dest: PathBuf, hash: Option<(Algo, String)> }`).
- Produces:
```rust
pub const CATALOG_URL: &str = "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
pub fn is_complete(dir: &Path) -> bool;                      // existe dir/.complete
pub fn supported_here() -> bool;                             // platform_key(OS, ARCH).is_some()
pub async fn ensure_runtime(client: &reqwest::Client, component: &str) -> anyhow::Result<PathBuf>;  // caminho do executável java
async fn ensure_runtime_in(client: &reqwest::Client, base: &Path, component: &str) -> anyhow::Result<PathBuf>;  // base = pasta de dados
fn reset_install_dirs(final_dir: &Path, part_dir: &Path) -> std::io::Result<()>;
fn commit_install(part_dir: &Path, final_dir: &Path) -> std::io::Result<()>;
fn apply_entries(root: &Path, entries: &[Entry]) -> anyhow::Result<()>;   // diretórios, links, bit executável
```

- [ ] **Step 1: Escrever os testes que falham** (usar `tempfile::tempdir()`; os assíncronos com `#[tokio::test]`)

```rust
#[tokio::test] async fn ensure_runtime_in_is_offline_when_complete() {
    // base/runtime/x/.complete e base/runtime/x/<java_exe_rel(OS)> existem; componente "x" NÃO está no catálogo,
    // então só passa se não houver nenhuma chamada de rede
    let exe = ensure_runtime_in(&reqwest::Client::new(), base, "x").await.unwrap();
    assert!(exe.ends_with(java_exe_rel(std::env::consts::OS)));
}
#[tokio::test] async fn ensure_runtime_in_rejects_bad_component() {
    assert!(ensure_runtime_in(&reqwest::Client::new(), base, "../x").await.is_err());
}
#[tokio::test] async fn ensure_runtime_in_reports_unwritable_base() {
    // base = caminho de um ARQUIVO existente → Err cuja mensagem contém esse caminho
}
#[test] fn reset_install_dirs_removes_stale_part_and_incomplete_final() {
    // x.part com lixo + x sem .complete → depois: x.part existe vazio e x não existe
    // x com .complete NÃO é apagado por reset (só part é recriado)
}
#[test] fn commit_install_marks_complete_and_moves() { /* após commit: is_complete(final) e !part.exists() */ }
#[cfg(unix)] #[test] fn apply_entries_sets_exec_bit_and_links() {
    // File{path:"bin/java", executable:true} já escrito no disco → modo & 0o111 != 0
    // Link{path:"legal/a", target:"../b"} → read_link == "../b"
}
#[tokio::test] #[ignore = "usa a rede e baixa ~109 MB"] async fn downloads_real_java_runtime_delta() {
    // ensure_runtime_in(..., "java-runtime-delta"); executa `<exe> -version`; stderr contém "21"
}
```

- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test java_runtime:: 2>&1 | tail -5` — Expected: erro de compilação.

- [ ] **Step 3: Implementar** o fluxo: validar `component` (`[a-z0-9-]+`) → se `is_complete(base/runtime/<c>)` devolver o executável **sem rede** → senão `platform_key` (erro claro se `None`) → baixar `CATALOG_URL`, pegar `[plataforma][componente][0].manifest.url` (host permitido) → baixar o manifesto → `parse_manifest` → `reset_install_dirs` → montar um `Job` por `Entry::File` (destino em `<c>.part`, hash `Algo::Sha1`) e rodar `crate::launcher::ensure_all(client, "Java", jobs)` → `apply_entries` → `commit_install`. Links: `symlink` no Unix; fora do Unix, copiar o arquivo-alvo. Erros de `create_dir_all` ganham `.with_context` com o caminho.

- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test java_runtime::` — Expected: todos passam (o `#[ignore]` fica de fora).

- [ ] **Step 5: Smoke test real** — Run: `cargo test java_runtime::downloads_real_java_runtime_delta -- --ignored --nocapture` — Expected: passa; `-version` mostra 21.

- [ ] **Step 6: Commit**

```bash
git add src/java_runtime.rs src/launcher.rs
git commit -m "feat: instalação atômica do Java da Mojang, offline quando já instalado"
```

---

### Task 4: Integrar no `prepare`, no progresso e na interface

**Files:**
- Modify: `src/launcher.rs` (`Launch`, `prepare`, `run_game`, `find_java`→`system_java`, progresso), `src/main.rs` (`play`, `cli`, barra, rótulo Java)
- Test: `src/launcher.rs` (`#[cfg(test)]`)

**Interfaces:**
- Consumes: Task 2 `choose_java`; Task 3 `ensure_runtime`, `supported_here`.
- Produces:
```rust
pub const TOTAL_STAGES: u32 = 5;
pub fn overall_progress(p: &Progress) -> f32;     // ((stage.max(1) - 1) as f32 + sub) / TOTAL_STAGES as f32
pub struct Launch { pub args: Vec<String>, pub game_dir: PathBuf, pub java: String }
pub async fn prepare(slug: &str, nick: &str, want_mc: &str, memory_gb: u32, java_override: &str) -> Result<Launch>;
pub fn run_game(l: &Launch, log: Option<&Path>) -> Result<std::process::ExitStatus>;   // usa l.java
fn system_java(major: u32) -> String;   // JAVA (env) > /usr/lib/jvm/java-<major>-openjdk/bin/java > "java"
```

- [ ] **Step 1: Escrever os testes que falham** em `launcher.rs`

```rust
#[test] fn overall_progress_spans_five_stages() {
    let p = |stage, sub| Progress { stage, text: String::new(), sub };
    assert_eq!(overall_progress(&p(3, 0.5)), 0.5);
    assert_eq!(overall_progress(&p(0, 0.0)), 0.0);   // etapa 0 conta como início da 1
    assert_eq!(overall_progress(&p(5, 1.0)), 1.0);
}
```

- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test launcher::` — Expected: erro de compilação (`overall_progress` não existe).

- [ ] **Step 3: Implementar em `launcher.rs`**: `TOTAL_STAGES`, `overall_progress`; `Launch.java`; em `prepare`, logo depois de ler `vanilla`: `component = vanilla["javaVersion"]["component"]` (padrão `"jre-legacy"`), `major = …["majorVersion"]` (padrão 8); `set_stage(3, "Baixando o Java")`; chamar `ensure_runtime` **só se** `java_override` estiver vazio e `supported_here()`; erro de download propaga; `java = choose_java(java_override, runtime, || system_java(major))`. Renumerar Fabric para `set_stage(4, …)` e “Preparando” para `set_stage(5, …)`, e os `println!` para `[n/5]`. `run_game` passa a usar `l.java` e perde o parâmetro `java`. `find_java` vira `system_java(major)` (privada).

- [ ] **Step 4: Ajustar `main.rs`**: `play()` e `cli()` chamam `launcher::prepare(…, &cfg.java_path)`; `run_game(&l, Some(&…/"game.log"))`; o modo `--dry` imprime `l.java` na primeira linha; a barra usa `launcher::overall_progress(&p)` no lugar da conta antiga; o rótulo do campo vira “Java (opcional — vazio: o launcher baixa o certo)”.

- [ ] **Step 5: Rodar e ver passar** — Run: `cargo test && cargo build` — Expected: todos os testes passam e compila sem avisos novos.

- [ ] **Step 6: Verificação real (rede)** — reaproveitando os downloads já feitos em `./run`:

```bash
PHALANX_DATA_DIR=$PWD/run cargo run -- stardust-rp-modpack Lucas --dry 2>&1 | grep -E "\[3/5\]|runtime/java-runtime-delta"
run/runtime/java-runtime-delta/bin/java -version 2>&1 | head -1
PHALANX_DATA_DIR=$PWD/run cargo run -- fabulously-optimized Lucas --mc 1.20.1 --dry 2>&1 | grep "runtime/java-runtime-gamma"
run/runtime/java-runtime-gamma/bin/java -version 2>&1 | head -1
```
Expected: a 1ª linha mostra a etapa 3/5 e o caminho do Java 21 sob `run/runtime/java-runtime-delta`; o `-version` diz `21`; a 3ª mostra `java-runtime-gamma`; o `-version` diz `17`. Uma segunda execução do primeiro comando não baixa o Java de novo.

- [ ] **Step 7: Abrir o jogo de verdade** — Run: `PHALANX_DATA_DIR=$PWD/run cargo run -- stardust-rp-modpack Lucas` — Expected: o Minecraft abre e `run/instances/stardust-rp-modpack/logs/latest.log` existe. Se a máquina tiver Java 21 no sistema, a prova de que o runtime foi usado é o caminho impresso no passo 6.

- [ ] **Step 8: Commit**

```bash
git add src/launcher.rs src/main.rs
git commit -m "feat: o launcher baixa e usa o Java certo (etapa Baixando o Java, 5 etapas)"
```

---

## Autorrevisão

- **Cobertura do desenho (etapa 1):** pasta de dados (Task 1), Java automático com hosts, hash, plataforma, executável por SO, atômico, offline (Tasks 2–3), ordem de escolha e override (Tasks 2 e 4), nova etapa de progresso (Task 4), `./run` não migrado e como continuar usando-o (`PHALANX_DATA_DIR=$PWD/run`, Task 4 passo 6). Sem lacunas para a etapa 1; as etapas 2–4 ficam para planos próprios.
- **Consistência de tipos:** `Entry`, `Job`/`Algo`, `choose_java`, `ensure_runtime`/`ensure_runtime_in`, `Launch.java`, `prepare(…, java_override)` e `run_game(l, log)` têm a mesma assinatura em todas as tasks.
- **Esclarecimento sobre links:** o manifesto real tem 208 links com destino relativo `..` (ex.: `../java.base/…`), então a regra “sem `..`” do desenho vale para `path`; para `Link.target` a regra é “não sai da pasta do runtime”.
- **Proporção:** o plano é cerca de duas vezes o tamanho da seção do desenho que implementa; os corpos de função ficam com quem implementa, e só testes e assinaturas estão escritos.
