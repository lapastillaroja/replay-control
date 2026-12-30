"""
End-to-end checks for the library build activity flow.

These tests intentionally run only in the container e2e environment. They
mutate `/media/usb`, restart the service, and drive the same server functions
the UI uses, so they should not run against a developer's real Pi library.
"""

import pytest
from playwright.sync_api import expect

from conftest import (
    CONTAINER,
    PI_URL,
    ActivityStream,
    container_logs,
    exec_checked,
    library_db_path,
    new_logs_since,
    seed_rom,
    wait_for_activity_idle,
    wait_for_app,
    wait_for_library_ready,
    wait_for_new_log,
)

pytestmark = pytest.mark.skipif(
    not CONTAINER,
    reason="library build e2e mutates container storage and is unsafe for Pi targets",
)


@pytest.fixture()
def isolated_container_library():
    _reset_container_library(worker_count=1)
    yield
    _reset_container_library(worker_count=2)


def _reset_container_library(worker_count: int):
    exec_checked(
        f"""
        systemctl stop replay-control >/dev/null 2>&1 || true
        printf 'PORT=8080\\nREPLAY_CONTROL_IDENTITY_WORKERS={worker_count}\\n' \
            > /etc/default/replay-control
        rm -rf /media/usb/roms/* \
            /media/usb/.replay-control-data/storages \
            /media/usb/.replay-control/library.db \
            /media/usb/.replay-control/library.db-* \
            /media/usb/.replay-control/media
        mkdir -p /media/usb/roms /media/usb/.replay-control/media
        printf 'analytics = "false"\\nsetup_dismissed = "true"\\n' > /media/usb/.replay-control/settings.cfg
        systemctl start replay-control >/dev/null
        """,
        timeout=30,
    )
    wait_for_app(timeout=90)
    # Empty library after reset: just wait for the scan to settle.
    wait_for_library_ready((), timeout=120)


def _create_hash_workload(count=80, size_mb=2):
    exec_checked(
        f"""
        set -e
        roms=/media/usb/roms/nintendo_nes
        mkdir -p "$roms"
        for i in $(seq 0 {count - 1}); do
            name=$(printf 'Hash Work %03d.nes' "$i")
            truncate -s {size_mb}M "$roms/$name"
        done
        """,
        timeout=30,
    )


def _create_hash_workload_before_startup(count=80, size_mb=2):
    logs_before = container_logs()
    exec_checked("systemctl stop replay-control >/dev/null 2>&1 || true", timeout=30)
    _create_hash_workload(count=count, size_mb=size_mb)
    exec_checked("systemctl start replay-control >/dev/null", timeout=30)
    wait_for_app(timeout=90)
    wait_for_library_ready(("nintendo_nes",), timeout=120)
    wait_for_new_log(logs_before, "Identity phase: queued work finished", timeout=120)


def test_rebuild_streams_identity_progress_and_blocks_rescan(
    page,
    isolated_container_library,
):
    _create_hash_workload_before_startup()
    page.goto(f"{PI_URL}/settings/game-library", wait_until="load", timeout=30000)
    page.locator(".manage-actions.is-hydrated").wait_for(timeout=15000)
    rescan_button = page.get_by_role("button", name="Rescan Library")
    expect(rescan_button).to_be_enabled(timeout=10000)
    page.get_by_role("button", name="Advanced").click()
    advanced_actions = page.locator(".manage-actions-grid")
    rebuild_button = advanced_actions.get_by_role("button", name="Rebuild Game Library")
    expect(rebuild_button).to_be_enabled(timeout=10000)
    rebuild_button.click()
    expect(rebuild_button).to_be_enabled(timeout=10000)

    with ActivityStream(timeout=30) as stream:
        rebuild_button.click()

        rebuild = stream.wait_for(
            lambda event: event.get("type") == "Rebuild",
            timeout=10,
        )
        assert rebuild["progress"]["is_rescan"] is False

        identity = stream.wait_for(
            lambda event: event.get("type") == "Identity"
            and event["progress"]["phase"] == "Matching"
            and event["progress"]["rows_total"] > 0,
            timeout=30,
        )
        assert identity["progress"]["rows_total"] >= 1

        expect(page.locator(".metadata-busy-banner")).to_contain_text(
            "Matching ROMs",
            timeout=5000,
        )

        expect(rescan_button).to_be_disabled(timeout=5000)

        complete = stream.wait_for(
            lambda event: event.get("type") == "Identity"
            and event["progress"]["phase"] == "Complete",
            timeout=60,
        )
        assert complete["progress"]["rows_done"] == complete["progress"]["rows_total"]


def test_startup_verification_skips_unchanged_systems_but_reconciles_touched_rom(
    isolated_container_library,
):
    def restart_and_read_scan_token(*, expect_hashing=False):
        before = container_logs()
        exec_checked("systemctl start replay-control")
        wait_for_app()
        wait_for_library_ready(["nintendo_nes"])
        # Identity claims the activity slot asynchronously after startup goes idle.
        if expect_hashing:
            wait_for_new_log(before, "Identity phase: queued work finished", timeout=30)
        wait_for_activity_idle()
        return int(exec_checked(f"""python3 - <<'PYTHON'
import sqlite3
db = sqlite3.connect("file:{library_db_path()}?mode=ro", uri=True)
print(db.execute("SELECT scan_token FROM game_library WHERE system='nintendo_nes'").fetchone()[0])
PYTHON"""))

    rom = "/media/usb/roms/nintendo_nes/Startup.nes"
    exec_checked("systemctl stop replay-control")
    seed_rom("nintendo_nes", "Startup.nes")
    # Initial identity matching can invalidate enrichment. Let the next
    # startup reconcile that change before comparing clean scans.
    restart_and_read_scan_token(expect_hashing=True)
    exec_checked("systemctl stop replay-control")
    first = restart_and_read_scan_token()
    exec_checked("systemctl stop replay-control")
    assert restart_and_read_scan_token() == first
    exec_checked("systemctl stop replay-control")
    exec_checked(f"touch -d '1 hour ago' '{rom}'")
    changed = restart_and_read_scan_token(expect_hashing=True)
    assert changed > first

    exec_checked("systemctl stop replay-control")
    exec_checked(f"""python3 - <<'PYTHON'
import sqlite3
with sqlite3.connect("{library_db_path()}") as db:
    changed = db.execute("UPDATE library_meta SET value='older' WHERE key='enrichment_inputs_version'")
    assert changed.rowcount == 1
PYTHON""")
    logs = container_logs()
    assert restart_and_read_scan_token() > changed
    startup = new_logs_since(logs)
    assert startup.count("library populate: done") == 1
    assert startup.count("thumbnail media stats refreshed") == 1
    assert "Enrichment reconcile stamped inputs version" in startup
