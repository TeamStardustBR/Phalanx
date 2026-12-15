# Phalanx

Launcher de Minecraft do servidor **Stardust RP**, escrito em Rust com [egui](https://github.com/emilk/egui).

> Protótipo: só com **login offline**. No Windows e no macOS o jogo ainda não foi testado.

## O que ele faz

- Instala o modpack do Modrinth, o Minecraft e o Fabric, e abre o jogo.
- Baixa o Java da Mojang quando precisa (ou usa o que você apontar em Ajustes).
- Permite escolher entre Stardust RP e Fabulously Optimized na tela inicial.
- Desenha a interface com Vulkan e cai para OpenGL se não der.

## Instalar

Baixe o arquivo do seu sistema em [Releases](https://github.com/TeamStardustBR/Phalanx/releases):

- **Linux x86_64** (glibc 2.35 ou mais nova), um destes:
  - Flatpak: `flatpak install --user <arquivo>.flatpak`
  - Debian/Ubuntu: `sudo apt install ./<arquivo>.deb`
  - Fedora: `sudo dnf install ./<arquivo>.rpm`
  - Arch: `sudo pacman -U <arquivo>.pkg.tar.zst`
- **Windows x86_64:** rode o instalador `-setup.exe` (não pede administrador). Ele não é assinado: se o SmartScreen avisar, clique em "Mais informações" → "Executar assim mesmo".
- **macOS (Apple Silicon):** `.zip` com o `Phalanx.app`. O app não é assinado pela Apple: se o macOS bloquear, libere em Ajustes do Sistema → Privacidade e Segurança.

O launcher procura atualizações ao abrir e instala sozinho (nos pacotes Linux, o sistema pede a senha; no Flatpak, ele baixa e mostra o comando). A opção de receber pré-releases (Ajustes → Sistema) já vem ligada para quem instalou uma pré-release e desligada para quem instalou uma release.

## Como rodar do código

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

- Linux: `~/.local/share/Phalanx` (no Flatpak, `~/.var/app/io.github.TeamStardustBR.Phalanx/data/Phalanx`)
- Windows: `%APPDATA%\Phalanx`
- macOS: `~/Library/Application Support/Phalanx`

Para usar outra pasta, defina `PHALANX_DATA_DIR`.

## Desenvolvimento

```bash
cargo test
```

## Licença

[MIT](LICENSE). A fonte Adwaita Sans tem [licença própria](assets/AdwaitaSans-LICENSE.txt).

O Phalanx não é um produto oficial do Minecraft e não tem vínculo com a Mojang nem com a Microsoft.
