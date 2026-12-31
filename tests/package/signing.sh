#!/usr/bin/env bash
# Build tiny packages and exercise the release scripts without a production key.
set -euo pipefail
version=${1:-2.1.0}
audience=${2:-insiders}
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
export GNUPGHOME="$work/keys" FLATPAK_USER_DIR="$work/client"
trap 'gpgconf --kill gpg-agent; rm -rf "$work"' EXIT
cd "$work"
mkdir -m 700 "$GNUPGHOME"
gpg --batch --passphrase '' --quick-gen-key "Replay Control Test" rsa2048 cert 1d
fingerprint=$(gpg --with-colons -K | awk -F: '/^fpr:/ {print $10;exit}')
gpg --batch --passphrase '' --quick-add-key "$fingerprint" rsa2048 sign 1d
export PACKAGE_SIGNING_FINGERPRINT="$fingerprint"
mkdir -p packaging deb/usr/share/replay-control
gpg --armor --export "$fingerprint" > packaging/replay-control.asc
"$root/scripts/package-keyring.sh" deb
cmp deb/usr/share/replay-control/replay-control.gpg <(gpg --export "$fingerprint")
mkdir -p assets deb/DEBIAN
cp "$root/install.sh" assets/
printf '## [%s]\n\nTest notes\n' "$version" > CHANGELOG.md
for arch in arm64 amd64; do
    cat > deb/DEBIAN/control <<EOF
Package: replay-control
Version: ${version/-/\~}
Architecture: $arch
Maintainer: Test <test@example.org>
Description: Local signing fixture
EOF
    dpkg-deb --build deb "assets/replay-control_${version}_$arch.deb"
done
cat > test.spec <<EOF
Name: replay-control
Version: ${version/-/\~}
Release: 1
License: MIT
Summary: Signing fixture
%description
Local test
%install
mkdir -p %{buildroot}/usr/share/replay-control
touch %{buildroot}/usr/share/replay-control/test
%files
/usr/share/replay-control/test
EOF
rpmbuild -bb --quiet --define "_topdir $work" test.spec
cp RPMS/x86_64/*.rpm assets/replay-control-${version}-1.x86_64.rpm
app=io.github.lapastillaroja.ReplayControl
mkdir -p build/files/bin
printf '[Application]\nname=%s\nruntime=org.freedesktop.Platform/x86_64/25.08\n' "$app" > build/metadata
printf '#!/bin/sh\nexit 0\n' > build/files/bin/test
chmod +x build/files/bin/test
flatpak build-finish --command=test build
flatpak build-export unsigned build
flatpak build-bundle unsigned assets/replay-control-${version}-x86_64.flatpak "$app"
sign() { python3 "$root/scripts/sign_packages.py" "v$version" assets repository --audience "$audience"; }
verify() { python3 "$root/scripts/publish_packages.py" "v$version" repository; }
reject() {
    if "$@" > test-error.log 2>&1; then
        echo "Unexpected success: $*" >&2
        exit 1
    fi
}
export PACKAGE_SIGNING_SUBKEY
PACKAGE_SIGNING_SUBKEY=$(gpg --batch --export-secret-keys | base64 -w0)
reject sign
grep -q 'only a signing subkey' test-error.log
PACKAGE_SIGNING_SUBKEY=$(gpg --batch --export-secret-subkeys | base64 -w0)
reject python3 "$root/scripts/sign_packages.py" --check-key assets/install.sh
grep -q 'does not match' test-error.log
python3 "$root/scripts/sign_packages.py" --check-key packaging/replay-control.asc
sign
unset PACKAGE_SIGNING_SUBKEY
verify
reject python3 "$root/scripts/publish_packages.py" v2.9.9-beta.1 repository
if [[ "$version" == *-* ]]; then
    test ! -e assets/promotion.tar
    reject python3 "$root/scripts/publish_packages.py" "v$version" assets --promote
    test ! -d repository/flatpak
    exit 0
fi
if [[ "$audience" == public ]]; then
    grep -qx 'Suites: public' repository/replay-control-public.sources
    reject python3 "$root/scripts/publish_packages.py" "v$version" assets --promote
    exit 0
fi
python3 "$root/scripts/publish_packages.py" "v$version" assets --promote
tar -xf assets/promotion.tar
diff -r public/flatpak/public repository/flatpak/insiders
grep -qx 'Suites: public insiders' repository/replay-control-insiders.sources
test "$(grep -cx 'enabled=1' repository/replay-control-insiders.repo)" = 2
sed -e "s|https://packages.replaycontrol.com|file://$work/repository|" \
    -e "s|/etc/apt/keyrings|$work/assets|" repository/replay-control-insiders.sources > test.sources
chmod 711 "$work"
mkdir -p lists/partial
apt-get -o Dir::State::lists="$work/lists" -o Dir::Etc::sourcelist="$work/test.sources" -o Dir::Etc::sourceparts=- \
    -o APT::Get::List-Cleanup=false --error-on=any update
for channel in public insiders; do
    index="repository/rpm/$channel/x86_64/repodata/repomd.xml"
    gpg --verify "$index.asc" "$index"
done
if command -v dnf >/dev/null; then
    mkdir repos
    sed -e "s|https://packages.replaycontrol.com|file://$work/repository|" \
        -e "s|/etc/pki/rpm-gpg|$work/assets|" repository/replay-control-insiders.repo > repos/replay-control.repo
    dnf --releasever=42 --setopt=reposdir="$work/repos" --setopt=cachedir="$work/cache" \
        --setopt=persistdir="$work/persist" -y list --available replay-control
fi
flatpak --user remote-add --gpg-import=assets/replay-control.asc local-test "file://$work/repository/flatpak/insiders"
flatpak --user install --noninteractive --no-deps --no-deploy local-test "$app"
PACKAGE_SIGNING_FINGERPRINT=0000000000000000000000000000000000000000 reject verify
grep -q 'signer does not match' test-error.log
echo altered >> repository/apt/dists/insiders/InRelease
reject verify
grep -q 'InRelease: FAILED' test-error.log
echo altered >> assets/checksums.sha256
reject verify
grep -q 'BAD signature' test-error.log
