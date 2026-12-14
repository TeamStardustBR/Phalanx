# Biblioteca de modpacks, Descobrir e Java automático — desenho

Data: 2026-11-26 · Projeto: launcher Phalanx (Rust + egui) · Estado: **aguardando aprovação**

## Intenção e porquê

Hoje o launcher só abre **um** modpack (Stardust RP, fixo no config). O dono do servidor quer
que o launcher funcione como o app do Modrinth: o **Stardust RP é o modpack padrão e fica sempre
no topo**; o jogador pode **adicionar outros modpacks** (colando o link ou o slug do Modrinth)
ou **descobri-los** numa tela de busca; cada modpack vira uma **carta**; passar o mouse mostra
o ícone de jogar; clicar abre a **tela de detalhes** (referência: print do app do Modrinth).
O jogador **não deve instalar Java**: o launcher baixa o Java certo e guarda na pasta de dados.

## Objetivos

1. Pasta de dados do aplicativo (`app_userdata`) no lugar de `./run`.
2. Java baixado automaticamente (runtimes oficiais da Mojang), uma vez por versão, compartilhado.
3. Biblioteca: Stardust RP fixo e irremovível + outros modpacks adicionáveis/removíveis.
4. Adicionar por link/slug do Modrinth.
5. Tela **Descobrir**: busca de modpacks Fabric no Modrinth, com instalar.
6. Tela de detalhes por modpack (cabeçalho, abas, conteúdo do pack).
7. Registrar tempo jogado e última vez jogado por modpack.

## Fora do escopo (não objetivos)

- Loaders que não sejam **Fabric** (Forge, NeoForge, Quilt).
- **Minecraft 1.18 ou mais velho** (exigem extração de bibliotecas nativas e, os muito velhos,
  argumentos no formato antigo). Aparecem como "ainda não suportado" e ficam fora da busca.
- Atualizar um modpack já instalado e remover mods que saíram de uma versão para outra.
- Editar o conteúdo (ligar/desligar/remover mods, enviar arquivos), abas Mundos/Compartilhar.
- Login da Microsoft (continua offline), amigos, notícias reais.
- Várias instalações/jogos ao mesmo tempo (uma tarefa por vez).

## Anti-objetivos (seria falha mesmo que “funcionasse”)

- Baixar de hosts fora da lista permitida, ou pular a verificação de hash.
- Permitir remover ou corromper o Stardust RP.
- Executar algo baixado além do Java oficial da Mojang.
- Aceitar caminho com `..` ou absoluto vindo de um pacote (já é regra hoje; vale para o Java também).

## Restrições

- Linux, Windows e macOS são o alvo de distribuição; hoje o código só trata Linux. As mudanças
  desta etapa não podem piorar isso (usar a chave de plataforma da Mojang, não `linux` fixo).
- O egui não captura o quadro já desenhado: a refração distorce só o fundo gerado.
- Tudo na interface segue as decisões já aprovadas (vidro só na camada funcional, conteúdo em
  material padrão, fonte Adwaita Sans, fundo escuro com poeira de estrelas, abas e controles de vidro).

## Fatos verificados (2026-11-26)

| Minecraft | Java (componente Mojang) | Natives | Instalador atual |
|---|---|---|---|
| 1.20.5+ (1.21.4) | 21 (`java-runtime-delta`) | como biblioteca | funciona |
| 1.19–1.20.4 | 17 (`java-runtime-gamma`) | como biblioteca | funciona |
| 1.18.2 e antes | 17/8 | por classificador (extrair) | não funciona |
| 1.12.2 e antes | 8 (`jre-legacy`) | por classificador + args antigos | não funciona |

- O JSON de cada versão traz `javaVersion.component`. O catálogo
  `launchermeta.mojang.com/v1/products/java-runtime/<hash>/all.json` lista, por plataforma
  (`linux`, `windows-x64`, `mac-os`, `mac-os-arm64`, `windows-arm64`…), o manifesto de cada
  componente. Não há `linux` arm64.
- `java-runtime-delta` (21) no Linux: 136 arquivos, 205 links, 82 diretórios, ~109 MB. Os arquivos
  têm `downloads.raw` (sha1, size, url) e o campo `executable`.
- Versões novas existem: `java-runtime-epsilon` = Java 25 (Minecraft 26.x).

## Abordagens consideradas

**A. Biblioteca central em arquivo (escolhida).** `library.json` guarda a lista, a ordem, o
tempo jogado e a última jogada; metadados do Modrinth ficam em cache. Prós: ordem e “fixo no
topo” triviais, mostra modpacks ainda não instalados, tempo jogado persiste. Contras: arquivo
precisa ser lido com cuidado (corrompido não pode quebrar o launcher).

**B. Escanear `instances/`** e descobrir os modpacks pelas pastas. Contras: perde ordem e
modpacks não instalados, e não há lugar natural para tempo jogado. Descartada.

**C. Reaproveitar os perfis do app oficial do Modrinth.** Acopla a um app de terceiros e não
resolve Descobrir. Descartada (pode virar “importar” no futuro).

Para o **Java**: baixar os runtimes da Mojang (escolhido) em vez de Adoptium/Temurin: o nome do
componente já vem no JSON do Minecraft, tem hash por arquivo e fica no mesmo domínio que já
confiamos. Alternativa descartada: exigir que o jogador instale o Java.

## Desenho

### 1. Pasta de dados (`paths`)

`data_dir()`: `PHALANX_DATA_DIR` se existir; senão `dirs::data_dir()/Phalanx`
(Linux `~/.local/share/Phalanx`, Windows `%APPDATA%\Phalanx`, macOS `~/Library/Application Support/Phalanx`).

```
Phalanx/
  config.json          (configurações da interface — já existe)
  library.json         (lista de modpacks — novo)
  libraries/ assets/ versions/ natives/     (compartilhados)
  runtime/<componente>/                     (Java da Mojang, compartilhado)
  instances/<slug>/    (mods, saves, logs; + instance.json com mc, loader, versão do pack)
  cache/               (.mrpack, ícones, respostas do Modrinth)
```

Substitui todo uso de `current_dir()/run`. Os dados antigos em `./run` **não são migrados
automaticamente** (decisão minha, ver abaixo).

### 2. Java automático (`java_runtime`)

- Entrada: `javaVersion.component` do JSON do Minecraft; saída: caminho do executável.
- Plataforma → chave da Mojang. Plataforma sem runtime (ex.: Linux arm64): cai no Java do sistema
  ou no caminho configurado, com mensagem clara se não houver.
- Baixa o manifesto, cria diretórios, baixa cada arquivo (`raw`, verificando sha1) com o mesmo
  downloader paralelo de hoje, cria links (Unix), marca `executable`. Instala em
  `runtime/<componente>.part` e renomeia ao final (instalação atômica); um marcador `.complete`
  com a versão evita rebaixar.
- Ordem de escolha do Java: **caminho configurado pelo jogador** > runtime da Mojang > Java do sistema.
- O executável é `bin/java` (Linux/macOS) ou `bin/java.exe` (Windows). A URL do catálogo é uma
  constante no código (a mesma que o launcher oficial usa); se ela ou o manifesto falharem, o erro
  diz o que aconteceu e que o jogador pode apontar um Java em Ajustes.
- Hosts permitidos: `launchermeta.mojang.com`, `piston-meta.mojang.com`, `piston-data.mojang.com`.
- O progresso ganha uma etapa “Baixando o Java”.

### 3. Biblioteca (`library`)

- `library.json`: `{ "version": 1, "entries": [{ slug, added_at, last_played, playtime_secs }] }`.
- O Stardust RP (`stardust-rp-modpack`) é constante no código: sempre primeiro, nunca removível;
  a sua entrada no arquivo só guarda tempo jogado e última jogada.
- Adicionar: aceita `https://modrinth.com/modpack/<slug>`, `…/project/<slug>` ou o slug puro.
  Extrai só o slug (nunca busca uma URL arbitrária), consulta `GET /v2/project/<slug>`, exige
  `project_type = modpack`, loader Fabric e ao menos uma versão com Minecraft suportado.
  O slug canônico vem da resposta da API (evita duplicata).
- `mc_supported("1.19.4") = true`; `1.18.2`, `1.16.5`, `1.12.2` = false; versões novas `26.x` = true.
- Instalar um pack escolhe a **versão mais nova do pack** que seja Fabric, release e com Minecraft
  suportado. O resultado vai para `instances/<slug>/instance.json`.
- Remover: pede confirmação, apaga `instances/<slug>/` e a entrada. Nunca o padrão.
- **Jogar offline:** se `instances/<slug>/instance.json` existe e os arquivos conferem, jogar não
  consulta o Modrinth nem a Mojang (hoje o launcher sempre consulta). Sem internet, a biblioteca
  (com os dados em cache) e o Jogar de packs já instalados continuam funcionando.
- Tempo jogado: o jogo roda numa thread; ao fechar, soma a duração. Se o launcher fechar antes,
  aquela sessão não conta (aceito).
- `library.json` ilegível ou com versão desconhecida: usa lista vazia (só o Stardust) e mantém
  uma cópia `.bak`; nunca derruba o launcher.

### 4. Interface

- **Barra lateral:** Jogar (biblioteca), **Descobrir** (bússola), Ajustes.
- **Biblioteca:** cartão do Stardust RP no topo (como hoje, com JOGAR); abaixo, “Meus modpacks”
  com botão **Adicionar**, e uma grade de cartas (ícone, título, “Fabric 1.21.4”), como no print.
  Passar o mouse: ícone de jogar sobre o ícone do pack (clicar nele **joga**). Clicar no resto da
  carta: abre os detalhes. Adicionar abre um painel com o campo “Link ou slug do Modrinth”,
  validação e mensagem de erro em português.
- **Detalhes:** cabeçalho (ícone, título, “Fabric 1.21.4 · 33 h · jogado há 22 h”, **Jogar**,
  menu com Abrir pasta / Remover / Reinstalar), barra de abas de vidro. Etapa 2 entrega a aba
  **Conteúdo**: “N mods”, versão do pack, e a lista de mods do `modrinth.index.json` resolvida
  por `POST /v2/version_files` (hash sha1 → versão/projeto) e `GET /v2/projects?ids=` (título e
  ícone), com cache. Cada linha: ícone, título, versão, nome do arquivo.
- **Descobrir:** campo de busca (espera 300 ms ao digitar), ordenação (Relevância, Downloads,
  Seguidores, Mais novos, Atualizados), resultados em cartas (ícone, título, autor, descrição,
  downloads) com **Instalar** / “Na biblioteca”. `GET /v2/search` com facetas
  `project_type:modpack`, `categories:fabric` e `versions:` com todas as releases ≥ 1.19 (lista
  tirada do manifesto de versões da Mojang, em cache). “Carregar mais” por `offset`.
- **Ícones:** carregados em segundo plano, com cache em disco e placeholder; nada decodifica na
  thread da interface.
- Uma tarefa de rede/instalação por vez; botões Jogar/Instalar ficam desabilitados durante ela.

### 5. Etapas e como verificar

| Etapa | Entrega | Verificação |
|---|---|---|
| 1 | `paths` + Java automático | testes unitários (chave de plataforma, caminho seguro, instalação atômica, escolha de Java); baixar o Java 21 e abrir o jogo sem Java no sistema; instalar um pack 1.20.1 e confirmar Java 17 |
| 2 | Biblioteca, adicionar por link, cartas, detalhes (cabeçalho + Conteúdo) | testes de parse do link, `mc_supported`, adicionar/remover, tempo jogado, `library.json` corrompido; prints dos estados (hover, vazio, erro) |
| 3 | Descobrir | testes de montagem da busca/facetas; prints com resultados reais |
| 4 | Abas extras (Logs, Arquivos, Mundos) | a definir quando chegar lá |

## Deixado para quem for construir

Formato exato dos JSON, layout da grade e do painel Adicionar, tempo de espera da busca, textos
de erro, política de limpeza do cache, e o desenho do menu do cabeçalho.

## Decisões minhas (para você conferir)

1. Pasta do aplicativo chama-se **`Phalanx`**.
2. **Sem migração automática** de `./run` (não mexo nos seus 640 MB sem você pedir). Para levar
   os dados: copiar o conteúdo de `run/` para a nova pasta.
3. Clicar no **ícone de jogar** da carta joga; clicar **no resto** abre os detalhes (como o app do Modrinth).
4. “Suportado” = Fabric + Minecraft ≥ 1.19 (inclui os `26.x`).
5. O Stardust RP é instalado do mesmo jeito dos outros (versão Fabric suportada mais nova).
6. Uma tarefa por vez.
7. Dependências novas: `dirs` (pasta de dados) e, se preciso, nada além.
8. Jogar um pack já instalado **não usa a rede** (instance.json); isso muda o comportamento de hoje.
9. O campo `mc` do config deixa de mandar na interface: o Minecraft de cada pack vem do
   `instance.json` (o modo terminal continua aceitando `--mc`).
