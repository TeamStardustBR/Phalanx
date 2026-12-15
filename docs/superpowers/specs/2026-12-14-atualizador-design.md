# Atualizador e versão vinda da tag

- A versão do app é a da tag usada no workflow (`PHALANX_VERSION` na compilação). Compilado fora do workflow, vale a do `Cargo.toml` e o app não se atualiza.
- Ao abrir, procura no GitHub a release mais nova; pré-releases só com "Receber pré-releases" ligado em Ajustes (padrão: ligado para quem instalou uma pré-release, gravado na primeira abertura).
- Instala sozinho e reinicia; nunca com o jogo aberto ou instalando um modpack.
- No Windows roda o instalador novo em modo silencioso; no macOS troca o próprio app. `.deb`, `.rpm` e pacman pedem a senha do sistema (`pkexec`). Flatpak só baixa e mostra o comando: o isolamento não é aberto.
- Só baixa de `github.com/TeamStardustBR/Phalanx` e confere o SHA-256 do `SHA256SUMS` da release.

Descartado: dar ao Flatpak permissão para rodar comandos no sistema; avisar sem instalar no Linux.
