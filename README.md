# Phalanx

Launcher de Minecraft do servidor **Stardust RP**, escrito em Rust com [egui](https://github.com/emilk/egui).

> Protótipo: por enquanto só roda em **Linux x86_64** e só com **login offline**.

## O que ele faz

- Instala o modpack do Modrinth, o Minecraft e o Fabric, e abre o jogo.
- Baixa o Java da Mojang quando precisa (ou usa o que você apontar em Ajustes).
- Permite escolher entre Stardust RP e Fabulously Optimized na tela inicial.
- Desenha a interface com Vulkan e cai para OpenGL se não der.

## Como rodar

Precisa do [Rust](https://rustup.rs) estável e recente.

```bash
cargo run --release
```

Modo terminal, sem janela:

```bash
cargo run --release -- stardust-rp-modpack SeuNick
```

O formato é `<slug> [nick] [--mc <versão>] [--dry]`.

## Onde ficam os arquivos

Em `~/.local/share/Phalanx`. Para usar outra pasta, defina `PHALANX_DATA_DIR`.

## Desenvolvimento

```bash
cargo test
```

## Licença

[MIT](LICENSE). A fonte Adwaita Sans tem [licença própria](assets/AdwaitaSans-LICENSE.txt).

O Phalanx não é um produto oficial do Minecraft e não tem vínculo com a Mojang nem com a Microsoft.
