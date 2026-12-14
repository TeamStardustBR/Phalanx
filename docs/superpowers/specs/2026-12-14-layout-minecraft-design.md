# Layout no estilo do launcher do Minecraft

**Intenção:** o launcher passa a ser de um modpack só (Stardust RP), com o arranjo do Minecraft Launcher, mantendo o Liquid Glass.

**Desenho (aprovado):** barra lateral larga (conta no topo, Stardust RP, Ajustes embaixo); título, banner e barra inferior com versão, JOGAR e nick. Sem painel direito e sem abas no topo do centro. Cor do JOGAR: a de destaque do usuário.

**Multimodpack:** desligado por `MULTIMODPACK = false` em `main.rs`. O código fica; `library.json` e as instâncias não são tocados.

**Fora do escopo:** abas de mods/mundos/logs do Stardust, notícias, arte de banner (não há imagem ainda).

**Abordagem:** remodelar as telas atuais em egui. Trocar de biblioteca de interface obrigaria a refazer o vidro.
