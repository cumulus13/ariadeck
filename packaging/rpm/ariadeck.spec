%global debug_package %{nil}
Name:           ariadeck
Version:        @VERSION@
Release:        1%{?dist}
Summary:        Web dashboard and terminal client for aria2c
License:        MIT
URL:            https://github.com/cumulus13/ariadeck
Source0:        %{name}-%{version}.tar.gz
Source1:        %{name}-%{version}-vendor.tar.xz
BuildRequires:  cargo, rust >= 1.91, gcc
Requires:       aria2, ca-certificates, shadow-utils

%description
Self-hosted web dashboard and terminal client for aria2c, backed by PostgreSQL.

%prep
%setup -q
tar -xf %{SOURCE1}
mkdir -p .cargo
printf '[source.crates-io]\nreplace-with = "vendored-sources"\n[source.vendored-sources]\ndirectory = "vendor"\n' > .cargo/config.toml

%build
cargo build --release --locked --offline

%install
install -Dm755 target/release/ariadeck %{buildroot}/usr/bin/ariadeck
install -Dm755 target/release/ariadeck-cli %{buildroot}/usr/bin/ariadeck-cli
install -Dm640 packaging/ariadeck.env %{buildroot}/etc/ariadeck/ariadeck.env
install -Dm644 packaging/ariadeck.service %{buildroot}/usr/lib/systemd/system/ariadeck.service

%pre
getent group ariadeck >/dev/null || groupadd -r ariadeck
getent passwd ariadeck >/dev/null || useradd -r -g ariadeck -d /var/lib/ariadeck -s /sbin/nologin ariadeck

%files
%license LICENSE
/usr/bin/ariadeck
/usr/bin/ariadeck-cli
%dir /etc/ariadeck
%config(noreplace) %attr(0640,root,ariadeck) /etc/ariadeck/ariadeck.env
/usr/lib/systemd/system/ariadeck.service

%changelog
* @DATE@ Hadi Cahyadi <cumulus13@gmail.com> - @VERSION@-1
- Release @VERSION@
