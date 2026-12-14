# Etapa 2 — Biblioteca de modpacks: plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** O launcher passa a ter uma biblioteca de modpacks: o Stardust RP fixo no topo, outros adicionados por link/slug do Modrinth como cartas, e uma tela de detalhes por modpack.

**Architecture:** Módulos pequenos e testáveis sem rede (`library`, `modrinth`, `instance`, `icons`, `fmt`) sustentam a interface; `prepare` é dividido em “instalar” (rede) e “montar o comando” (funciona offline quando existe `instance.json`); a interface ganha as páginas Biblioteca e Detalhes em módulos próprios.

**Tech Stack:** Rust 2024, egui/eframe 0.37, tokio, reqwest, serde, sha1, image (já no projeto). Nenhuma dependência nova.

**Spec:** `docs/superpowers/specs/2026-11-26-modpack-library-design.md` (seções 3 e 4, exceto Descobrir; etapa 2 da tabela “Etapas”). A etapa 1 (pasta de dados e Java automático) já está na `master`.

## Global Constraints

- Só **Fabric** e Minecraft **≥ 1.19** (inclui versões `26.x`): `mc_supported("1.19.4")`, `("1.21.4")`, `("26.2")` = true; `("1.18.2")`, `("1.16.5")`, `("1.12.2")` = false.
- O Stardust RP (`stardust-rp-modpack`) é constante no código: sempre primeiro, **nunca removível**.
- Adicionar aceita `https://modrinth.com/modpack/<slug>`, `…/project/<slug>` ou o slug puro; extrai **só o slug** (nunca busca URL arbitrária); exige `project_type = modpack`, loader Fabric e ao menos uma versão com Minecraft suportado; o slug canônico vem da API.
- Instalar escolhe a versão mais nova do pack que seja Fabric com Minecraft suportado; o resultado vai para `instances/<slug>/instance.json`.
- Jogar um pack já instalado **não usa a rede**.
- `library.json` ilegível ou de versão desconhecida: usa só o Stardust e guarda uma cópia `.bak`; nunca derruba o launcher.
- Remover: pede confirmação, apaga `instances/<slug>/` e a entrada; nunca o padrão.
- Clicar no **ícone de jogar** da carta joga; clicar **no resto** abre os detalhes.
- Uma tarefa de rede/instalação por vez; os botões Jogar ficam desabilitados durante ela.
- Ícones carregados em segundo plano, com cache em disco e placeholder; nada decodifica na thread da interface; só `https://cdn.modrinth.com`.
- Interface segue as decisões já aprovadas: vidro só na camada funcional, conteúdo em material padrão, fonte Adwaita Sans, fundo escuro com poeira de estrelas, abas e controles de vidro.
- Sem migração de `./run`. Commits com `git -c user.name=lucas -c user.email=lucas@localhost` e o trailer `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`; o usuário já autorizou commits em branch nova (`etapa2-biblioteca`).

## Decisões deste plano (onde o desenho não fecha)

1. A versão do pack: **release preferida**; se não houver nenhuma, a mais nova de qualquer tipo (é o comportamento de hoje, e packs só em beta/alpha são comuns).
2. Slugs guardados em **minúsculas**; `valid_slug` = 3 a 64 caracteres `[a-z0-9_-]` (slugs do Modrinth com outra pontuação ficam “não suportados”).
3. **Adicionar não instala**: a carta aparece como “Não instalado”; o primeiro ▶ instala e joga.
4. O `.mrpack` fica em cache **por slug** (`cache/mrpack/<slug>/`): o nome do arquivo vem do pack (o do Stardust é `RP.mrpack`) e dois packs podem repetir o nome.
5. O índice do pack é copiado para `instances/<slug>/pack-index.json` na instalação, para a aba Conteúdo funcionar offline.
6. Só a aba **Conteúdo** nesta etapa (Logs/Arquivos/Mundos são a etapa 4).
7. O tempo jogado conta do início ao fim do processo do jogo se ele chegou a abrir, mesmo que feche com erro.

## Review Focus

1. Entradas do campo “Link ou slug”: `?query`/`#`/barra final, `/versions` no fim, maiúsculas, espaços, esquema ausente, outro site, `javascript:`, vazio, `a/b`, `..`, link de `/mod/` (é mod, não modpack), slug inexistente (404; Task 6 `meta_error_messages`), pack sem Fabric ou só com Minecraft antigo, pack já na biblioteca (Task 2 `parse_input_*`, `check_compatible_*`; Task 1 `add_rejects_duplicate_and_invalid`).
2. `library.json` vazio, corrompido, de versão futura, com slug `../x` ou duplicado: nunca derruba o launcher nem aponta para fora de `instances/` (Task 1 `load_*`).
3. Remover um pack: slug com `..`, symlink dentro de `instances/`, o padrão (Task 1 `remove_default_refused`; Task 3 `remove_in_refuses_escape_and_symlink_target_survives`).
4. Dois packs com o mesmo nome de arquivo `.mrpack` não podem se misturar (Task 4 `mrpack_cache_path_is_per_slug`).
5. Sem internet: a biblioteca abre com o cache, cartas sem ícone, Jogar de pack instalado funciona e instalar mostra erro claro em vez de travar (Task 4 verificação com `unshare -rn`; Task 5 `load_icon_bytes_offline`).
6. Tempo jogado: o jogo que nem abre não conta, soma não estoura, relógio que volta não gera “jogado há -3 minutos” (Task 7 `session_secs_*`, `record_play_*`, `ago_*`).

**Nota sobre as verificações “sem internet”:** usam `unshare -rn <comando>` (rede isolada, sem precisar de root; confirmado na máquina). Se um dia o `unshare` não estiver disponível, a alternativa é desligar a rede do computador durante o teste.

## Estrutura de arquivos

- Criar `src/library.rs` — lista de modpacks, regras e persistência.
- Criar `src/modrinth.rs` — entrada do usuário, compatibilidade, metadados, cache e chamadas à API.
- Criar `src/instance.rs` — `instance.json`, pasta da instância, remoção segura.
- Criar `src/icons.rs` — ícones em segundo plano com cache em disco.
- Criar `src/fmt.rs` — “33 h”, “há 22 horas”.
- Criar `src/ui_library.rs` e `src/ui_detail.rs` — páginas (`impl App`, módulos filhos da raiz, enxergam os campos privados de `App`).
- Modificar `src/launcher.rs` (divisão do `prepare`, remoção de `ProjectInfo`/`fetch_project`/`load_cached_project`), `src/main.rs` (estado, `play`, CLI, páginas, ganchos de teste).

---

### Task 1: Biblioteca de modpacks (dados e regras)

**Files:** Create `src/library.rs`; Modify `src/main.rs` (`mod library;`).

**Interfaces — Produces:**
```rust
pub const DEFAULT_SLUG: &str = "stardust-rp-modpack";
pub struct Entry { pub slug: String, pub added_at: u64, pub last_played: Option<u64>, pub playtime_secs: u64 }  // serde
pub enum LibraryError { Invalid, Duplicate, IsDefault, NotFound }                                              // Display em português
pub struct Library { /* entries privados */ }
pub fn valid_slug(s: &str) -> bool;
pub fn library_path() -> PathBuf;                                   // paths::data_dir()/library.json
impl Library {
    pub fn load(path: &Path) -> Library;                            // tolerante; sempre contém o padrão
    pub fn save(&self, path: &Path) -> anyhow::Result<()>;          // grava em .tmp e renomeia
    pub fn entries(&self) -> Vec<&Entry>;                           // padrão primeiro, depois por added_at
    pub fn get(&self, slug: &str) -> Option<&Entry>;
    pub fn add(&mut self, slug: &str, now: u64) -> Result<(), LibraryError>;
    pub fn remove(&mut self, slug: &str) -> Result<(), LibraryError>;
    pub fn record_play(&mut self, slug: &str, ended_at: u64, secs: u64);   // soma com saturação; slug desconhecido: não faz nada
}
```

- [ ] **Step 0: Criar a branch** — Run: `git switch -c etapa2-biblioteca` (a partir da `master`, que já tem a etapa 1).

- [ ] **Step 1: Escrever os testes que falham** (`tempfile::tempdir()` para arquivos)

```rust
#[test] fn valid_slug_rules() {
    for ok in ["stardust-rp-modpack", "my_pack-2", "abc"] { assert!(valid_slug(ok), "{ok}"); }
    for bad in ["", "ab", "a/b", "../x", "A b", "x.y", "Maiúscula"] { assert!(!valid_slug(bad), "{bad}"); }
    assert!(valid_slug(&"a".repeat(64)));
    assert!(!valid_slug(&"a".repeat(65)));
}
#[test] fn load_missing_file_has_only_the_default() { /* entries() == [DEFAULT_SLUG] */ }
#[test] fn load_corrupt_file_falls_back_and_keeps_backup() { /* lixo no arquivo → só o padrão; library.json.bak contém o lixo */ }
#[test] fn load_future_version_falls_back() { /* {"version":99,"entries":[]} → só o padrão + .bak */ }
#[test] fn load_drops_invalid_and_duplicate_slugs() { /* entradas "../x", "a/b" e uma repetida somem; as boas ficam */ }
#[test] fn default_is_always_first() { /* add("zeta",20), add("alfa",10) → ordem: padrão, alfa, zeta (por added_at) */ }
#[test] fn add_rejects_duplicate_and_invalid() {
    /* add("Pack-A") guarda "pack-a"; add("pack-a") → Duplicate; add(DEFAULT_SLUG) → Duplicate; add("../x") → Invalid */
}
#[test] fn remove_default_refused() { assert_eq!(lib.remove(DEFAULT_SLUG), Err(LibraryError::IsDefault)); }
#[test] fn remove_unknown_not_found_and_known_ok() { /* NotFound; depois Ok e some de entries() */ }
#[test] fn record_play_accumulates_and_saturates() {
    /* 60 + 30 → 90, last_played = ended_at; u64::MAX - 1 + 10 → u64::MAX (sem pânico); slug desconhecido: nada muda */
}
#[test] fn save_then_load_roundtrip_leaves_no_tmp() { /* ida e volta idêntica; nenhum *.tmp sobra na pasta */ }
```

- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test library:: 2>&1 | tail -5` — Expected: erro de compilação.
- [ ] **Step 3: Implementar** as assinaturas acima. Formato: `{"version":1,"entries":[…]}`; `load` valida cada slug com `valid_slug`, descarta inválidos e repetidos, e insere o padrão (`added_at` 0) se faltar; arquivo ilegível ou versão ≠ 1 copia o original para `<arquivo>.bak` e devolve só o padrão.
- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test library::` — Expected: 11 testes passam.
- [ ] **Step 5: Commit** — `git add src/library.rs src/main.rs && git commit -m "feat: biblioteca de modpacks (dados, regras e persistência tolerante)"`

---

### Task 2: Entrada do usuário, compatibilidade e escolha de versão (funções puras)

**Files:** Create `src/modrinth.rs`; Modify `src/main.rs` (`mod modrinth;`).

**Interfaces — Consumes:** `library::valid_slug`. **Produces:**
```rust
pub enum InputError { Empty, OtherSite, NotAModpackUrl, Invalid }                       // Display em português
pub fn parse_input(input: &str) -> Result<String, InputError>;                          // slug (minúsculo)
pub fn mc_supported(v: &str) -> bool;
pub struct ProjectMeta { pub id: String, pub slug: String, pub title: String, pub description: String,
                         pub icon_url: Option<String>, pub project_type: String, pub loaders: Vec<String> }   // serde
impl ProjectMeta { pub fn from_json(v: &serde_json::Value) -> Option<ProjectMeta>; }
pub fn pick_version(versions: &serde_json::Value) -> Option<&serde_json::Value>;        // decisão 1
pub fn check_compatible(meta: &ProjectMeta, versions: &serde_json::Value) -> Result<(), String>;
```

- [ ] **Step 1: Escrever os testes que falham**

```rust
#[test] fn parse_input_accepts_links_and_slugs() {
    assert_eq!(parse_input("stardust-rp-modpack").unwrap(), "stardust-rp-modpack");
    assert_eq!(parse_input("  Foo-Bar  ").unwrap(), "foo-bar");
    assert_eq!(parse_input("https://modrinth.com/modpack/Fabulously-Optimized").unwrap(), "fabulously-optimized");
    assert_eq!(parse_input("https://modrinth.com/modpack/foo-bar/versions?x=1#y").unwrap(), "foo-bar");
    assert_eq!(parse_input("modrinth.com/modpack/foo-bar/").unwrap(), "foo-bar");     // sem esquema, barra final
    assert_eq!(parse_input("https://modrinth.com/project/foo-bar").unwrap(), "foo-bar");
    assert_eq!(parse_input("AbCdEfGh").unwrap(), "abcdefgh");                           // ID de projeto de 8 caracteres
}
#[test] fn parse_input_rejects_the_rest() {
    assert_eq!(parse_input("   "), Err(InputError::Empty));
    assert_eq!(parse_input("https://evil.com/modpack/foo-bar"), Err(InputError::OtherSite));
    assert_eq!(parse_input("https://modrinth.com.evil.com/modpack/foo-bar"), Err(InputError::OtherSite));
    assert_eq!(parse_input("javascript:alert(1)"), Err(InputError::Invalid));
    assert_eq!(parse_input("https://modrinth.com/mod/sodium"), Err(InputError::NotAModpackUrl));
    for bad in ["a/b", "..", "https://modrinth.com/modpack/..", "ab"] { assert!(parse_input(bad).is_err(), "{bad}"); }
}
#[test] fn mc_supported_table() { /* as 6 linhas das Global Constraints + "1.19" true, "1.20.1" true, "1.19-pre1"/"abc"/"" false */ }
#[test] fn pick_version_prefers_newest_supported_release() {
    /* versions = [alpha 1.21.4, release 1.21.4 (fabric), release 1.18.2 (fabric), release 1.21.4 (forge)] → o release fabric 1.21.4 */
}
#[test] fn pick_version_skips_old_minecraft_and_falls_back_to_prerelease() {
    /* só release 1.18.2 → None; release 1.18.2 + beta 1.20.1 → o beta; versão com game_versions ["1.18.2","1.20.1"] conta como suportada */
}
#[test] fn check_compatible_explains_each_failure() {
    /* project_type "mod" → mensagem contém "não é um modpack"; sem "fabric" em loaders → contém "Fabric"; só MC antigo → contém "1.19"; ok → Ok(()) */
}
#[test] fn project_meta_from_json_reads_the_api_shape() { /* JSON real do /v2/project/<slug> reduzido: id, slug, title, description, icon_url (opcional), project_type, loaders */ }
```

- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test modrinth:: 2>&1 | tail -5` — Expected: erro de compilação.
- [ ] **Step 3: Implementar.** `parse_input`: sem esquema e sem `/` → é slug/ID; com `/`, aceita o host exatamente `modrinth.com` ou `www.modrinth.com` (nunca `contains`), caminho `/modpack/<x>` ou `/project/<x>`, ignora `?`, `#` e o que vier depois do slug; `/mod/…`, `/plugin/…` etc. → `NotAModpackUrl`. O resultado passa por `library::valid_slug` (IDs de 8 caracteres também passam). `mc_supported`: separa em números por `.`; `1.<minor>` com minor ≥ 19, ou primeiro número ≥ 26; qualquer outra coisa (`-pre`, vazio, letras) é false.
- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test modrinth::` — Expected: todos passam.
- [ ] **Step 5: Commit** — `feat: modrinth — entrada, compatibilidade e escolha de versão`

---

### Task 3: Instância (`instance.json`) e remoção segura

**Files:** Create `src/instance.rs`; Modify `src/main.rs` (`mod instance;`).

**Interfaces — Consumes:** `paths::data_dir`, `library::valid_slug`. **Produces:**
```rust
pub struct InstanceInfo { pub pack_version: String, pub mc: String, pub fabric_loader: String, pub java_component: String, pub java_major: u32 }  // serde
pub fn instance_dir(slug: &str) -> PathBuf;                                    // data_dir/instances/<slug>
pub fn load(slug: &str) -> Option<InstanceInfo>;                               // None se faltar ou estiver ilegível
pub fn save(slug: &str, info: &InstanceInfo) -> anyhow::Result<()>;           // instance.json, atômico; é o ÚLTIMO passo da instalação
pub fn remove(slug: &str) -> anyhow::Result<()>;
pub fn pack_index_path(slug: &str) -> PathBuf;                                 // instance_dir/pack-index.json
// variantes testáveis, todas recebendo a pasta de dados: load_in(base, slug), save_in(base, slug, info), remove_in(base, slug)
```

- [ ] **Step 1: Escrever os testes que falham**
```rust
#[test] fn save_then_load_roundtrip() { /* save_in + load_in devolvem o mesmo InstanceInfo; sem .tmp sobrando */ }
#[test] fn load_missing_or_corrupt_is_none() { /* arquivo ausente e "{" → None */ }
#[test] fn remove_in_deletes_only_that_instance() { /* instances/a e instances/b; remove_in(a) → b intacta */ }
#[test] fn remove_in_refuses_invalid_slugs() { for bad in ["../x", "a/b", "", "A"] { assert!(remove_in(base, bad).is_err()); } }
#[cfg(unix)] #[test] fn remove_in_refuses_escape_and_symlink_target_survives() {
    /* instances/link → symlink para uma pasta fora com um arquivo; remove_in(base,"link") apaga o link (ou recusa) mas o arquivo de fora continua existindo */
}
```
- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test instance:: 2>&1 | tail -5` — Expected: erro de compilação.
- [ ] **Step 3: Implementar.** `remove_in` valida o slug com `valid_slug` e só então chama `std::fs::remove_dir_all(base/instances/<slug>)` (que não segue symlinks).
- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test instance::` — Expected: passam.
- [ ] **Step 5: Commit** — `feat: instance — instance.json e remoção segura da instância`

---

### Task 4: Dividir o `prepare` — instalar (rede) e montar o comando (offline quando já instalado)

**Files:** Modify `src/launcher.rs` (`prepare`, `fetch_mrpack`, `install_pack`), `src/main.rs` (chamadas e CLI).

**Interfaces — Consumes:** Tasks 2 e 3 (`pick_version`, `mc_supported`, `InstanceInfo`, `instance::{load, save, pack_index_path}`), etapa 1 (`java_runtime`). **Produces:**
```rust
pub struct PrepareOpts<'a> { pub slug: &'a str, pub nick: &'a str, pub memory_gb: u32, pub java_override: &'a str,
                             pub mc_override: Option<&'a str>, pub reinstall: bool }
pub async fn prepare(o: &PrepareOpts<'_>) -> Result<Launch>;            // substitui a assinatura de 5 argumentos
fn needs_install(info: Option<&InstanceInfo>, mc_override: Option<&str>, reinstall: bool) -> bool;
fn mrpack_cache_path(base: &Path, slug: &str, filename: &str) -> PathBuf;      // base/cache/mrpack/<slug>/<filename>
fn fabric_profile_path(base: &Path, mc: &str, loader: &str) -> PathBuf;        // base/versions/<mc>/fabric-loader-<loader>.json
```

- [ ] **Step 1: Escrever os testes que falham** (em `launcher::tests`)
```rust
#[test] fn needs_install_table() {
    let info = Some(&InstanceInfo{..});
    assert!(needs_install(None, None, false));          // nunca instalado
    assert!(!needs_install(info, None, false));         // instalado: sem rede
    assert!(needs_install(info, Some("1.20.1"), false)); // --mc força
    assert!(needs_install(info, None, true));           // Reinstalar
}
#[test] fn mrpack_cache_path_is_per_slug() {
    assert_ne!(mrpack_cache_path(b, "pack-a", "RP.mrpack"), mrpack_cache_path(b, "pack-b", "RP.mrpack"));
    assert!(mrpack_cache_path(b, "a", "../../x.mrpack").starts_with(b));          // nome de arquivo malicioso não escapa
}
#[test] fn fabric_profile_path_is_per_version_and_loader() { /* mc e loader diferentes → caminhos diferentes, ambos sob base/versions */ }
```
- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test launcher:: 2>&1 | tail -5` — Expected: erro de compilação.
- [ ] **Step 3: Implementar.** (a) `needs_install` pura. (b) Instalar = etapa 1 de hoje: buscar `GET /v2/project/<slug>/version?loaders=["fabric"]` **sem** filtrar por Minecraft, `pick_version` (ou, com `mc_override`, a versão desse Minecraft), baixar o `.mrpack` para `mrpack_cache_path` (sanear `filename` com `Path::file_name`), `install_pack`, copiar `modrinth.index.json` para `pack_index_path`, e **só no fim** `instance::save` (o arquivo marca a instalação como completa). (c) Montar o comando: lê o JSON da versão do Minecraft de `versions/<mc>/<mc>.json` se existir (senão baixa), guarda/lê o perfil do Fabric em `fabric_profile_path`, e o resto segue como hoje (os `ensure_all` só usam a rede para o que faltar). O `bail!("o pack pede Minecraft …")` só vale com `mc_override`. (d) Erro de rede ao instalar ganha o texto “sem internet? o modpack ainda não está instalado”.
- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test && cargo build` — Expected: tudo verde, sem avisos.
- [ ] **Step 5: Verificação real** (com `PHALANX_DATA_DIR=$PWD/run`):
```bash
PHALANX_DATA_DIR=$PWD/run cargo run -q -- stardust-rp-modpack Lucas --dry | head -3        # instala e grava run/instances/stardust-rp-modpack/instance.json
cat run/instances/stardust-rp-modpack/instance.json                                       # mc 1.21.4, java-runtime-delta, java_major 21
unshare -rn env PHALANX_DATA_DIR=$PWD/run ./target/debug/phalanx-launcher stardust-rp-modpack Lucas --dry | grep -c java   # SEM REDE: Expected: ≥ 1 (monta o comando)
unshare -rn env PHALANX_DATA_DIR=$(mktemp -d) ./target/debug/phalanx-launcher stardust-rp-modpack Lucas --dry 2>&1 | grep -i internet   # pack nunca instalado, sem rede: erro claro
```
- [ ] **Step 6: Commit** — `refactor: prepare em instalar e montar; jogar pack instalado funciona offline`

---

### Task 5: Ícones em segundo plano com cache em disco

**Files:** Create `src/icons.rs`; Modify `src/main.rs` (`mod icons;`, campo `icons: icons::IconCache` em `App`).

**Interfaces — Produces:**
```rust
pub fn icon_url_ok(url: &str) -> bool;                                          // https e host cdn.modrinth.com
pub fn cache_file(dir: &Path, url: &str) -> PathBuf;                            // dir/<sha1 hex da URL>
pub fn decode_icon_bytes(bytes: &[u8]) -> Option<egui::ColorImage>;             // None se > 2 MB ou > 512×512 px ou ilegível
pub fn load_icon_bytes(dir: &Path, url: &str, fetch: impl FnOnce(&str) -> anyhow::Result<Vec<u8>>) -> Option<Vec<u8>>;
pub struct IconCache { /* … */ }
impl IconCache { pub fn new(ctx: &egui::Context) -> Self;
                 pub fn get(&mut self, url: &str) -> Option<egui::TextureHandle>; }   // não bloqueia; pede em thread; falha não repete a cada frame
```
- [ ] **Step 1: Escrever os testes que falham**
```rust
#[test] fn icon_url_ok_table() { /* https://cdn.modrinth.com/data/x/y.webp true; http://…, https://evil.com/…, https://cdn.modrinth.com.evil.com/… false */ }
#[test] fn cache_file_is_deterministic_and_distinct() { /* mesma URL → mesmo caminho; URLs diferentes → caminhos diferentes; sempre sob dir */ }
#[test] fn decode_icon_bytes_accepts_png_and_rejects_garbage_and_oversize() { /* PNG 2×2 gerado com a crate image → Some; b"lixo" → None; 3 MB → None; PNG 1000×1000 → None */ }
#[test] fn load_icon_bytes_hit_does_not_fetch() { /* arquivo já no cache → fetch não é chamado (contador == 0) */ }
#[test] fn load_icon_bytes_miss_fetches_once_and_caches() { /* 1ª chamada chama fetch 1×, grava o arquivo; 2ª chamada não chama */ }
#[test] fn load_icon_bytes_offline() { /* fetch devolve Err e não há cache → None, sem pânico */ }
#[test] fn load_icon_bytes_refuses_foreign_host_without_fetching() { /* https://evil.com/a.png → None e fetch nunca chamado */ }
```
- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test icons:: 2>&1 | tail -5` — Expected: erro de compilação.
- [ ] **Step 3: Implementar.** Cache em `paths::data_dir()/cache/icons`. `IconCache::get` mantém um mapa `url → Loading | Ready(TextureHandle) | Failed`; no primeiro pedido cria uma thread com runtime tokio, chama `load_icon_bytes` com `reqwest`, decodifica **na thread de fundo** (`decode_icon_bytes`) e entrega a `ColorImage` por um canal; `get` só cria a textura (`ctx.load_texture`) e chama `request_repaint` quando chega.
- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test icons::` — Expected: passam.
- [ ] **Step 5: Commit** — `feat: icons — ícones em segundo plano com cache em disco`

---

### Task 6: Metadados do modpack por slug (cache + API); troca no Stardust

**Files:** Modify `src/modrinth.rs`, `src/launcher.rs` (remover `ProjectInfo`, `cache_dir`, `load_cached_project`, `fetch_project`), `src/main.rs` (trocar `incoming`/`title`/`icon` por metadados + `IconCache`).

**Interfaces — Consumes:** Tasks 2 e 5. **Produces:**
```rust
pub fn meta_cache_path(base: &Path, slug: &str) -> PathBuf;                            // base/cache/meta/<slug>.json
pub fn load_cached_meta(slug: &str) -> Option<ProjectMeta>;
pub fn save_meta(meta: &ProjectMeta) -> anyhow::Result<()>;
pub async fn fetch_meta(client: &reqwest::Client, id_or_slug: &str) -> anyhow::Result<ProjectMeta>;    // 404 → "modpack não encontrado"
pub async fn fetch_versions(client: &reqwest::Client, slug: &str) -> anyhow::Result<serde_json::Value>; // ?loaders=["fabric"]
pub fn meta_error(status: u16) -> String;                                                // 404 → "modpack não encontrado no Modrinth"; 429 → pedir para esperar; outros → genérico com o código
```
- [ ] **Step 1: Escrever os testes que falham**
```rust
#[test] fn meta_cache_path_is_per_slug_and_stays_inside_base() { /* slugs diferentes → arquivos diferentes; "../x" não escapa (usa valid_slug) */ }
#[test] fn save_then_load_meta_roundtrip() { /* via funções _in com base temporária */ }
#[test] fn load_cached_meta_corrupt_is_none() {}
#[test] fn meta_error_messages() { assert!(meta_error(404).contains("não encontrado")); assert!(meta_error(429).contains("espere")); assert!(meta_error(500).contains("500")); }
```
- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test modrinth:: 2>&1 | tail -5` — Expected: erro de compilação.
- [ ] **Step 3: Implementar** as funções (variantes `_in` com `base` para o teste). Na interface, o cartão do Stardust passa a ler título/ícone de `ProjectMeta` + `IconCache`; ao abrir, uma thread atualiza `fetch_meta(DEFAULT_SLUG)` e salva no cache.
- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test && cargo build` — Expected: verde, sem avisos (os itens removidos do launcher não podem deixar código morto).
- [ ] **Step 5: Verificação visual** — `PHALANX_DATA_DIR=$PWD/run PHALANX_SCREENSHOT=/tmp/…/s1.png ./target/debug/phalanx-launcher` e a mesma coisa com `unshare -rn` (offline): o cartão do Stardust mostra “Stardust RP” e o ícone nos dois casos (o offline usa o cache).
- [ ] **Step 6: Commit** — `refactor: metadados do modpack por slug com cache; remove ProjectInfo`

---

### Task 7: Estado da biblioteca no `App`, jogar qualquer modpack e tempo jogado

**Files:** Create `src/fmt.rs`; Modify `src/main.rs` (`App`, `play`, `Config`, `cli`).

**Interfaces — Consumes:** Tasks 1, 3, 4, 6. **Produces:**
```rust
// fmt.rs
pub fn playtime(secs: u64) -> String;                       // "menos de 1 min", "1 min", "1 h 30 min", "33 h"
pub fn ago(now: u64, then: Option<u64>) -> String;          // "nunca jogado", "agora há pouco", "há 5 minutos", "há 22 horas", "há 3 dias", "há 2 meses"
// main.rs
fn session_secs(result: &anyhow::Result<std::process::ExitStatus>, elapsed: std::time::Duration) -> Option<u64>;   // Err → None
// App: campos library: Library, busy: Arc<Mutex<Busy>>; fn play(&mut self, ctx: &egui::Context, slug: &str)
```
- [ ] **Step 1: Escrever os testes que falham**
```rust
#[test] fn playtime_formats() { assert_eq!(playtime(0), "menos de 1 min"); assert_eq!(playtime(59), "menos de 1 min"); assert_eq!(playtime(60), "1 min");
    assert_eq!(playtime(5400), "1 h 30 min"); assert_eq!(playtime(33*3600), "33 h"); assert!(!playtime(u64::MAX).is_empty()); }
#[test] fn ago_formats() { assert_eq!(ago(1000, None), "nunca jogado"); assert_eq!(ago(1000, Some(990)), "agora há pouco");
    assert_eq!(ago(10_000, Some(10_000 - 22*3600)), "há 22 horas"); assert_eq!(ago(10_000_000, Some(10_000_000 - 3*86_400)), "há 3 dias"); }
#[test] fn ago_clock_skew_never_negative() { assert_eq!(ago(1000, Some(5000)), "agora há pouco"); }
#[test] fn session_secs_counts_only_if_the_game_started() {
    assert_eq!(session_secs(&Err(anyhow!("x")), Duration::from_secs(50)), None);
    // ExitStatus de teste: no Unix, std::os::unix::process::ExitStatusExt::from_raw(0) (sucesso) e from_raw(1 << 8) (código 1)
    assert_eq!(session_secs(&Ok(ExitStatus::from_raw(0)), Duration::from_secs(50)), Some(50));
    assert_eq!(session_secs(&Ok(ExitStatus::from_raw(1 << 8)), Duration::from_secs(50)), Some(50)); // decisão 7: abriu e fechou com erro: conta
}
```
- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test fmt:: 2>&1 | tail -3; cargo test session_secs 2>&1 | tail -3` — Expected: erro de compilação.
- [ ] **Step 3: Implementar.** `Config` perde `slug` e `mc` (o `config.json` antigo continua carregando: `serde(default)` ignora campos extras). `play(slug)`: recusa se `busy` não é `None`; cria `PrepareOpts { reinstall: false, mc_override: None, … }`; mede com `Instant` o tempo de `run_game`; ao terminar chama `Library::record_play(slug, agora, secs)` (via `session_secs`) e `save`. O modo terminal (`cli`) usa `PrepareOpts` com `mc_override` vindo de `--mc`. `Busy` guarda o slug e o rótulo da tarefa em andamento.
- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test && cargo build` — Expected: verde, sem avisos.
- [ ] **Step 5: Commit** — `feat: App com biblioteca, jogar qualquer modpack e tempo jogado`

---

### Task 8: Página Biblioteca (cartas, hover com ▶, adicionar)

**Files:** Create `src/ui_library.rs`; Modify `src/main.rs` (`Page::Library` no lugar de `Page::Play`, `mod ui_library;`, rota).

**Interfaces — Consumes:** Tasks 1, 2, 5, 6, 7. **Produces:**
```rust
pub fn grid_columns(avail: f32, card_w: f32, gap: f32) -> usize;                              // ≥ 1
pub enum CardZone { PlayIcon, Body, Outside }
pub fn card_zone(card: egui::Rect, icon: egui::Rect, pos: egui::Pos2) -> CardZone;
impl App { pub(crate) fn library_page(&mut self, ui: &mut egui::Ui); }
```
- [ ] **Step 1: Escrever os testes que falham**
```rust
#[test] fn grid_columns_fits_and_never_zero() { assert_eq!(grid_columns(560.0, 160.0, 16.0), 3); assert_eq!(grid_columns(100.0, 160.0, 16.0), 1); assert_eq!(grid_columns(0.0, 160.0, 16.0), 1); }
#[test] fn card_zone_play_icon_vs_body() { /* ponto dentro do ícone → PlayIcon; dentro da carta mas fora do ícone → Body; fora → Outside */ }
```
- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test ui_library:: 2>&1 | tail -3` — Expected: erro de compilação.
- [ ] **Step 3: Implementar a página** (decisões já aprovadas: material padrão no conteúdo, vidro só em controles):
```
Biblioteca
┌─ Stardust RP (fixo) ─────────────────────┐   cartão atual do Stardust, com JOGAR e a barra de progresso
Meus modpacks                  [ Adicionar ]  ← glass_button
┌────────┐ ┌────────┐ ┌────────┐             cartas ~160 px: ícone 96, título, "Fabric 1.21.4" ou "Não instalado"
│ [ícone]│ │        │ │        │             hover: círculo de vidro ▶ sobre o ícone (brilho que segue o mouse)
└────────┘ └────────┘ └────────┘             clique no ▶ → play(slug); clique no corpo → Page::Detail(slug)
```
“Adicionar” abre um painel (material card) com o campo “Link ou slug do Modrinth”, botões Adicionar/Cancelar e a mensagem de erro em português; o fluxo roda numa thread: `parse_input` → `fetch_meta` → `check_compatible(meta, fetch_versions)` → `Library::add` + `save` + `save_meta`, e o resultado volta por canal. Com tarefa em andamento, mostrar `glass_progress` na parte de baixo com “Instalando <nome> — <etapa>”. Sem metadados em cache, a carta mostra o slug e um quadrado placeholder.
- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test && cargo build` — Expected: verde, sem avisos.
- [ ] **Step 5: Verificação visual** — montar `$TMP` com `library.json` (Stardust + 3 packs reais: `fabulously-optimized`, `vanilla-perfected`, `fresh-smooth`), abrir com `PHALANX_DATA_DIR=$TMP` e capturar: (a) online, (b) `unshare -rn` (cartas sem ícone, sem travar), (c) `PHALANX_HOVER=<x,y do ícone de uma carta>` (círculo ▶ visível), (d) painel Adicionar com um erro: dois ganchos de teste novos, `PHALANX_ADD_TEXT=<texto>` (abre o painel já com o texto) e `PHALANX_ADD_SUBMIT=1` (envia), usados com `https://modrinth.com/mod/sodium` para mostrar a mensagem “isso é um mod, não um modpack”, (e) janela 760×460. Comparar com a imagem de referência do usuário (barra lateral, cartas).
- [ ] **Step 6: Commit** — `feat: página Biblioteca com cartas e adicionar por link`

---

### Task 9: Página de detalhes (cabeçalho, abas, Conteúdo do pack)

**Files:** Create `src/ui_detail.rs`; Modify `src/main.rs` (`Page::Detail(String)`, rota, gancho `PHALANX_DETAIL=<slug>`).

**Interfaces — Consumes:** Tasks 1, 3, 6, 7, 8 e `glass::{tabs, glass_button}`. **Produces:**
```rust
pub fn opener_command(os: &str) -> &'static str;      // "xdg-open" | "explorer" | "open"
impl App { pub(crate) fn detail_page(&mut self, ui: &mut egui::Ui, slug: &str); }
```
- [ ] **Step 1: Escrever os testes que falham**
```rust
#[test] fn opener_command_per_os() { assert_eq!(opener_command("linux"), "xdg-open"); assert_eq!(opener_command("windows"), "explorer"); assert_eq!(opener_command("macos"), "open"); }
```
- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test ui_detail:: 2>&1 | tail -3` — Expected: erro de compilação.
- [ ] **Step 3: Implementar a página** como na referência do usuário: botão “‹ Biblioteca”; cabeçalho com ícone 72, título 26, linha “Fabric 1.21.4 · 33 h · jogado há 22 horas” (`fmt::playtime`, `fmt::ago`), botão **Jogar** (tint) e menu ⚙ com **Abrir pasta** (`opener_command`), **Reinstalar** (`PrepareOpts.reinstall = true`) e **Remover…** (só se não for o padrão; diálogo de confirmação; chama `instance::remove` e depois `Library::remove` + `save`, e volta à Biblioteca); barra de abas de vidro com uma aba, **Conteúdo**; dentro, um cartão “Conteúdo do modpack” com o ícone, “N mods” (lido de `pack-index.json`), “versão X” (de `instance.json`) e o texto “Carregando mods…” onde a Task 10 põe a lista. Pack não instalado: o cabeçalho mostra “Não instalado” e o Jogar instala.
- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test && cargo build` — Expected: verde, sem avisos.
- [ ] **Step 5: Verificação visual** — `PHALANX_DETAIL=stardust-rp-modpack` (instalado) e com um slug não instalado, online e `unshare -rn`; o Stardust não mostra “Remover…”.
- [ ] **Step 6: Commit** — `feat: tela de detalhes do modpack`

---

### Task 10: Lista de mods da aba Conteúdo

**Files:** Modify `src/modrinth.rs`, `src/ui_detail.rs`.

**Interfaces — Consumes:** Tasks 5, 6, 9. **Produces:**
```rust
pub struct IndexFile { pub path: String, pub sha1: String }                              // arquivos do cliente do pack-index.json
pub fn index_files(index: &serde_json::Value) -> Vec<IndexFile>;                         // ignora env.client == "unsupported"
pub struct ModRow { pub title: String, pub version: String, pub file: String, pub icon_url: Option<String> }   // serde
pub fn rows_from(files: &[IndexFile], versions: &serde_json::Value, projects: &serde_json::Value) -> Vec<ModRow>;
pub fn chunk_hashes(hashes: &[String], n: usize) -> Vec<Vec<String>>;
pub async fn resolve_mods(client: &reqwest::Client, files: &[IndexFile]) -> anyhow::Result<Vec<ModRow>>;   // POST /v2/version_files + GET /v2/projects?ids=
pub fn load_cached_rows(slug: &str, pack_version: &str) -> Option<Vec<ModRow>>;
pub fn save_rows(slug: &str, pack_version: &str, rows: &[ModRow]) -> anyhow::Result<()>;                  // cache/packs/<slug>-<versão>.json
```
- [ ] **Step 1: Escrever os testes que falham** (fixtures JSON reduzidas do formato real: `version_files` devolve `{sha1: {project_id, name, version_number, files:[…]}}`; `projects` devolve lista com `id`, `title`, `icon_url`)
```rust
#[test] fn index_files_skips_client_unsupported() { /* 3 arquivos, 1 com env.client "unsupported" → 2 */ }
#[test] fn rows_from_joins_hash_version_project_and_sorts_by_title() { /* títulos "zume", "Fabric API" → ordem "Fabric API", "zume" (sem diferenciar maiúsculas); version = version_number; file = último trecho do path */ }
#[test] fn rows_from_unresolved_hash_falls_back_to_the_file_name() { /* hash fora da resposta → linha com o nome do arquivo como título e sem ícone */ }
#[test] fn chunk_hashes_splits_without_losing_any() { /* 250 hashes, n=100 → 3 blocos (100,100,50); n=0 → um bloco só */ }
#[test] fn rows_cache_roundtrip_and_is_per_pack_version() { /* versões diferentes → arquivos diferentes; corrompido → None */ }
```
- [ ] **Step 2: Rodar e ver falhar** — Run: `cargo test modrinth:: 2>&1 | tail -3` — Expected: erro de compilação.
- [ ] **Step 3: Implementar.** `resolve_mods` divide em blocos de 100 hashes; um bloco que falha não derruba os outros (as linhas dele caem no nome do arquivo). Na aba Conteúdo: mostrar o cache na hora e atualizar por thread; lista rolável com linhas de ícone 36, título, versão e nome do arquivo (ícones por `IconCache`). Sem rede e sem cache: “Sem internet para listar os nomes; N arquivos no pack”.
- [ ] **Step 4: Rodar e ver passar** — Run: `cargo test && cargo build` — Expected: verde, sem avisos.
- [ ] **Step 5: Verificação real** — com `PHALANX_DATA_DIR=$PWD/run`, a aba do Stardust mostra **25 mods** com títulos reais (ex.: “Fabric API”, “Entity Culling”); repetir com `unshare -rn` e ver as mesmas 25 linhas vindas do cache (ícones podem faltar).
- [ ] **Step 6: Commit** — `feat: lista de mods do pack na aba Conteúdo`

---

## Autorrevisão

- **Cobertura do desenho (etapa 2):** biblioteca e padrão irremovível (T1), adicionar por link/slug com todas as validações (T2, T8), instância e remoção segura (T3), versão mais nova suportada, `instance.json` e jogar offline (T4), ícones assíncronos com cache (T5), metadados por slug (T6), tempo jogado e jogar qualquer pack (T7), cartas com ▶ no hover e clique no corpo (T8), detalhes com cabeçalho, menu, abas e Conteúdo (T9, T10). Descobrir e as abas extras ficam para as etapas 3 e 4.
- **Consistência de tipos:** `ProjectMeta`, `InstanceInfo`, `Entry`, `PrepareOpts`, `IconCache`, `ModRow` têm a mesma forma onde aparecem; `valid_slug` é a única regra de slug (T1) e é reutilizada em T2, T3 e T6.
- **Riscos que o plano trata:** colisão de nome do `.mrpack` entre packs (T4, decisão 4); `library.json` corrompido (T1); remoção fora de `instances/` (T1, T3); falta de rede em cada tela (T4, T5, T6, T10, com `unshare -rn`).
- **Proporção:** pouco mais de duas vezes o tamanho do desenho (432 linhas contra 188; a etapa 2 é a maior parte dele), com corpos de função deixados para quem implementa; só testes, assinaturas e valores fixados no desenho estão escritos.
