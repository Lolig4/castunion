# cargo builds the program stripped; there is no debug info to split off
%global debug_package %{nil}
%global source_date_epoch_from_changelog 0
%global _binary_payload w9T.zstdio
# The version comes from Cargo.toml: cargo xtask package passes it as -D "ver X.Y.Z"
%{!?ver: %global ver 0}

Name:           castunion
Version:        %{ver}
Release:        1%{?dist}
Summary:        Native universal Cast/AirPlay receiver
# AirPlay mirroring (castunion-playfair) is GPL-3.0; the default build includes it.
License:        GPL-3.0-only AND MIT
URL:            https://github.com/Lolig4/castunion
Source0:        %{url}/releases/download/v%{version}/%{name}-%{version}.tar.gz
ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo >= 1.91
BuildRequires:  rust >= 1.91
BuildRequires:  gcc-c++
BuildRequires:  cmake
BuildRequires:  clang
BuildRequires:  git-core

%description
castunion is a native universal Cast/AirPlay receiver written in Rust: it
impersonates a Chromecast (CastV2 device-auth, mDNS, the eureka endpoint),
serves an embedded player bridge, and spins up a dedicated receiver per player.

%prep
%autosetup

%build
# everything is built by the install step

%install
# Fedora's flags mean one thread per crate and full debug info, which nobody would see
unset RUSTFLAGS
cargo xtask install --destdir %{buildroot}

%check
%{buildroot}/usr/bin/castunion --version

%files
%license LICENSE
%doc /usr/share/doc/castunion
/usr/bin/castunion
