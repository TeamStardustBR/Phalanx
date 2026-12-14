# Etapa 3 — Descobrir Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Tela **Descobrir**: buscar modpacks Fabric no Modrinth (visual do app do Modrinth, em Liquid Glass) e instalar com um clique (adiciona à biblioteca e baixa tudo).

**Architecture:** `src/search.rs` (puro + uma chamada HTTP: consulta, facetas, parse dos resultados), helpers de texto em `src/fmt.rs`, `src/ui_discover.rs` (`impl App`: estado, página, cartas, filtros, instalar). Buscas e instalações rodam em threads e entregam por canal (`Arc<Mutex<..>>`), como `add_modpack`; busca velha é ignorada por número de sequência. Instalar reaproveita `add_modpack` (hoje em `ui_library.rs`, passa a `pub(crate)`) e `App::play_with(ctx, slug, false, false)` (o fluxo do Reinstalar: baixa sem abrir o jogo).

**Tech Stack:** Rust 2024, eframe/egui 0.37, reqwest 0.13, serde_json, tokio (runtime por thread), tempfile (dev). Sem dependência nova (datas ISO lidas à mão).

**Spec:** `docs/superpowers/specs/2026-11-27-descobrir-design.md` (+ `2026-11-26-modpack-library-design.md`, seção Descobrir). Referência visual: print do app do Modrinth (aba "Descobrir pacotes de mods": busca, "Ordenar por", "Ver", paginação `‹ 1 2 … N ›`, cartas com ícone grande, título + "por autor", descrição de 2 linhas, chips, à direita downloads/seguidores/"Há 2 semanas" e botão Instalar; painel de filtros à direita).

## Global Constraints

- Só Fabric; só `project_type:modpack`; Minecraft suportado = `modrinth::mc_supported` (1.19+ e 26.x).
- Busca espera **300 ms** depois da última tecla; ordenações: Relevância, Downloads, Seguidores, Mais novos, Atualizados; "Ver": 10, 20 (padrão), 50.
- Nada de rede nem decodificação de imagem na thread da interface; ícones só via `IconCache`.
- Slug vindo da API só vira ação se passar `library::valid_slug` (minúsculas); senão a carta mostra o pack sem botão Instalar.
- Um download por vez (o progresso é global: `launcher::PROGRESS` + `phase`): com o launcher ocupado, todos os Instalar ficam desligados.
- Textos em português; erros sem jargão. Zero warnings, sem `allow(dead_code)`; commits na branch `etapa3-descobrir`.

## Review Focus

1. Texto digitado com `&`, `=`, `"`, `[`, emoji, só espaços ou vazio: vira parâmetro codificado (nunca quebra a URL nem as facetas); vazio = lista por relevância (Task 1 `query_params_encode_*`).
2. Resposta fora de ordem (busca antiga chega depois da nova) não pisa o resultado atual (Task 3 `seq_*`).
3. Hit com `icon_url` nulo, descrição vazia/estranha, `versions` vazio ou só antigas, slug inválido: não derruba a tela; sem versão suportada é descartado (Task 1 `parse_*`).
4. Página além do fim / `total_hits` 0: mensagem "Nenhum modpack encontrado", paginação some, sem divisão por zero (Task 2 `page_links_*`; Task 4).
5. Sem internet: mostra o erro, mantém a lista anterior, e a busca pode ser repetida (Task 3 + verificação com `unshare -rn`).
6. Clique duplo/rápido em Instalar, ou Instalar com outro download rodando, não adiciona duas vezes nem inicia dois downloads (Task 6 `install_guard_*`).

---

## File Structure

- Create `src/search.rs` — consulta, facetas, `Hit`, `parse_search`, `search()` HTTP.
- Modify `src/fmt.rs` — `compact_count`, `iso_to_unix`, `ago_iso`, `page_links`.
- Create `src/ui_discover.rs` — estado da tela, debounce/sequência, página, cartas, painel de filtros, instalar.
- Modify `src/main.rs` — `mod search; mod ui_discover;`, `Page::Discover`, item e ícone (bússola) na barra, painel direito trocado na tela, campos de estado, ganchos de teste.
- Modify `src/ui_library.rs` — `add_modpack` vira `pub(crate)`.

---

### Task 1: Busca no Modrinth (`src/search.rs`)

**Files:** Create `src/search.rs`; Modify `src/main.rs` (`mod search;`).

**Interfaces:**
- Produces:
  - `pub enum Sort { Relevance, Downloads, Follows, Newest, Updated }` (`Copy, PartialEq, Debug`), `Sort::ALL: [Sort; 5]`, `Sort::label(self) -> &'static str` ("Relevância", "Downloads", "Seguidores", "Mais novos", "Atualizados"), `Sort::index(self) -> &'static str` (`relevance`, `downloads`, `follows`, `newest`, `updated`).
  - `pub struct Query { pub text: String, pub sort: Sort, pub mc: Option<String>, pub category: Option<String>, pub limit: usize, pub offset: usize }` (`Clone, PartialEq, Debug`, `Default`: vazio, Relevance, None, None, 20, 0).
  - `pub fn facets(q: &Query) -> String` — JSON `[["project_type:modpack"],["categories:fabric"], ["versions:<mc>"]?, ["categories:<cat>"]?]`.
  - `pub fn query_params(q: &Query) -> Vec<(&'static str, String)>` — `query` (só se não vazio depois de `trim`), `facets`, `index`, `limit`, `offset`.
  - `pub struct Hit { pub slug: String, pub title: String, pub author: String, pub description: String, pub categories: Vec<String>, pub environment: Env, pub icon_url: Option<String>, pub downloads: u64, pub follows: u64, pub updated: String }` e `pub enum Env { Client, ClientServer, Other }` (de `client_side`/`server_side`: server `unsupported` → Client; ambos não-`unsupported` → ClientServer).
  - `pub struct Page { pub hits: Vec<Hit>, pub total: usize }`; `pub fn parse_search(v: &Value) -> Page` — descarta hits sem nenhuma versão `mc_supported` e sem `slug`/`title`; `total` = `total_hits`.
  - `pub async fn search(client: &reqwest::Client, q: &Query) -> anyhow::Result<Page>` — `GET https://api.modrinth.com/v2/search` com `query_params`; status não-2xx vira erro em português via `modrinth::meta_error` ou texto próprio.

- [ ] **Step 1: Testes (RED)** em `search.rs`: `facets_have_modpack_and_fabric_and_optional_filters` (sem filtros = 2 grupos; com `mc="1.21.4"` e `category="lightweight"` = 4, na ordem acima); `query_params_encode_*` (texto `"a&b=c\"[x]"` fica intacto como valor, pois o reqwest codifica; texto `"   "` não gera `query`; `offset`/`limit`/`index` presentes); `sort_labels_and_indexes`; `parse_extracts_fields_from_a_real_shaped_hit` (usar um hit com os campos do exemplo real: `slug`, `title`, `author`, `description`, `categories`, `client_side`, `server_side`, `icon_url`, `downloads`, `follows`, `date_modified`, `versions`); `parse_drops_unsupported_and_incomplete_hits` (versões só `["1.12.2"]`, sem slug, `versions` ausente); `parse_icon_null_and_empty_description_ok`; `parse_total_hits_missing_is_zero`.
- [ ] **Step 2:** `cargo test search::` → FAIL (não compila).
- [ ] **Step 3:** Implementar o que está em Interfaces. `facets` monta com `serde_json::json!` (nunca concatenar texto do usuário). `Hit.updated` = `date_modified` (ISO).
- [ ] **Step 4:** `cargo test search::` → PASS; teste `#[ignore]` de rede `search_real_modrinth` (busca "fabulously", espera ≥1 hit com slug `fabulously-optimized`).
- [ ] **Step 5: Commit** `feat: busca de modpacks no Modrinth`.

### Task 2: Textos e paginação (`src/fmt.rs`)

**Files:** Modify `src/fmt.rs`.

**Interfaces:**
- Produces: `pub fn compact_count(n: u64) -> String` ("684", "1,2 mil", "15,4 mi", "19,63 mi": vírgula decimal, até 2 casas sem zeros à direita, mil ≥ 1 000, mi ≥ 1 000 000, bi ≥ 1 000 000 000); `pub fn iso_to_unix(s: &str) -> Option<u64>` (RFC 3339 `2026-11-14T17:16:52.017772+00:00`/`Z`, só UTC e `+00:00`; outro formato → `None`; antes de 1970 → `None`); `pub fn ago_iso(now: u64, iso: &str) -> String` ("Há 2 semanas", "Há 11 meses", "Mês passado", "Há 3 dias", "Agora há pouco"; ISO inválido → ""); `pub fn page_links(current: usize, pages: usize) -> Vec<Option<usize>>` (páginas 1-based; `None` = reticências; sempre 1 e `pages`, janela de 1 vizinho em volta de `current`; `pages ≤ 1` → vazio; `current` fora do intervalo é limitado).

- [ ] **Step 1: Testes (RED):** `compact_count_examples` (684→"684", 1200→"1,2 mil", 15_400_000→"15,4 mi", 19_628_427→"19,63 mi", 0→"0"); `iso_to_unix_known_value` (`1970-01-02T00:00:00Z`→86400; `2026-11-14T17:16:52.017772+00:00` == valor calculado à mão em UTC) e rejeita lixo; `ago_iso_weeks_months_and_future_clock` (futuro → "Agora há pouco"); `page_links_shapes` (`(1,1)`→[], `(1,3)`→[1,2,3], `(1,967)`→[1,2,None,967], `(5,10)`→[1,None,4,5,6,None,10], `(10,10)`→[1,None,9,10], `(99,5)` limitado a 5).
- [ ] **Step 2:** `cargo test fmt::` → FAIL.
- [ ] **Step 3:** Implementar à mão (dias desde 1970 pelo algoritmo "days from civil"; sem chrono).
- [ ] **Step 4:** `cargo test fmt::` → PASS.
- [ ] **Step 5: Commit** `feat: textos compactos e paginação para o Descobrir`.

### Task 3: Estado, busca em segundo plano e rota (`src/ui_discover.rs`, `src/main.rs`)

**Files:** Create `src/ui_discover.rs`; Modify `src/main.rs`.

**Interfaces:**
- Consumes: `search::{Query, Page, search}`, `launcher::http_client`.
- Produces:
  - `pub(crate) const SEARCH_WAIT: f64 = 0.3;` `pub(crate) fn debounce_due(last_edit: Option<f64>, now: f64) -> bool` (`true` só com `last_edit` e `now - last_edit >= SEARCH_WAIT`).
  - `pub(crate) struct Discover { query: Query, text_edited_at: Option<f64>, seq: u64, loading: bool, results: Option<search::Page>, error: Option<String>, hide_installed: bool, installing: Option<String>, install_errors: HashMap<String,String>, incoming: Arc<Mutex<Option<(u64, Result<search::Page,String>)>>> }` com `Default`; `fn accept(&mut self, seq: u64, res: Result<Page,String>) -> bool` (só aceita `seq == self.seq`: sucesso troca `results` e limpa `error`; falha só põe `error`, **mantém** `results`; devolve se aceitou; sempre `loading=false` quando aceita).
  - `App::discover: Discover`; `App::start_search(&mut self, ctx)` (incrementa `seq`, `loading=true`, thread com runtime próprio, grava em `incoming` e `request_repaint`); `Page::Discover` (rota, item "Descobrir" na barra entre Jogar e Ajustes com ícone de bússola desenhado no estilo dos outros: círculo + losango); busca inicial automática ao abrir a página pela primeira vez (relevância).
  - Gancho de teste: `PHALANX_PAGE=discover` abre a tela; `PHALANX_DISCOVER_QUERY=<texto>` preenche a busca.

- [ ] **Step 1: Testes (RED):** `debounce_waits_300ms` (None→false; 0.29→false; 0.30→true); `seq_ignores_stale_results` (aceita seq atual; descarta seq antigo sem mexer no estado); `seq_failure_keeps_previous_results` (resultado anterior permanece, `error` preenchido, `loading=false`); `new_query_resets_offset` (mudar texto/ordem/filtro/“Ver” volta `offset` a 0 — via `Discover::set_query_text` etc. ou método único `touch_query`).
- [ ] **Step 2:** `cargo test ui_discover::` → FAIL.
- [ ] **Step 3:** Implementar. Debounce: a página, a cada quadro, se `debounce_due` dispara `start_search` e zera `text_edited_at`; enquanto espera, `ctx.request_repaint_after(300ms)`. Página provisória: campo de busca + `ui.weak("N resultados")`/erro/“Carregando…” (as cartas vêm na Task 4).
- [ ] **Step 4:** `cargo test` todo verde; rodar `PHALANX_DATA_DIR=$PWD/run PHALANX_PAGE=discover` e conferir com screenshot (`PHALANX_SCREENSHOT`, `PHALANX_SHOT_AT`) que a barra mostra o item e a contagem de resultados aparece.
- [ ] **Step 5: Commit** `feat: rota Descobrir com busca em segundo plano`.

### Task 4: Cartas de resultado (visual do Modrinth)

**Files:** Modify `src/ui_discover.rs`.

**Interfaces:**
- Consumes: `glass::{material_shapes, glass_button, pill}`, `IconCache::get`, `fmt::{compact_count, ago_iso}`, `ui_library::{ellipsize, now_unix}`.
- Produces: `App::discover_page(&mut self, ui: &mut egui::Ui)` e `App::result_card(&mut self, ui, bd, hit: &search::Hit, in_library: bool, busy: bool)`.

- [ ] **Step 1: Teste (RED)** de lógica pura: `chips_for(hit: &Hit) -> Vec<String>` em `ui_discover.rs` — primeiro o ambiente ("Cliente" / "Cliente e servidor"), depois até 3 categorias traduzidas (`category_label`: adventure→Aventura, challenging→Desafiador, combat→Combate, kitchen-sink→Misto, lightweight→Leve, magic→Magia, multiplayer→Multijogador, optimization→Otimização, quests→Missões, technology→Tecnologia; desconhecida → capitalizada), e por último "Fabric"; testes `chips_order_and_limit`, `category_label_known_and_unknown`.
- [ ] **Step 2:** `cargo test ui_discover::chips` → FAIL.
- [ ] **Step 3:** Implementar `chips_for`/`category_label` e a carta: material de vidro, ícone 96×96 (placeholder quando ainda não carregou ou `None`), título (truncado) + "por autor" fraco, descrição em até 2 linhas (truncada), chips em pílulas, coluna direita com downloads (`compact_count`), seguidores e `ago_iso(now_unix(), &hit.updated)`, e o botão (ainda sem ação: desenhado "Instalar"/"Na biblioteca" desligado). Lista vertical com `ScrollArea` e `show_rows` (altura fixa de carta ≈ 140) para só pedir ícones das cartas visíveis. Estados: carregando (texto), vazio ("Nenhum modpack encontrado."), erro (texto em vermelho suave + "Tentar de novo" que repete a busca).
- [ ] **Step 4:** `cargo test`; screenshot online mostrando cartas reais (ex.: Fabulously Optimized com 19,63 mi) e conferir contra o print de referência (alinhamentos, sem texto sobreposto em largura estreita `PHALANX_SIZE=700x600`).
- [ ] **Step 5: Commit** `feat: cartas de resultado do Descobrir`.

### Task 5: Barra de controles, paginação e filtros

**Files:** Modify `src/ui_discover.rs`, `src/main.rs` (painel direito da tela).

**Interfaces:**
- Consumes: `fmt::page_links`, `search::Sort`, `glass::{toggle, pill}`.
- Produces: `pub(crate) const FILTER_VERSIONS: [&str; 8]` (1.21.4, 1.21.1, 1.20.6, 1.20.4, 1.20.1, 1.19.4, 1.19.2, 26.1 — todas passam `mc_supported`; teste `filter_versions_are_supported`), `pub(crate) const CATEGORIES: [&str; 10]` (slugs do Modrinth da Task 4), `fn page_count(total: usize, limit: usize) -> usize` (0 se `total==0`; `limit==0` tratado como 1), `fn offset_for_page(page: usize, limit: usize) -> usize` (page 1-based; 0 vira 1).

- [ ] **Step 1: Testes (RED):** `page_count_rounds_up_and_handles_zero`, `offset_for_page_is_zero_based_and_clamped`, `filter_versions_are_supported`.
- [ ] **Step 2:** `cargo test ui_discover::` → FAIL.
- [ ] **Step 3:** Implementar: linha de controles ("Ordenar por: <menu>", "Ver: 10/20/50", paginação `‹ 1 2 … N ›` clicável, página atual destacada); qualquer mudança de ordenação/“Ver”/filtro/texto zera o offset e busca na hora (sem esperar os 300 ms; só texto espera); clicar numa página muda `offset` e busca. Na tela Descobrir o painel direito (em vez de "Jogando como/Notícias") mostra **Ocultar já instalado** (toggle; filtra os hits pela biblioteca local, só visual), **Versão do jogo** (Todas + `FILTER_VERSIONS`) e **Categoria** (Todas + `CATEGORIES` com `category_label`), cada um recolhível como no print. Sem o campo de nick nessa tela (o nick continua na tela Jogar).
- [ ] **Step 4:** `cargo test`; screenshots: ordenação por Downloads, filtro de versão 1.20.1, categoria Leve, página 2, "Ocultar já instalado" ligado (some o que já está na biblioteca de `run/`).
- [ ] **Step 5: Commit** `feat: ordenação, paginação e filtros no Descobrir`.

### Task 6: Instalar (adiciona à biblioteca e baixa tudo)

**Files:** Modify `src/ui_discover.rs`, `src/ui_library.rs` (`add_modpack` → `pub(crate)`), `src/main.rs` (drenar resultado de instalação e iniciar `play_with`).

**Interfaces:**
- Consumes: `ui_library::add_modpack(&str, &Arc<Mutex<Library>>) -> Result<(String, ProjectMeta), String>`, `App::play_with(ctx, slug, false, false)`, `App::task_status`/progresso global (`launcher::PROGRESS`, `phase`, `active_slug`).
- Produces: `fn can_install(slug: &str, in_library: bool, busy: bool, installing: &Option<String>) -> bool` (`valid_slug(slug)` e não está na biblioteca e launcher livre e nenhuma instalação em andamento); `App::install_from_discover(&mut self, ctx, slug: &str)`.

- [ ] **Step 1: Testes (RED):** `install_guard_blocks_duplicates_busy_and_invalid` (já na biblioteca → false; `busy` → false; `installing=Some(_)` → false; slug `"../x"` → false; caso feliz → true).
- [ ] **Step 2:** `cargo test ui_discover::install` → FAIL.
- [ ] **Step 3:** Implementar: clique em **Instalar** → `installing = Some(slug)` + thread `add_modpack(slug)`; quando o resultado chega (drenado em `ui()`): sucesso → `installing=None`, `metas` atualizado como no fluxo Adicionar, e `play_with(ctx, &slug, false, false)`; falha → `install_errors[slug]`. Enquanto `active_slug == slug` e a fase é `Working`, a carta troca o botão por `glass_progress` com `launcher::overall_progress`/texto da etapa; terminou → "Na biblioteca" (ou erro curto na carta se a fase for `Error`; o pack fica na biblioteca e o Reinstalar/Jogar tenta de novo). Todos os outros Instalar ficam desligados enquanto `busy`.
- [ ] **Step 4:** `cargo test` verde; execução real: instalar um pack pequeno e novo pelo Descobrir (ex.: `vanilla-perfected`, se removido de `run/` antes) e conferir carta mostrando progresso → "Na biblioteca", pack aparecendo na tela Jogar, `instance.json` criado; repetir o clique durante o download (nada duplica). Offline (`unshare -rn`): Instalar mostra erro claro e não deixa pack pela metade na biblioteca quando o `add_modpack` falha.
- [ ] **Step 5: Commit** `feat: instalar modpack direto do Descobrir`.

### Task 7: Acabamento e verificação final

**Files:** Modify o que as verificações mostrarem.

- [ ] **Step 1:** Prints finais: Descobrir com resultados reais (largura padrão e `PHALANX_SIZE=700x600`), estado vazio (busca `zzzzqqqq`), erro offline com lista anterior preservada, carta "Na biblioteca", carta com progresso. Comparar com o print do Modrinth e ajustar espaçamentos/alinhamentos.
- [ ] **Step 2:** `cargo build` sem warnings; `cargo test` verde; `grep -rn "allow(dead_code)" src` vazio.
- [ ] **Step 3:** Rodar o teste de rede ignorado: `cargo test search_real_modrinth -- --ignored`.
- [ ] **Step 4: Commit** `chore: acabamento do Descobrir` (se houver mudanças).

---

## Self-Review

- **Cobertura da spec:** barra lateral (T3), busca com 300 ms (T3), ordenação/“Ver”/paginação/filtros (T5), cartas com chips/estatísticas/“Há N” (T2+T4), Instalar = adicionar + baixar com progresso, “Na biblioteca”, erros (T6), offline (T3/T6/T7), não-objetivos respeitados (sem outras abas, sem prévia). "Clicar no corpo da carta abre detalhes se já está na biblioteca" — **adicionado à Task 4, Step 3** (o corpo da carta navega para `Page::Detail(slug)` quando `in_library`).
- **Consistência de tipos:** `Query`/`Page`/`Hit`/`Sort` (T1) usados em T3–T6; `page_links`/`compact_count`/`ago_iso` (T2) usados em T4/T5; `add_modpack` e `play_with` existentes.
- **Proporção:** tarefas por entregável testável; corpos de função não escritos.
