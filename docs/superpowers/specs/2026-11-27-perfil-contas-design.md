# Perfil e contas do jogador

Data: 2026-11-27 · Estado: **aprovado pelo dono** ("adicione o que dê e depois eu coloco registro").

## Intenção
Menu de perfil para o jogador gerenciar contas (offline agora; Microsoft quando o dono registrar o app no
Azure), com a engrenagem de Ajustes e o perfil no canto inferior esquerdo da barra lateral.

## Objetivos
1. Barra lateral: Jogar e Descobrir no topo; embaixo, **Perfil** (círculo com a inicial da conta ativa) e,
   logo abaixo, **Ajustes** com ícone de **engrenagem**.
2. Tela **Perfil**: lista de contas (inicial colorida, nome, etiqueta "Offline"), **Usar** / "Em uso" /
   **Remover…** (confirmação); a última conta não pode ser removida. **Adicionar conta offline**: campo de
   nick (3–16 letras, números ou `_`; repetido recusado). **Entrar com Microsoft** desligado, com a nota
   "Precisa do registro do aplicativo na Microsoft; ainda não disponível".
3. Contas em `accounts.json` (pasta de dados, gravação atômica); no primeiro uso o `nick` atual vira a
   primeira conta. A conta ativa define o nick usado ao jogar (UUID offline continua `offline_uuid(nome)`).
4. O campo "Jogando como" sai do painel da direita; fica o nome da conta ativa (clique abre o Perfil).

## Não objetivos
Login Microsoft/Xbox/Minecraft, tokens, skins, chaveiro do sistema (entram quando houver o ID do app).

## Anti-objetivos
Perder o nick/UUID atual (mundos do servidor offline); apagar a última conta; `accounts.json` corrompido
derrubar o launcher.

## Decisões minhas
- Tipo de conta já é um campo (`kind`), só `offline` existe hoje, para a Microsoft entrar depois sem migração.
- Trocar de conta durante o jogo/instalação é bloqueado (o nick é lido ao iniciar).
