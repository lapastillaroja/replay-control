"""Debian and Fedora standalone package integration."""

import json
import runpy

import pytest

from scenarios import (
    assert_desktop_launcher,
    assert_package_files,
    configure,
    install_package,
    install_release,
    run_update_now,
    select_storage,
    upgrade_from_signed_source,
    wait_storage,
)
from support import ROOT, eventually, package_version


def test_standalone_install_update_and_recovery(package, container_factory, browser_enabled):
    if package.arch == "arm64":
        pytest.skip("arm64 standalone is covered by the RePlayOS image scenario")

    container = container_factory()
    root = "/srv"
    container.exec("mkdir", "-p", f"{root}/roms", "/srv/other/roms", "/srv/other/bios", "/srv/fail/roms")
    configure(container)
    container.exec("mkdir", "-p", "/var/lib/replay-control/cache")
    container.write(
        "/var/lib/replay-control/cache/launchbox-metadata.xml",
        '<?xml version="1.0"?><LaunchBox><Game><Name>Package Test Game</Name>'
        '<DatabaseID>424242</DatabaseID><Platform>Nintendo Entertainment System</Platform>'
        '<Overview>Package integration fixture.</Overview></Game></LaunchBox>',
    )
    if package.kind == "deb":
        install_release(container, package, on_pi=False)
    else:
        install_package(container, package)
    assert_package_files(container, package)
    assert_desktop_launcher(container)

    page = container.wait_http("/storage-setup")
    assert "Choose your storage location" in page and "STEP 1 OF 2" in page
    script = container.wait_http("/storage-setup/app.js")
    assert "/?setup" in script
    assert "/storage-setup/messages" in script
    status, messages = container.http("/storage-setup/messages", headers=("Accept-Language: es-ES,es;q=0.9",))
    assert status == 200 and json.loads(messages)["title"] == "Elige la ubicación de almacenamiento"
    settings = "/etc/replay-control/settings.cfg"
    prior = container.read(settings) if container.exists(settings) else None
    container.write(settings, 'locale = "ja"\n')
    status, messages = container.http("/storage-setup/messages", headers=("Accept-Language: es-ES",))
    assert status == 200 and json.loads(messages)["locale"] == "ja"
    if prior is None:
        container.exec("rm", settings)
    else:
        container.write(settings, prior + "\n")
    status, listing = container.http("/storage-setup/list?path=/srv")
    assert status == 200 and json.loads(listing)["valid"] is True

    select_storage(container, root)
    wait_storage(container, root)
    assert json.loads(container.wait_http())["version"] == package.app_version
    assert "Choose your game library folder" in container.wait_http("/?setup")
    assert container.exists("/etc/replay-control")
    assert container.exists("/var/lib/replay-control/storages")

    assert "Storage location" in container.wait_http("/settings")
    eventually(
        lambda: container.exec(
            "python3", "-c",
            'import sqlite3; db=sqlite3.connect("/var/lib/replay-control/external_metadata.db"); '
            'assert db.execute("SELECT COUNT(*) FROM provider_game WHERE provider = ?", '
            '("launchbox",)).fetchone()[0] == 1',
            check=False,
        ).returncode == 0,
        "LaunchBox metadata import",
    )
    assert not container.exists("/srv/.replay-control-data/external_metadata.db")
    _check_server_route(container)

    _check_storage_switching(container)
    configure(container, storage=root, mock_updates=True)
    container.exec("systemctl", "restart", "replay-control")
    container.wait_http()
    if browser_enabled:
        container.browser_test("test_package_setup.py", REPLAY_PACKAGE_BROWSER="1")
    assert json.loads(container.wait_http())["version"] == package.app_version

    if package.kind == "rpm":
        _downgrade_rpm(container, package)
    run_update_now(container, package)
    if browser_enabled:
        container.browser_test("test_package_update_result.py", REPLAY_PACKAGE_VERSION=package.app_version)
    _check_bootstrap_update_result(container, package)


def _check_storage_switching(container):
    configure(container, https_port=9443)
    container.exec("systemctl", "restart", "replay-control")
    container.wait_http(port=9443, timeout=120)
    configure(container)
    container.exec("systemctl", "restart", "replay-control")
    container.wait_http()
    select_storage(container, "/srv/missing", expected=400)
    assert container.read("/var/lib/replay-control/standalone-storage-path") == "/srv"
    select_storage(container, "/srv/other")
    wait_storage(container, "/srv/other")
    container.wait_http()

    container.exec("systemctl", "stop", "replay-control")
    container.exec("mv", "/srv/other/roms", "/srv/other/roms.offline")
    container.exec("systemctl", "start", "replay-control")
    eventually(
        lambda: "storage_error" in container.http("/storage-setup/status")[1],
        "unavailable storage recovery page",
    )
    assert "This folder must contain a readable roms/ directory" in container.http("/storage-setup/status")[1]
    assert container.read("/var/lib/replay-control/standalone-storage-path") == "/srv/other"
    container.exec("mv", "/srv/other/roms.offline", "/srv/other/roms")
    container.exec("systemctl", "restart", "replay-control")
    container.wait_http()

    container.exec("touch", "/run/replay-control-fail-start-once")
    select_storage(container, "/srv/fail")
    eventually(lambda: container.exists("/var/lib/replay-control/storage-switch-status")
               and container.read("/var/lib/replay-control/storage-switch-status").partition("\n")[0] == "error",
               "failed storage switch")
    assert container.read("/var/lib/replay-control/standalone-storage-path") == "/srv/other"
    container.wait_http()

    container.exec("cp", "/var/lib/replay-control/standalone-storage-path", "/var/lib/replay-control/storage-switch-previous")
    container.write("/var/lib/replay-control/standalone-storage-path", "/srv/fail\n")
    container.write("/var/lib/replay-control/storage-switch-pending", "/srv/fail\n")
    container.exec("systemctl", "restart", "replay-control")
    eventually(lambda: container.read("/var/lib/replay-control/standalone-storage-path") == "/srv/other"
               and not container.exists("/var/lib/replay-control/storage-switch-pending"),
               "interrupted storage switch rollback")

    configure(container, storage="/srv", mock_updates=True)
    container.exec("systemctl", "restart", "replay-control")
    _wait_active_root(container, "/srv/other", "saved path precedence")
    container.exec("rm", "/var/lib/replay-control/standalone-storage-path")
    container.exec("systemctl", "restart", "replay-control")
    _wait_active_root(container, "/srv", "environment path fallback")
    container.wait_http()


def _wait_active_root(container, expected, description):
    def matches():
        status, body = container.http("/storage-setup/active-root")
        assert status == 200 and body.strip() == expected, (status, body)
        return True

    eventually(matches, description)


def _check_server_route(container):
    container.copy("tests/package/extract-server-function-route.py", "/root/extract-server-function-route.py")
    wasm_hash = container.read("/usr/share/replay-control/site/hash.txt").split("wasm: ")[1].splitlines()[0]
    route = container.output(
        "python3", "/root/extract-server-function-route.py",
        f"/usr/share/replay-control/site/pkg/replay_control_app.{wasm_hash}.wasm",
        "/sfn/get_system_favorites",
    )
    status, body = container.http(route, method="POST", data="system=nintendo_nes", headers=("content-type: application/x-www-form-urlencoded",))
    assert status == 200, body


def _downgrade_rpm(container, package):
    container.exec("mkdir", "-p", "/root/old-payload", "/root/rpmbuild/RPMS/x86_64")
    container.copy("packaging/replay-control-rpm.spec", "/root/replay-control-rpm.spec")
    container.exec("bash", "-lc", f"cd /root/old-payload && rpm2cpio /root/{package.path.name} | cpio -idm --quiet")
    container.exec(
        "rpmbuild", "-bb", "/root/replay-control-rpm.spec",
        "--define", "_topdir /root/rpmbuild",
        "--define", "payload /root/old-payload",
        "--define", "version 0.0.1",
        "--define", "_build_id_links none",
    )
    rpm = container.output("find", "/root/rpmbuild/RPMS/x86_64", "-name", "replay-control-0.0.1-1.*.x86_64.rpm").splitlines()[0]
    container.exec("dnf", "downgrade", "-y", rpm)
    assert package_version(container, "rpm") == "0.0.1"


def _check_bootstrap_update_result(container, package):
    container.write("/var/lib/replay-control/standalone-storage-path", "/srv/other\n")
    container.exec("mv", "/srv/other/roms", "/srv/other/roms-offline")
    message = "failed:Package installed but storage is unavailable."
    container.write("/var/lib/replay-control/update-result", message + "\n")
    container.exec("systemctl", "restart", "replay-control")
    container.wait_http("/storage-setup")
    assert container.wait_http("/api/update-result").strip() == message
    assert json.loads(container.wait_http())["version"] == package.app_version
    status, _ = container.http("/settings")
    assert status == 307
    container.exec("mv", "/srv/other/roms-offline", "/srv/other/roms")
    container.exec("systemctl", "restart", "replay-control")


def test_default_debian_installer_migrates_archive_layout(package, container_factory):
    """Exercise the no-argument menu path in amd64 CI. ARM also runs the real v1 release."""
    if package.kind != "deb" or package.arch != "amd64":
        pytest.skip("Debian amd64 migration fixture")
    container = container_factory(replayos=True, browser=False)
    container.exec("mkdir", "-p", "/opt/replay", "/media/sd/config", "/media/sd/roms",
                   "/usr/local/share/replay/site", "/etc/systemd/system", "/root/archive/data")
    container.write("/media/sd/config/replay.cfg", 'system_storage = "sd"\n')
    container.write("/root/archive/settings.cfg", 'analytics = "false"\nfont_size = "large"\n')
    container.write("/root/archive/data/migration-marker", "original data\n")
    container.write("/etc/default/replay-control", 'REPLAY_CONTROL_SKIP_FIRST_RUN_SEED=1\n'
                    'REPLAY_EXTRA_ARGS="--data-dir /root/archive/data --settings-path /root/archive"\n')
    container.write("/etc/systemd/system/replay-control.service",
                    "[Service]\nExecStart=/usr/local/bin/replay-control-app\n")
    container.write("/usr/local/bin/replay-control-app", "#!/bin/sh\nexec sleep infinity\n")
    container.exec("chmod", "+x", "/usr/local/bin/replay-control-app")
    install_release(container, package, on_pi=True)
    assert package_version(container, "deb") == package.version
    assert json.loads(container.wait_http())["version"] == package.app_version
    upgrade_from_signed_source(container, package)
    assert 'font_size = "large"' in container.read("/etc/replay-control/settings.cfg")
    assert container.read("/var/lib/replay-control/migration-marker") == "original data"
    assert not container.exists("/etc/systemd/system/replay-control.service")
    assert not container.exists("/usr/local/bin/replay-control-app")
    assert not container.exists("/usr/local/share/replay/site")


def test_update_channel_switch(package, container_factory):
    if package.arch == "arm64":
        pytest.skip("Covered by the RePlayOS upgrade scenario")
    container = container_factory()
    container.exec("mkdir", "-p", "/srv/roms")
    configure(container, storage="/srv", mock_updates=True)
    install_package(container, package)
    container.wait_http()
    pid = container.read("/run/replay-control-test.pid")
    settings = "/etc/replay-control/settings.cfg"
    default = "beta" if "-beta." in package.app_version else "stable"
    assert f'update_channel = "{default}"' in container.read(settings)
    if package.kind == "rpm":
        source = "/etc/yum.repos.d/replay-control.repo"
        render = runpy.run_path(str(ROOT / "scripts/sign_packages.py"))["rpm_source"]
    else:
        source = "/etc/apt/sources.list.d/replay-control.sources"

        def render(channel):
            suites = "public insiders" if channel == "insiders" else "public"
            return f"# Managed by Replay Control install.sh\nSuites: {suites}\nSigned-By:\n key"

    route = container.output("grep", "-aoE", "/sfn/save_update_channel[0-9]+",
                             "/usr/bin/replay-control-app").splitlines()[0]

    def save(channel):
        return container.http(route, method="POST", data=f"channel={channel}",
                              headers=("content-type: application/x-www-form-urlencoded",
                                       "accept: application/x-www-form-urlencoded"))

    container.write(source, render(default) + "\n")
    status, body = save("insiders")
    assert status != 200 or "ServerError" in body, body
    assert container.read(source) == render(default)
    for channel in ("stable", "beta"):
        status, body = save(channel)
        assert status == 200 and "ServerError" not in body, body
        assert container.read(source) == render(channel)
        assert f'update_channel = "{channel}"' in container.read(settings)
    container.write(source, "# Managed by Replay Control\ninvalid\n")
    status, body = save("stable")
    assert "Invalid managed repository" in body, (status, body)
    assert 'update_channel = "beta"' in container.read(settings)
    container.write(source, "# Custom\n")
    assert save("stable")[0] == 200
    assert container.read(source) == "# Custom"
    assert 'update_channel = "stable"' in container.read(settings)
    assert container.read("/run/replay-control-test.pid") == pid
