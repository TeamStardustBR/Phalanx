# Vidro refeito segundo as regras da Apple

**Intenção:** o Liquid Glass anterior ficou feio (vidro sobre vidro, vidro demais, camadas leitosas, fundo sem cor).

**Desenho (aprovado):** vidro só na barra do JOGAR, na engrenagem, nas abas e no botão do slider/interruptor ao toque; demais controles são preenchimento simples; receita enxuta (desfoque, clareamento, uma borda, refração na beirada). O fundo é o céu estrelado (o ícone ampliado como fundo foi testado e rejeitado).

**Abordagens:** (1) reescrever `glass.rs` com o desenho do egui — escolhida; (2) shader próprio, mais fiel, mas exigiria uma versão para wgpu e outra para glow.
