> **Vorabversion zum Testen – nicht für echte Schülerdaten verwenden.** Die Abnahme der Desktop-Oberfläche steht noch aus.

Jedes Paket enthält die Desktop-Oberfläche, die CLI und den MCP-Server für KI-Agenten.

| System | Paket | Erweiterung für Claude Desktop |
| --- | --- | --- |
| Windows/x64 | `…-windows-x64.zip` | `…-windows-x64.mcpb` |
| macOS/ARM64 | `…-macos-arm64.zip` | `…-macos-arm64.mcpb` |
| Fedora/x64 | `…-linux-x64.rpm` | `…-linux-x64.mcpb` |
| Debian, Ubuntu/x64 | `…-linux-x64.deb` | `…-linux-x64.mcpb` |

Die Programme sind nicht mit einem Zertifikat von Microsoft oder Apple signiert; Windows und macOS warnen deshalb beim ersten Start. Was dann zu tun ist, zeigt die [Installationsanleitung](https://github.com/DonKonfetti/Mittagsband/blob/main/docs/Installation.md). `SHA256SUMS` enthält die Prüfsummen aller Dateien. Die Dateien `….cdx.json` zählen für jedes System maschinenlesbar auf, was in den Programmen steckt ([SBOM](https://github.com/DonKonfetti/Mittagsband/blob/main/docs/Entwicklung.md#stückliste-sbom)); für die Installation werden sie nicht gebraucht. Dass die Dateien aus diesem Repository stammen, lässt sich mit der [GitHub CLI prüfen](https://github.com/DonKonfetti/Mittagsband/blob/main/docs/Installation.md#herkunft-prüfen).
