# Etapa 3 — Descobrir (busca de modpacks no Modrinth)

Data: 2026-11-27 · Estado: **aprovado pelo dono** (com o print do app do Modrinth como referência visual) ·
Complementa `2026-11-26-modpack-library-design.md` (seção "Descobrir").

## Intenção e porquê
O dono quer achar e instalar modpacks Fabric sem sair do launcher, como na aba "Descobrir" do app do
Modrinth. Sem isso, só dá para adicionar quem já sabe o link/slug.

## Objetivos
- Item **Descobrir** (bússola) na barra lateral, entre Jogar e Ajustes.
- Tela no estilo do print do app do Modrinth, na aparência Liquid Glass do launcher:
  - campo de busca (espera 300 ms ao digitar);
  - **Ordenar por** (Relevância, Downloads, Seguidores, Mais novos, Atualizados) e **Ver** (10/20/50 por página);
  - paginação por números (‹ 1 2 … N ›), como no print;
  - cartas de resultado: ícone, título + "por autor", descrição (2 linhas), chips (ambiente: Cliente /
    Cliente e servidor; categorias; Fabric), à direita downloads, seguidores, "Há 2 semanas" e o botão
    **Instalar** (vira "Na biblioteca" quando já está; durante o download mostra barra de progresso);
  - painel de filtros à direita (no lugar de "Jogando como/Notícias" só nesta tela): **Ocultar já
    instalado**, **Versão do jogo** (só as suportadas, 1.19+ e 26.x) e **Categoria**.
- **Instalar** = adiciona à biblioteca **e baixa tudo na hora** (mods, Minecraft, Java), como o botão
  Reinstalar sem abrir o jogo; progresso na carta. Falha mostra erro em português na carta.
- Clicar no corpo da carta abre a tela de detalhes se o pack já está na biblioteca; senão, nada
  (a prévia de pacotes não instalados fica fora desta etapa).

## Não objetivos
Abas Mods/Recursos/Dados/Sombreadores/Servidores do print (só modpacks); outros loaders (só Fabric);
prévia de pack não instalado; login/Modrinth+.

## Anti-objetivos (seria fracasso)
Travar a interface durante busca/download; ícones decodificados na thread da UI; instalar por clique
acidental sem feedback; mexer na biblioteca/instâncias existentes ao falhar uma instalação.

## Abordagem (única sensata)
Reaproveitar o que existe: `IconCache`, `add_modpack` (valida e entra na biblioteca), `prepare` com
`launch=false` (o fluxo do Reinstalar), `mc_supported`, `http_client`. Descartado: baixar o manifesto
da Mojang para montar facetas de versão (o filtro `mc_supported` do lado do cliente + a faceta
`versions:` escolhida no filtro já bastam).

## Como (decidido)
- `GET /v2/search?query&facets&index&limit&offset` com facetas `project_type:modpack`,
  `categories:fabric`, e opcionais `versions:<mc>` e `categories:<cat>`. Resultados sem nenhuma
  versão `mc_supported` são descartados. Resposta: hits (slug, title, author, description, categories,
  client_side/server_side, icon_url, downloads, follows, date_modified, versions) e `total_hits`.
- Estado e resultados por thread + canal (como `add_modpack`); busca antiga cancelada/ignorada por
  número de sequência. Sem internet: mensagem clara, lista anterior mantida.
- "Ocultar já instalado" filtra pela biblioteca local.

## Deixado para quem for construir
Textos, tamanhos, cache de resultados, categorias exibidas (lista fixa das conhecidas do Modrinth),
formato de "Há N semanas" (reaproveitar `fmt::ago`).

## Verificação
Testes: montagem da URL/facetas, interpretação dos hits, filtro de versões, paginação, formatação.
Prints com resultados reais (online), estado vazio, erro offline (`unshare -rn`), "Na biblioteca" e
progresso de instalação.
