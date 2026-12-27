# Binary package: wraps the programs CI already built, so nothing is compiled here.
# Built by packaging/linux/build-rpm.sh, which passes the values below with --define.
%global debug_package %{nil}
# The programs are already stripped, and rpm must not touch them (or add build-id links).
%global __os_install_post %{nil}
%global _build_id_links none
# gzip payload: readable by every rpm-based distribution, old and new.
%global _binary_payload w9.gzdio

Name:           passvault
Version:        %{pv_version}
Release:        %{pv_release}
Summary:        Offline password manager
License:        GPL-3.0-only
URL:            https://github.com/santbohara/PassVault
Recommends:     libxkbcommon
Recommends:     libxkbcommon-x11
Recommends:     libwayland-client
Recommends:     fontconfig
Recommends:     mesa-libGL

%description
PassVault keeps your passwords in one encrypted file on your computer.
It never connects to the internet: no accounts, no sync, no telemetry.
This package installs the desktop app (passvault) and the command line
tool (pvault).

%prep

%build

%install
install -Dm755 %{pv_stage}/passvault %{buildroot}%{_bindir}/passvault
install -Dm755 %{pv_stage}/pvault %{buildroot}%{_bindir}/pvault
install -Dm644 %{pv_stage}/passvault.desktop %{buildroot}%{_datadir}/applications/passvault.desktop
for icon in %{pv_stage}/icons/hicolor/*/apps/passvault.*; do
  install -Dm644 "$icon" "%{buildroot}%{_datadir}/icons/${icon#%{pv_stage}/icons/}"
done
install -Dm644 %{pv_stage}/README.md %{buildroot}%{_docdir}/passvault/README.md
install -Dm644 %{pv_stage}/LICENSE %{buildroot}%{_licensedir}/passvault/LICENSE

%files
%{_bindir}/passvault
%{_bindir}/pvault
%{_datadir}/applications/passvault.desktop
%{_datadir}/icons/hicolor/*/apps/passvault.*
%doc %{_docdir}/passvault/README.md
%license %{_licensedir}/passvault/LICENSE

%changelog
