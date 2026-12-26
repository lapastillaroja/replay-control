#!/usr/bin/env bash
# Build tiny packages and exercise the release scripts without a production key.
set -euo pipefail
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
mkdir -p assets deb/DEBIAN
touch assets/install.sh
for arch in arm64 amd64; do
    cat > deb/DEBIAN/control <<EOF
Package: replay-control
Version: 2.1.0~beta.2
Architecture: $arch
Maintainer: Test <test@example.org>
Description: Local signing fixture
EOF
    dpkg-deb --build deb "assets/replay-control_2.1.0-beta.2_$arch.deb"
done
cat > test.spec <<'EOF'
Name: replay-control
Version: 2.1.0~beta.2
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
cp RPMS/x86_64/*.rpm assets/replay-control-2.1.0-beta.2-1.x86_64.rpm
app=io.github.lapastillaroja.ReplayControl
mkdir -p build/files/bin
printf '[Application]\nname=%s\nruntime=org.freedesktop.Platform/x86_64/25.08\n' "$app" > build/metadata
printf '#!/bin/sh\nexit 0\n' > build/files/bin/test
chmod +x build/files/bin/test
flatpak build-finish --command=test build
flatpak build-export unsigned build
flatpak build-bundle unsigned assets/replay-control-2.1.0-beta.2-x86_64.flatpak "$app"
sign() { python3 "$root/scripts/sign-packages.py" v2.1.0-beta.2 assets repository; }
verify() { python3 "$root/scripts/publish_packages.py" v2.1.0-beta.2 repository; }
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
sign
unset PACKAGE_SIGNING_SUBKEY
verify
flatpak --user remote-add --gpg-import=assets/replay-control.asc local-test "file://$work/repository/flatpak/beta"
flatpak --user install --noninteractive --no-deps --no-deploy local-test "$app"
PACKAGE_SIGNING_FINGERPRINT=0000000000000000000000000000000000000000 reject verify
grep -q 'signer does not match' test-error.log
echo altered >> repository/apt/dists/beta/InRelease
reject verify
grep -q 'InRelease: FAILED' test-error.log
echo altered >> assets/checksums.sha256
reject verify
grep -q 'BAD signature' test-error.log
