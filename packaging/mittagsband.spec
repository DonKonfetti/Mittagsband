# scripts/package.py stages the finished programs and passes staged and package_version.
# rpmbuild derives the required libraries from the programs.
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none
%global _binary_payload w19.zstdio

Name:           mittagsband
Version:        %{package_version}
Release:        1
Summary:        Lokale Kursplanung für Schulen
License:        MIT
URL:            https://github.com/DonKonfetti/Mittagsband
Requires:       gtk3
Requires:       webkit2gtk4.1
Recommends:     (xdg-desktop-portal or zenity)

%description
Mittagsband verteilt Schüler auf Kurse und berücksichtigt Wünsche, Plätze,
Teilnahmebedingungen und frühere Verteilungen. Das Paket enthält die
Desktop-Oberfläche, die CLI und den MCP-Server für KI-Agenten.

%install
cp -a %{staged}/. %{buildroot}/

%files
%defattr(-,root,root)
/usr/bin/mittagsband
/usr/bin/mittagsband-desktop
/usr/bin/mittagsband-mcp
/usr/share/applications/mittagsband-desktop.desktop
/usr/share/icons/hicolor/256x256/apps/mittagsband-desktop.png
%dir /usr/share/licenses/mittagsband
%license /usr/share/licenses/mittagsband/LICENSE
%license /usr/share/licenses/mittagsband/rust-THIRD_PARTY_NOTICES.txt
