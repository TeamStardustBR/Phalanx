# Etapa 4 — Abas do modpack e mods individuais Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Na tela de detalhes de cada modpack: abas Conteúdo · Arquivos · Mundos · Logs, e busca/instalação de mods individuais (dentro da aba Conteúdo; o Stardust RP fica de fora).

**Architecture:** `src/instfs.rs` (funções puras/de disco sobre a pasta da instância: final de log, mundos, tamanhos, listagem), `src/extra_mods.rs` (registro `extra-mods.json`, escolha de versão, dependências, download seguro), `src/ui_tabs.rs` (`impl App`: abas Logs/Mundos/Arquivos e o painel "Adicionar mods"). A busca generaliza `search::Query` com `kind: Modpack | Mod`. Downloads e leituras pesadas rodam em threads (canal `Arc<Mutex<..>>`, como nas etapas anteriores).

**Tech Stack:** Rust 2024, eframe/egui 0.37, reqwest 0.13, serde_json, sha1, tokio (runtime por thread), tempfile (dev).

**Spec:** `docs/superpowers/specs/2026-11-27-abas-do-modpack-design.md` (+ `2026-11-27-descobrir-design.md`, `2026-11-26-modpack-library-design.md`).

## Global Constraints

- Abas na ordem **Conteúdo · Arquivos · Mundos · Logs** (`glass::tabs`, `App::detail_tab`).
- Log: só `<instância>/logs/latest.log`, **últimas 500 linhas**, lendo no máximo **256 KiB do final** do arquivo (nunca inteiro); atualização automática a cada 2 s só enquanto esse pack está jogando.
- Mundo = pasta direta de `<instância>/saves/`; apagar exige confirmação "não dá para desfazer", só dentro de `saves/`, **nunca segue link simbólico**, bloqueado enquanto o jogo roda (`Phase::Playing`/`Working` do mesmo pack).
- Arquivos: somente leitura; **Abrir** usa `ui_detail::opener_command`.
- Mods individuais: `project_type:mod` + `categories:fabric` + `versions:<mc do pack>`; versão escolhida = compatível com Fabric e com o Minecraft do pack, preferindo `release`, depois `beta`, depois `alpha`; baixa o arquivo `primary`; **confere o sha1**; nome do arquivo é um único trecho terminado em `.jar` (senão recusa); dependências `required` até **profundidade 3**, ignorando as já presentes (no registro ou no `pack-index.json`); registro em `<instância>/extra-mods.json`.
- **Stardust RP (`library::DEFAULT_SLUG`) não aceita mods extras**: o botão "Adicionar mods" não aparece, com a nota "Este modpack é do servidor e não aceita mods extras."
- Textos em português; zero warnings; sem `allow(dead_code)` no fim; commits na branch `etapa4-abas-do-modpack`; nada de rede/IO pesado na thread da interface.

## Review Focus

1. Nome de mundo `..`, `a/b`, vazio, absoluto, ou pasta que é link simbólico para fora: nunca apaga fora de `saves/` e o alvo do link sobrevive (Task 2 `remove_world_*`).
2. `latest.log` enorme (centenas de MB), sem quebra de linha, UTF-8 inválido, ausente ou sendo regravado: lê só o final, não trava nem dá pane (Task 1 `tail_text_*`).
3. Apagar mundo com o jogo aberto ou durante instalação: botão desligado (Task 2 `can_delete_world_*`).
4. `filename` da API com `../x.jar`, `a/b.jar`, `x.exe`, vazio ou gigante; sha1 que não confere: nada é gravado em `mods/` (Task 5 `safe_jar_name_*`, `install_*`).
5. Dependência circular, muito profunda, ou já presente no pack/registro: não repete, não baixa duas vezes, termina (Task 5 `deps_*`).
6. `extra-mods.json` corrompido/ausente, e Remover de um mod cujo arquivo já sumiu: não derruba a tela nem apaga outra coisa (Task 5 `registry_*`; Task 6).
7. Sem internet: busca e instalação de mods mostram erro claro; abas Logs/Mundos/Arquivos funcionam offline (Task 7).

---

## File Structure

- Create `src/instfs.rs` — `tail_text`, `human_bytes`, `World`, `list_worlds_in`, `remove_world_in`, `dir_size`, `TopEntry`, `list_top_in`.
- Create `src/extra_mods.rs` — registro, escolha de versão, dependências, `safe_jar_name`, `install_mod`, `remove_extra_in`.
- Create `src/ui_tabs.rs` — abas Logs/Mundos/Arquivos e painel "Adicionar mods".
- Modify `src/search.rs` (`Kind`), `src/ui_detail.rs` (abas; "adicionado por você" e Remover na lista), `src/main.rs` (módulos e estado).

---

### Task 1: Abas e Logs

**Files:** Create `src/instfs.rs`, `src/ui_tabs.rs`; Modify `src/ui_detail.rs` (abas), `src/main.rs` (`mod instfs; mod ui_tabs;`, estado do log).

**Interfaces:**
- Produces:
  - `instfs::tail_text(path: &Path, max_lines: usize, max_bytes: u64) -> Option<String>` — `None` se o arquivo não existe/ilegível; lê só os últimos `max_bytes`; se cortou no meio, descarta a 1ª linha parcial; UTF-8 inválido vira `�` (lossy); devolve no máximo `max_lines` linhas finais.
  - `instfs::human_bytes(n: u64) -> String` ("0 B", "512 B", "1,5 KB", "12,3 MB", "1,2 GB"; base 1024, uma casa, vírgula decimal, sem ",0").
  - `instfs::log_path_in(base: &Path, slug: &str) -> Option<PathBuf>` — `instance_dir_in(base, slug)/logs/latest.log`; `None` para slug inválido.
  - `App::logs_tab(&mut self, ui, slug)`; `pub(crate) const TAB_LABELS: [&str; 4]` em `ui_tabs.rs`.

- [ ] **Step 1: Testes (RED)** em `instfs.rs`: `tail_text_missing_is_none`; `tail_text_short_file_returns_all_lines`; `tail_text_keeps_only_last_n_lines` (1000 linhas, `max_lines=500` → começa na 501ª); `tail_text_huge_file_reads_only_the_end` (arquivo de 3 MiB de `x\n` com `max_bytes=1024` → ≤ 1024 bytes e sem linha parcial no começo); `tail_text_no_newlines_at_all` (1 MiB sem `\n` → devolve o final, sem pânico); `tail_text_invalid_utf8_is_lossy`; `human_bytes_examples` (0, 512, 1536→"1,5 KB", 12_897_484→"12,3 MB", 1 GiB→"1 GB"); `log_path_rejects_bad_slug` (`"../x"`→`None`).
- [ ] **Step 2:** `cargo test instfs::` → FAIL (não compila).
- [ ] **Step 3:** Implementar `instfs.rs` (seek no fim, `Read::take`).
- [ ] **Step 4:** `cargo test instfs::` → PASS.
- [ ] **Step 5:** Abas: trocar `glass::tabs(..., &["Conteúdo"], ...)` por `TAB_LABELS`; o corpo atual vira `match self.detail_tab { 0 => conteúdo, 1 => arquivos (placeholder "Em breve" até a Task 3), 2 => mundos (placeholder até a Task 2), 3 => self.logs_tab(ui, slug) }`; `leave_detail` zera `detail_tab`. `logs_tab`: leitura numa thread (`tail_text(..., 500, 256*1024)`) com resultado em canal por slug; texto em fonte monoespaçada dentro de `ScrollArea` rolada para o fim; botões **Atualizar**, **Copiar tudo** (`ctx.copy_text`) e **Abrir pasta** (`opener_command` na pasta `logs`); recarrega sozinho a cada 2 s se `active_slug == slug` e fase `Playing`; sem arquivo: "Este modpack ainda não foi jogado."
- [ ] **Step 6:** `cargo test` verde; screenshot da aba Logs com dados reais (jogar/ter `logs/latest.log` numa instância de `run/`; gancho `PHALANX_TAB_DETAIL=<n>` para abrir a aba) e do estado vazio.
- [ ] **Step 7: Commit** `feat: abas do modpack e aba Logs`.

### Task 2: Mundos

**Files:** Modify `src/instfs.rs`, `src/ui_tabs.rs`.

**Interfaces:**
- Produces: `instfs::World { pub name: String, pub modified: Option<u64> }`; `instfs::list_worlds_in(base: &Path, slug: &str) -> Vec<World>` (só diretórios reais — pula links simbólicos e arquivos —, mais recentes primeiro, `modified` = mtime da pasta em segundos Unix); `instfs::remove_world_in(base: &Path, slug: &str, name: &str) -> anyhow::Result<()>` (nome = um único trecho, não vazio, ≠ `.`/`..`, sem `/` `\` nem NUL; tem que existir como diretório real e não-link direto de `saves/`; `remove_dir_all` não segue links); `instfs::dir_size(path: &Path) -> u64` (soma recursiva sem seguir links; erros ignorados); `ui_tabs::can_delete_world(slug: &str, active: Option<&str>, phase_busy: bool) -> bool` (`false` se `phase_busy` e `active == Some(slug)`... e também `false` se qualquer tarefa está em andamento para o mesmo pack); `App::worlds_tab(&mut self, ui, slug)`.

- [ ] **Step 1: Testes (RED):** `list_worlds_only_real_dirs_newest_first` (dirs + arquivo solto + link para fora; ordem por mtime com `filetime`-free: usar `std::fs::File::set_modified`); `remove_world_deletes_only_that_folder`; `remove_world_rejects_bad_names` (`""`, `"."`, `".."`, `"a/b"`, `"../x"`, `"/etc"`, `"a\\b"`); `remove_world_refuses_symlink_and_target_survives` (unix); `remove_world_missing_is_error`; `dir_size_sums_files_and_ignores_symlinks`; `can_delete_world_blocked_while_busy_same_pack`.
- [ ] **Step 2:** `cargo test instfs:: ui_tabs::` → FAIL.
- [ ] **Step 3:** Implementar. Aba: lista com nome, "há N dias" (`fmt::ago_iso` não serve: usar `fmt::ago(now, Some(modified))` sem o prefixo "nunca"), tamanho (calculado em thread, "calculando…" até chegar; cache por `(slug, nome, modified)`), **Abrir pasta** e **Apagar…**; confirmação inline em português ("Apagar o mundo “X”? Não dá para desfazer."); apagar roda numa thread e atualiza a lista; vazio: "Nenhum mundo ainda."
- [ ] **Step 4:** `cargo test` verde; screenshot com mundos de teste (criar pastas em `run/instances/<pack>/saves/`), confirmação e vazio; apagar de verdade um mundo de teste.
- [ ] **Step 5: Commit** `feat: aba Mundos`.

### Task 3: Arquivos

**Files:** Modify `src/instfs.rs`, `src/ui_tabs.rs`.

**Interfaces:**
- Produces: `instfs::TopEntry { pub name: String, pub is_dir: bool, pub size: u64, pub items: Option<usize> }`; `instfs::list_top_in(base: &Path, slug: &str) -> Vec<TopEntry>` (primeiro nível da instância: pastas primeiro, depois arquivos, cada grupo por nome sem diferenciar maiúsculas; `items` = quantidade de entradas diretas da pasta; `size` = `dir_size`/tamanho do arquivo; links simbólicos aparecem sem tamanho e sem `items`); `App::files_tab`.

- [ ] **Step 1: Testes (RED):** `list_top_dirs_first_then_files_sorted`, `list_top_counts_items_and_sizes`, `list_top_symlink_has_no_size`, `list_top_missing_instance_is_empty`.
- [ ] **Step 2:** `cargo test instfs::list_top` → FAIL.
- [ ] **Step 3:** Implementar; aba: linha com ícone (pasta/arquivo desenhados), nome, "N itens"/tamanho (`human_bytes`) calculado em thread, botão **Abrir** (`opener_command` no caminho completo; o nome vem da listagem, nunca do usuário). Não rola listas gigantes: `show_rows`.
- [ ] **Step 4:** `cargo test`; screenshot da aba com a instância de `run/`.
- [ ] **Step 5: Commit** `feat: aba Arquivos`.

### Task 4: Busca de mods (`search::Kind`)

**Files:** Modify `src/search.rs`, `src/ui_discover.rs` (só o necessário para compilar).

**Interfaces:**
- Produces: `search::Kind { Modpack, Mod }` (`Copy, PartialEq, Debug`); `Query.kind: Kind` (padrão `Modpack`); `facets` usa `project_type:modpack` ou `project_type:mod` conforme `kind`; `parse_search` continua descartando hits sem Minecraft suportado.

- [ ] **Step 1: Testes (RED):** `facets_use_project_type_of_kind` (Mod → `["project_type:mod"]` na 1ª posição, com `mc`); `default_kind_is_modpack` (todos os testes antigos seguem passando).
- [ ] **Step 2:** `cargo test search::` → FAIL.
- [ ] **Step 3:** Implementar `Kind` e usá-lo em `facets`; teste de rede ignorado `search_real_mod` (busca "sodium" com `Kind::Mod` devolve slug `sodium`).
- [ ] **Step 4:** `cargo test` verde (tela Descobrir continua só de modpacks).
- [ ] **Step 5: Commit** `feat: busca generalizada para mods`.

### Task 5: Mods extras — registro e instalação (`src/extra_mods.rs`)

**Files:** Create `src/extra_mods.rs`; Modify `src/main.rs` (`mod extra_mods;`).

**Interfaces:**
- Consumes: `launcher::{Job, Algo, ensure_file, host_allowed, http_client}` (tornar `pub(crate)` o que for preciso), `modrinth::{fetch_versions-like, index_files}`, `instance::{instance_dir_in, pack_index_path_in}`.
- Produces:
  - `ExtraMod { project_id: String, slug: String, title: String, version: String, file: String, sha1: String, dependency: bool }` (`Serialize, Deserialize, Clone, PartialEq, Debug`).
  - `registry_path_in(base, slug) -> Option<PathBuf>`; `load_in(base, slug) -> Vec<ExtraMod>` (ausente/corrompido → vazio); `save_in(base, slug, &[ExtraMod]) -> Result<()>` (atômico: `.tmp` + rename).
  - `safe_jar_name(name: &str) -> Option<String>` (um único trecho, termina em `.jar` sem diferenciar maiúsculas, sem controle/`/`/`\`, 1–128 chars).
  - `valid_project_ref(s: &str) -> bool` (`[A-Za-z0-9_-]{2,64}`; aceita slug ou ID).
  - `pick_mod_version<'a>(versions: &'a Value, mc: &str) -> Option<&'a Value>` (Fabric + `game_versions` contém `mc`; prefere `release` > `beta` > `alpha`; dentro do tipo a primeira = mais nova).
  - `required_deps(version: &Value) -> Vec<String>` (`project_id` das dependências `required` com `project_id` não nulo, sem repetir).
  - `async fn install_mod(client: &reqwest::Client, base: &Path, pack_slug: &str, mc: &str, project: &str) -> Result<Vec<ExtraMod>>` — instala o mod e as dependências obrigatórias (profundidade ≤ 3, sem repetir o que já está no registro ou cujo sha1 está no `pack-index.json`), grava em `mods/`, registra e devolve o que foi instalado; qualquer falha antes de gravar não deixa `.jar` parcial (usa `ensure_file`, que confere o hash e grava via `.part`).
  - `remove_extra_in(base, slug, project_id: &str) -> Result<()>` — apaga do disco só o arquivo listado no registro (se existir) e tira a entrada; arquivo ausente não é erro.

- [ ] **Step 1: Testes (RED):** `safe_jar_name_accepts_and_rejects` (`"sodium-1.0.jar"` ok; `"../x.jar"`, `"a/b.jar"`, `"x.exe"`, `""`, `"x.jar\n"`, 200 letras → `None`; `"X.JAR"` ok); `valid_project_ref_examples`; `pick_mod_version_prefers_release_then_beta_and_matches_mc`; `required_deps_only_required_and_deduped`; `deps_stop_at_depth_3_and_skip_cycles` (função pura `plan_installs(root: &str, graph: &dyn Fn(&str) -> Vec<String>, present: &HashSet<String>, max_depth: usize) -> Vec<String>` que devolve a ordem de instalação: dependências antes, sem repetir, sem o que está em `present`); `registry_roundtrip_and_corrupt_is_empty`; `registry_path_rejects_bad_slug`; `remove_extra_deletes_only_listed_file` (cria `mods/a.jar` listado e `mods/b.jar` não listado; remove `a`; `b` fica); `remove_extra_missing_file_is_ok`; `install_rejects_sha1_mismatch_and_writes_nothing` (servidor HTTP local mínimo em `127.0.0.1` via `tokio::net::TcpListener` servindo bytes com sha1 diferente; instala só se `host_allowed` aceitar localhost — se não aceitar, o teste usa o `Job` direto contra o servidor local para provar que o hash errado não grava).
- [ ] **Step 2:** `cargo test extra_mods::` → FAIL.
- [ ] **Step 3:** Implementar. `install_mod`: `GET /v2/project/{project}/version?loaders=["fabric"]&game_versions=["<mc>"]` com `project` validado por `valid_project_ref`; `plan_installs` decide a ordem; URL do arquivo passa por `host_allowed`; `file` por `safe_jar_name`; destino `instance_dir_in(base, slug)/mods/<file>`.
- [ ] **Step 4:** `cargo test extra_mods::` → PASS; teste de rede ignorado `install_real_small_mod` (num diretório temporário, instala `sodium` para `1.21.4`).
- [ ] **Step 5: Commit** `feat: instalação segura de mods extras`.

### Task 6: Painel "Adicionar mods" e lista (UI)

**Files:** Create/Modify `src/ui_tabs.rs`, `src/ui_detail.rs`, `src/main.rs`.

**Interfaces:**
- Consumes: `search::{Query, Kind, search}`, `ui_discover::Discover` (reuso do estado de busca: debounce, `seq`, `accept`, `edit`), `extra_mods::{install_mod, remove_extra_in, load_in}`, `instance::load_in` (o `mc` do pack).
- Produces: `App::add_mods_panel(&mut self, ui, slug, mc: &str)`; `ui_tabs::can_add_mods(slug: &str) -> bool` (`false` para `DEFAULT_SLUG`); linhas "adicionado por você" (selo + botão **Remover**) na lista de Conteúdo, vindas de `extra_mods::load_in`; `App::mod_search: Discover` com `query.kind = Mod` e `query.mc = Some(mc)`.

- [ ] **Step 1: Testes (RED):** `can_add_mods_excludes_default_pack`; `extra_rows_merge_after_pack_rows` (função pura `merge_rows(pack: &[ModRow], extras: &[ExtraMod]) -> Vec<RowView>` com `RowView { title, version, file, icon_url: Option<String>, extra: bool }`, extras marcados e listados primeiro).
- [ ] **Step 2:** `cargo test ui_tabs::` → FAIL.
- [ ] **Step 3:** Implementar. No topo da aba Conteúdo: botão **Adicionar mods** (só se `can_add_mods` e o pack está instalado; no Stardust, a nota do Global Constraints). O painel abre embaixo com campo de busca, ordem e paginação como no Descobrir (reutilizar as funções de `ui_discover` sem copiar), cartas compactas (ícone 48, título, autor, descrição de 1 linha, downloads, **Instalar**/**Instalado**); Instalar roda `install_mod` numa thread (um por vez; desligado com o launcher ocupado), mostra "Instalando…" e erros curtos na carta; ao terminar recarrega os extras. **Remover** pede confirmação simples e chama `remove_extra_in`.
- [ ] **Step 4:** `cargo test` verde; execução real num pack de teste (**não** o Stardust): instalar um mod pequeno compatível, ver em `mods/` e `extra-mods.json`, ele aparecer como "adicionado por você", Remover apaga só ele; Stardust mostra a nota e nenhum botão.
- [ ] **Step 5: Commit** `feat: adicionar mods individuais dentro do modpack`.

### Task 7: Acabamento e verificação final

- [ ] **Step 1:** Prints finais de cada aba (Conteúdo com extras, Arquivos, Mundos com confirmação, Logs, estados vazios) e offline com `unshare -rn` (Logs/Mundos/Arquivos funcionam; busca/instalação de mods mostram erro claro).
- [ ] **Step 2:** `cargo build` sem warnings; `cargo test` verde; `grep -rn "allow(dead_code)" src` vazio; testes de rede: `cargo test -- --ignored search_real extra install_real`.
- [ ] **Step 3: Commit** `chore: acabamento da etapa 4` (se houver mudanças).

---

## Self-Review

- **Cobertura da spec:** abas (T1), Logs (T1), Mundos com apagar seguro (T2), Arquivos (T3), busca de mods só no pack (T4+T6), instalação com hash/dependências/registro/Remover (T5+T6), Stardust excluído (T6 + Global Constraints), offline (T7). O botão "Procurar no Descobrir" já foi feito (commit `9c78949`, branch `adicionar-descobrir`; esta branch parte de lá? — **a branch `etapa4-abas-do-modpack` sai da `adicionar-descobrir`, então já o inclui**).
- **Consistência de tipos:** `Query.kind` (T4) usado em T6; `ExtraMod` (T5) usado em T6; `instfs` (T1–T3) usados em `ui_tabs`.
- **Proporção:** tarefas por entrega testável; corpos de função não escritos.
