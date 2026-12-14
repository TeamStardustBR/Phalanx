# Etapa 4 — Abas do modpack (Arquivos, Mundos, Logs) e mods individuais

Data: 2026-11-27 · Estado: **aguardando aprovação do desenho** (o dono aprovou fazer a etapa 4; o desenho
abaixo traz as decisões tomadas) · Complementa `2026-11-26-modpack-library-design.md` e `2026-11-27-descobrir-design.md`.

## Intenção e porquê
A tela de detalhes de cada modpack tem só a aba Conteúdo. O app do Modrinth que o dono usa de referência
tem também **Arquivos**, **Mundos** e **Logs**, e o dono pediu que a busca de **mods individuais** exista
**só dentro do menu do modpack** (nunca no Descobrir global, que lista só modpacks). Já feito nesta etapa:
botão "Procurar no Descobrir" no painel Adicionar da tela Jogar (commit `9c78949`).

## Objetivos
1. Abas na tela de detalhes: **Conteúdo · Arquivos · Mundos · Logs** (o componente `glass::tabs` já existe).
2. **Logs:** mostra o fim (últimas 500 linhas) de `<instância>/logs/latest.log` (o Minecraft já grava isso
   por instância, então é por modpack de graça), fonte monoespaçada, rolagem, botões **Atualizar**,
   **Copiar tudo** e **Abrir pasta**; atualiza sozinho a cada 2 s enquanto esse pack está jogando.
   Sem arquivo: "Este modpack ainda não foi jogado."
3. **Mundos:** lista `<instância>/saves/*` (pasta = mundo): nome (nome da pasta), última modificação
   ("há 3 dias") e tamanho, calculado em segundo plano; **Abrir pasta** e **Apagar…** (confirmação em
   português dizendo que não dá para desfazer; só apaga pastas dentro de `saves/`, nunca segue link
   simbólico, bloqueado enquanto o jogo roda).
4. **Arquivos:** lista as entradas do primeiro nível da instância (pastas como `mods`, `config`,
   `resourcepacks`, `shaderpacks`, `saves`, `logs` e arquivos soltos) com contagem/tamanho e **Abrir**
   (abre a pasta ou o arquivo no sistema). Somente leitura.
5. **Mods individuais** (dentro da aba Conteúdo, botão **Adicionar mods**): busca no Modrinth
   (`project_type:mod`, `categories:fabric`, `versions:<Minecraft do pack>`, mesma barra de busca/ordem/
   paginação do Descobrir) e **Instalar** baixa o `.jar` para `mods/` — escolhe a versão compatível com o
   Minecraft e o Fabric do pack, confere o sha1, **baixa as dependências obrigatórias** (profundidade
   máxima 3; ignora as já presentes) e registra tudo em `<instância>/extra-mods.json`
   (slug, título, versão, arquivo, hash) para a lista mostrar **"adicionado por você"** com botão
   **Remover** (apaga só o que está nesse registro).

## Não objetivos
Editar/ativar/desativar mods do pack, mundos (backup, renomear, ler `level.dat`), editor de arquivos,
atualização automática dos mods extras, mods que não sejam Fabric, resource packs/shaders/dados pela busca.

## Anti-objetivos (seria fracasso)
Corromper o Stardust RP; apagar mundo sem confirmação ou fora de `saves/`; seguir link simbólico;
nome de arquivo vindo da API virar caminho fora de `mods/`; jar sem hash conferido; travar a interface
(leitura de log grande, tamanho de pasta, download).

## Decisões minhas (o dono corrige se quiser)
- **Stardust RP não aceita mods extras** (botão "Adicionar mods" some, com a nota "Este modpack é do
  servidor e não aceita mods extras"): um mod fora do pack pode impedir a entrada no servidor ou duplicar
  um mod do pack e quebrar o Fabric. Os outros modpacks aceitam.
- Mundo = pasta de `saves/`; nome vem da pasta (ler o nome real no `level.dat` fica para depois).
- Logs: só `latest.log`; o `game.log` único do launcher continua existindo para erros de inicialização.
- Download de mod usa a fila global (um download por vez, como Instalar), sem progresso por arquivo.

## Abordagens
A. **Quatro entregas independentes em sequência** (escolhida): abas + Logs → Mundos → Arquivos → Mods.
   Cada uma funciona sozinha e dá para parar depois de qualquer uma.
B. Tudo numa tela só sem abas (descartada: foge do app de referência).
C. Mods individuais via instalar `.mrpack`/perfil (descartada: o jar direto é o caminho mais curto).

## Deixado para quem for construir
Tamanhos e espaçamentos, formato de bytes ("1,2 MB"), limite de leitura do log (ler só o final do
arquivo, nunca inteiro), detalhes do JSON `extra-mods.json`, textos de erro, escolha entre versões
quando o mod tem várias compatíveis (a mais nova do tipo release; senão beta; senão alpha).

## Verificação
Testes: leitura do final do log (arquivo grande/curto/ausente/UTF-8 inválido), listagem e remoção
segura de mundos (link simbólico, nome com `..`), tamanho de pasta, escolha de versão compatível,
dependências (profundidade, ciclo, já instalada), sha1, nome de arquivo seguro, registro `extra-mods.json`.
Prints de cada aba com dados reais (instância do `run/`), estado vazio, e instalação real de um mod
pequeno num pack de teste (não no Stardust).
