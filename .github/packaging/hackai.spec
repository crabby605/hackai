Name:           hackai
Version:        %{_version}
Release:        1%{?dist}
Summary:        Local-first AI coding activity tracker
License:        AGPL-3.0-or-later
URL:            https://github.com/crabby605/hackai
BuildArch:      %{_arch}

%description
HackAI locally derives coding activity from supported AI harnesses and can
sync it to a user account when enabled.

%prep

%build

%install
install -D -m 0755 "%{hackai_source}" "%{buildroot}%{_bindir}/hackai"
install -D -m 0644 "%{hackai_license_file}" "%{buildroot}%{_licensedir}/hackai/LICENSE"
install -D -m 0644 "%{hackai_readme_file}" "%{buildroot}%{_docdir}/hackai/README.md"

%files
%{_bindir}/hackai
%license %{_licensedir}/hackai/LICENSE
%doc %{_docdir}/hackai/README.md

%changelog
* Mon Dec 07 2026 HackAI Contributors <hackai@users.noreply.github.com> - %{_version}-1
- Package the HackAI CLI binary.
