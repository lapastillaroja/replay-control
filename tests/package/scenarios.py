"""Reusable package operations, without shell-based assertions."""

import hashlib
import json
import re
import subprocess
import tempfile
from pathlib import Path

from support import ROOT, assert_owned, eventually, package_version


def configure(container, *, storage=None, https_port=8443, mock_updates=False):
    lines = ["REPLAY_PORT=8080", f"REPLAY_HTTPS_PORT={https_port}"]
    lines.append("REPLAY_CONTROL_SKIP_FIRST_RUN_SEED=1")
    if storage:
        lines.append(f"REPLAY_STORAGE_PATH={storage}")
    if mock_updates:
        lines.append("REPLAY_TEST_CATALOG_KEY=/root/mock/test.asc")
        lines.append("REPLAY_PACKAGES_URL=http://127.0.0.1:9000")
    container.write("/etc/default/replay-control", "\n".join(lines) + "\n")


def install_package(container, package, *, update_index=True):
    if package.kind == "rpm":
        container.exec("dnf", "install", "-y", f"/root/{package.path.name}")
    else:
        if update_index:
            container.exec("apt-get", "update", "-qq")
        container.exec(
            "apt-get", "install", "-y", f"/root/{package.path.name}",
            env={"DEBIAN_FRONTEND": "noninteractive"},
        )


def prepare_release(container, package):
    """Stage a disposable signed release and APT index."""
    channel = "beta" if "-beta." in package.app_version else "stable"
    # Redirect only the network origins. Use the real Debian signature verifiers.
    script = (ROOT / "install.sh").read_text()
    script = script.replace("https://packages.replaycontrol.com/apt", "file:/srv/apt")
    script = script.replace("https://packages.replaycontrol.com/keys/replay-control.asc", "file:///srv/key.asc")
    script = script.replace("https://packages.replaycontrol.com/releases/$version", "file:///root")
    script = script.replace("https://packages.replaycontrol.com/updates/releases.json", "file:///root/releases.json")
    script = script.replace("%{http_code}", "200")
    container.copy("scripts/sign_packages.py", "/root/sign_packages.py")
    container.exec("apt-get", "update", "-qq")
    container.copy("tests/package/sign_debian_fixture.py", "/root/sign_debian_fixture.py")
    container.exec("python3", "/root/sign_debian_fixture.py", package.app_version, channel, package.arch)
    pin = hashlib.sha256((ROOT / "packaging/replay-control.asc").read_bytes()).hexdigest()
    assert pin in script
    script = script.replace(pin, container.output("sha256sum", "/srv/key.asc").split()[0])
    container.write("/root/install-new.sh", script)
    return channel


def install_release(container, package, *, on_pi):
    channel = prepare_release(container, package)
    args = ["bash", "/root/install-new.sh"]
    if channel == "beta":
        args += ["--version", "beta"]
    if not on_pi:
        args.append("--package")
    source = "/etc/apt/sources.list.d/replay-control.sources"
    for path in ("/root/checksums.sha256", "/srv/apt/dists/public/InRelease"):
        original = container.read(path) + "\n"
        container.write(path, "bad\n")
        rejected = container.exec(*args, check=False)
        assert rejected.returncode != 0
        assert not container.exists(source)
        assert not container.exists("/usr/bin/replay-control-app")
        container.write(path, original)
    deb = f"/root/{package.path.name}"
    container.exec("mv", deb, deb + ".good")
    container.write(deb, "corrupt package")
    rejected = container.exec(*args, check=False)
    assert rejected.returncode != 0 and "FAILED" in rejected.stdout
    assert not container.exists(source)
    container.exec("mv", deb + ".good", deb)
    container.exec(*args)
    assert f'update_channel = "{channel}"' in container.read("/etc/replay-control/settings.cfg")
    assert "Suites: public" in container.read(source).splitlines()
    assert "BEGIN PGP PUBLIC KEY BLOCK" in container.read(source)
    refresh_signed_source(container)
    if channel == "stable":
        assert "file:/srv/apt" in container.output("apt-cache", "policy", "replay-control")


def refresh_signed_source(container):
    container.exec(
        "apt-get", "update", "--error-on=any", "-qq",
        "-o", "Dir::Etc::sourcelist=/etc/apt/sources.list.d/replay-control.sources",
        "-o", "Dir::Etc::sourceparts=-", "-o", "APT::Get::List-Cleanup=false",
    )


def upgrade_from_signed_source(container, package):
    version = package.app_version + "+test1"
    channel = "beta" if "-beta." in version else "stable"
    make_deb_revision(container, f"/root/{package.path.name}", package.version + "+test1",
                      f"/root/replay-control_{version}_{package.arch}.deb")
    container.exec("rm", "-rf", "/srv/apt", "/root/checksums.sha256.asc")
    container.exec("python3", "/root/sign_debian_fixture.py", version, channel, package.arch)
    refresh_signed_source(container)
    container.exec("apt-get", "install", "--only-upgrade", "-y", "replay-control",
                   env={"DEBIAN_FRONTEND": "noninteractive"})
    assert package_version(container, "deb") == package.version + "+test1"
    assert json.loads(container.wait_http())["version"] == package.app_version


def assert_package_files(container, package):
    assert container.exec("test", "-s", "/usr/share/replay-control/catalog.sqlite", check=False).returncode == 0
    assert container.exec("test", "-d", "/usr/share/replay-control/site/pkg", check=False).returncode == 0
    assert container.exec("test", "-s", "/usr/share/icons/hicolor/192x192/apps/replay-control.png", check=False).returncode == 0
    assert "Exec=/usr/lib/replay-control/open-browser" in container.read("/usr/share/applications/replay-control.desktop")
    assert_owned(
        container, package.kind,
        "/usr/bin/replay-control-app",
        "/usr/share/replay-control/catalog.sqlite",
        "/usr/share/applications/replay-control.desktop",
        "/usr/lib/replay-control/open-browser",
        f"/usr/lib/replay-control/package-update-{package.kind}",
    )
    if package.kind == "deb":
        container.exec("dpkg", "-V", "replay-control")
        assert "replay-" not in container.output("dpkg-query", "-W", "-f=${Depends}", "replay-control").lower()
    else:
        container.exec("rpm", "-V", "replay-control")
        assert "replay-" not in container.output("rpm", "-q", "--requires", "replay-control").lower()


def assert_desktop_launcher(container):
    launcher = "/usr/lib/replay-control/open-browser"
    config = container.read("/etc/default/replay-control")
    try:
        for directory, executable, contents in (
            ("/tmp/launcher-xdg", "xdg-open", '#!/bin/sh\nprintf "%s\\n" "$1" > "$REPLAY_LAUNCH_TEST_OUT"\n'),
            ("/tmp/launcher-gio", "gio", '#!/bin/sh\ntest "$1" = open || exit 1\nprintf "%s\\n" "$2" > "$REPLAY_LAUNCH_TEST_OUT"\n'),
        ):
            container.exec("mkdir", "-p", directory)
            container.write(f"{directory}/{executable}", contents)
            container.exec("chmod", "+x", f"{directory}/{executable}")
        cases = (
            ("REPLAY_PORT=8080\nREPLAY_HTTPS_PORT=8443\n", "/tmp/launcher-xdg", "8443"),
            ('REPLAY_PORT=8080\nREPLAY_HTTPS_PORT="9443"\nREPLAY_STORAGE_PATH=/srv/My Games\n', "/tmp/launcher-xdg", "9443"),
            ("REPLAY_PORT=9080\nREPLAY_HTTPS_PORT=9443\n", "/tmp/launcher-gio", "9443"),
            ("REPLAY_HTTPS_PORT='9553'\n", "/tmp/launcher-xdg", "9553"),
        )
        for settings, path, port in cases:
            container.write("/etc/default/replay-control", settings)
            container.exec(launcher, env={"PATH": path, "REPLAY_LAUNCH_TEST_OUT": "/tmp/launcher-url"})
            assert container.read("/tmp/launcher-url") == f"https://localhost:{port}/"
    finally:
        container.write("/etc/default/replay-control", config + "\n")


def select_storage(container, path, expected=202):
    status, body = container.http(
        "/storage-setup/select", method="POST", data=json.dumps({"path": path}),
        headers=("content-type: application/json",),
    )
    assert status == expected, body


def wait_storage(container, path, *, status="ok"):
    eventually(
        lambda: container.exists("/var/lib/replay-control/standalone-storage-path")
        and container.read("/var/lib/replay-control/standalone-storage-path") == path
        and container.exists("/var/lib/replay-control/storage-switch-status")
        and container.read("/var/lib/replay-control/storage-switch-status") == status,
        f"storage selection {path} ({status})",
    )


def make_deb_revision(container, source, version, destination):
    stage = "/root/package-revision-stage"
    container.exec("rm", "-rf", stage)
    container.exec("dpkg-deb", "--raw-extract", source, stage)
    control = container.read(f"{stage}/DEBIAN/control")
    assert re.search(r"^Version: .+$", control, re.MULTILINE)
    control = re.sub(r"^Version: .+$", f"Version: {version}", control, count=1, flags=re.MULTILINE)
    container.write(f"{stage}/DEBIAN/control", control + "\n")
    container.exec("dpkg-deb", "--build", "--root-owner-group", stage, destination)
    container.exec("rm", "-rf", stage)


def prepare_mock_release(container, package):
    name = package.path.name
    root = f"/root/mock/releases/{package.app_version}"
    container.exec("mkdir", "-p", root, "/root/mock/updates")
    container.exec("ln", "-f", f"/root/{name}", f"{root}/{name}")
    checksum = container.output("sha256sum", f"{root}/{name}").split()[0]
    with tempfile.TemporaryDirectory() as home:
        gpg = ["gpg", "--homedir", home, "--batch", "--passphrase", ""]
        subprocess.run([*gpg, "--quick-gen-key", "Update Test", "rsa2048", "cert", "1d"], check=True)
        records = subprocess.check_output([*gpg, "--with-colons", "-K"], text=True)
        fingerprint = next(line.split(":")[9] for line in records.splitlines() if line.startswith("fpr:"))
        subprocess.run([*gpg, "--quick-add-key", fingerprint, "rsa2048", "sign", "1d"], check=True)
        key = Path(home) / "test.gpg"
        subprocess.run([*gpg, "--output", key, "--export"], check=True)
        container.copy(key, "/usr/share/replay-control/replay-control.gpg")
        container.write("/root/mock/test.asc", subprocess.check_output([*gpg, "--armor", "--export"], text=True))
        manifest = Path(home) / "checksums.sha256"
        manifest.write_text(f"{checksum}  {name}\n")
        subprocess.run([*gpg, "--armor", "--detach-sign", manifest], check=True)
        for asset in (manifest, manifest.with_suffix(".sha256.asc")):
            container.copy(asset, f"{root}/{asset.name}")
        entry = dict(version=package.app_version, audience="public", published_at="", notes="Test release")
        payload = json.dumps(dict(schema=1, releases=[entry]))
        signature = subprocess.check_output([*gpg, "--armor", "--detach-sign", "--output", "-"],
                                            input=payload.encode()).decode()
        container.write("/root/mock/updates/releases.json", json.dumps(dict(payload=payload, signature=signature)))
    container.exec("python3", "-m", "http.server", "9000", "--bind", "127.0.0.1", "-d", "/root/mock", detached=True)
    eventually(lambda: container.http("/updates/releases.json", port=9000, secure=False)[0] == 200, "mock release server", timeout=30)


def run_update_now(container, package):
    if package.kind == "deb":
        make_deb_revision(container, f"/root/{package.path.name}", "0.0.1", "/root/replay-control-old.deb")
        container.exec("apt-get", "install", "-y", "--allow-downgrades", "/root/replay-control-old.deb", env={"DEBIAN_FRONTEND": "noninteractive"})
        assert package_version(container, "deb") == "0.0.1"
    old_pid = container.read("/run/replay-control-test.pid")
    prepare_mock_release(container, package)
    routes = container.output("grep", "-aoE", "/sfn/start_update[0-9]+", "/usr/bin/replay-control-app").splitlines()
    assert routes, "start_update server function missing"

    def begin(expected_error=None):
        status, body = container.http(
            routes[0], method="POST", data=f"tag=v{package.app_version}",
            headers=("content-type: application/x-www-form-urlencoded", "accept: application/x-www-form-urlencoded"),
            timeout=300,
        )
        if not status or "Another operation is already running" in body:
            return False
        if expected_error:
            assert expected_error in body, (status, body)
            return True
        if status == 200 and "ServerError" not in body:
            return True
        raise AssertionError(f"Update Now returned HTTP {status}: {body}")

    manifest = f"/root/mock/releases/{package.app_version}/checksums.sha256"
    valid_checksums = container.read(manifest)
    installed = package_version(container, package.kind)
    container.write(manifest, f"{'0' * 64}  {package.path.name}\n")
    eventually(lambda: begin("signature verification failed"), "reject modified manifest", timeout=180, interval=3)
    container.write(manifest, valid_checksums + "\n")
    payload = f"/root/mock/releases/{package.app_version}/{package.path.name}"
    container.exec("unlink", payload)
    container.write(payload, "corrupted package")
    eventually(lambda: begin("checksum mismatch"), "Update Now to reject bad checksum", timeout=180, interval=3)
    assert package_version(container, package.kind) == installed
    assert container.read("/run/replay-control-test.pid") == old_pid

    container.exec("ln", "-f", f"/root/{package.path.name}", payload)
    eventually(begin, "Update Now to start", timeout=180, interval=3)
    def finished_result():
        status, body = container.http("/api/update-result")
        return body.strip() if status == 200 and body.startswith(("ok:", "failed:")) else None

    result = eventually(finished_result, "package update result", timeout=120)
    assert result == f"ok:{package.app_version}", result
    assert package_version(container, package.kind) == package.version
    assert container.read("/run/replay-control-test.pid") != old_pid
