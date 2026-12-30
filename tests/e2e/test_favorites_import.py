"""Import RePlayOS markers into a disposable library."""

import pytest
from playwright.sync_api import expect

from conftest import CONTAINER, FAVORITES_DIR, PI_URL, exec_cmd, goto_hydrated, list_files, wait_hydrated


@pytest.mark.skipif(not CONTAINER, reason="Changes the active favourites folder")
def test_import_adds_matching_favorites_and_reports_missing(page, seeded_game):
    system, rom = seeded_game["system"], seeded_game["rom_filename"]
    valid = f"{system}@{rom}.fav"
    missing = f"{system}@Missing Game.nes.fav"
    before = list_files(FAVORITES_DIR)
    goto_hydrated(page, "/favorites", timeout=60000)
    backup = page.locator(".fav-backup")
    backup.locator("summary").click()
    files = [
        {"name": valid, "mimeType": "text/plain", "buffer": f"/roms/{system}/PC/{rom}".encode()},
        {"name": missing, "mimeType": "text/plain", "buffer": b"Missing Game.nes"},
        {"name": "not-a-marker.fav", "mimeType": "text/plain", "buffer": b"invalid"},
    ]
    backup.locator("input").set_input_files(files)
    backup.locator("button").click()
    status = backup.locator("[role=status]")
    for text in ("New 1", "Missing games 1", missing, "Invalid 1"):
        expect(status).to_contain_text(text)
    assert list_files(FAVORITES_DIR) == before

    with page.expect_navigation(wait_until="domcontentloaded"):
        backup.locator("button").click()
    wait_hydrated(page, timeout=60000)
    after = list_files(FAVORITES_DIR)
    assert len(after) == len(before) + 1
    assert valid in after and missing not in after
    assert exec_cmd(f'cat "{FAVORITES_DIR}/{valid}"') == seeded_game["rom_path"]

    backup.locator("summary").click()
    backup.locator("input").set_input_files(files)
    backup.locator("button").click()
    expect(status).to_contain_text("Duplicates 1")
    expect(backup.locator("button")).to_be_disabled()

@pytest.mark.skipif(not CONTAINER, reason="Requires the RePlayOS login fixture")
def test_favorites_transfer_requires_login(connected_replayos, browser):
    context = browser.new_context(base_url=PI_URL, ignore_https_errors=True)
    try:
        assert context.request.get("/api/favorites/export.zip").status == 401
        assert context.request.post("/api/favorites/import").status == 401
    finally:
        context.close()
