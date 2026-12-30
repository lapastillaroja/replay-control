"""Playlist journeys run only against a disposable library."""

import base64
import io
import json
import os
import re
import zipfile

import pytest
from playwright.sync_api import expect

from conftest import CONTAINER, PI_URL, debug_insider_access, goto_hydrated, restart_app_and_scan, wait_hydrated

pytestmark = [pytest.mark.usefixtures("modern_library"), pytest.mark.skipif(
    not (CONTAINER or os.getenv("RC_DISPOSABLE_LIBRARY") == "1"),
    reason="Writes playlists in a disposable library",
)]


def insider_access(page):
    access = json.loads(page.locator("html").get_attribute("data-insiders"))
    return access == "Development" or isinstance(access, dict) and "Active" in access


@pytest.fixture(params=["public", "insider"] if CONTAINER and os.getenv("BUILD_PROFILE") == "debug" else ["default"])
def playlist_access(request):
    if request.param != "insider":
        yield request.param
        return
    try:
        with debug_insider_access():
            restart_app_and_scan()
            yield request.param
    finally:
        restart_app_and_scan()


def remove_list(page, name):
    goto_hydrated(page, "/playlists", timeout=60000)
    row = page.locator(".pl-manager").filter(has_text=name)
    row.locator(".pl-link").click()
    page.locator(".pl-edit .pl-danger").click()
    page.locator(".app-confirm-dialog .form-btn:not(.form-btn-secondary)").click()
    expect(page).to_have_url(re.compile(r"/playlists$"))
    expect(row).to_have_count(0)


def test_smart_playlist_survives_another_browser(page, browser):
    name = "Arcade night · 1994"
    goto_hydrated(page, "/search?q=Arcade&min_year=1994&max_year=1994", timeout=60000)
    page.locator(".save-search").click()
    expect(page.locator(".search-name")).to_have_value(re.compile(".*Arcade.*"))
    page.locator(".search-name").fill(name)
    page.locator("button.save-search").click()
    page.locator("a.save-search").click()
    expect(page.locator(".pl-header h1")).to_have_text(name)
    url = page.url
    assert re.search(r"/playlists/[a-f0-9]{8}-[a-f0-9]{4}-7", url)
    other = browser.new_page(ignore_https_errors=True)
    try:
        goto_hydrated(other, "/", timeout=60000)
        link = other.locator(".pl-shelf .pl-card").filter(has_text=name)
        expect(link).to_be_visible()
        link.click()
        expect(other).to_have_url(url)
        other.locator('.pl-summary a[href*="edit=true"]').click()
        expect(other.locator(".pl-edit")).to_be_visible()
        expect(other.locator(".pl-row-tools input")).to_have_count(0)
        other.locator('.pl-edit a[href^="/search"]').click()
        expect(other.locator(".search-name")).to_have_value(name)
        expect(other.locator(".search-page-input")).to_have_value("Arcade")
        other.locator(".search-reset").click()
        expect(other.locator(".search-name")).to_have_value(name)
        expect(other.locator(".search-page-input")).to_have_value("")
        expect(other.locator(".search-empty-panel")).to_have_count(0)
        expect(other.locator("button.save-search")).to_be_disabled()
        playlist_id = url.rsplit("/", 1)[1]
        expect(other).to_have_url(re.compile(r"/search\?edit=" + playlist_id + "$"))
        other.reload(wait_until="domcontentloaded", timeout=60000)
        wait_hydrated(other, timeout=60000)
        expect(other.locator(".search-name")).to_have_value(name)
        back = other.get_by_role("link", name="Back to playlist")
        back.click()
        expect(other).to_have_url(url)
        expect(other.locator(".pl-header h1")).to_have_text(name)
        other.locator('.pl-summary a[href*="edit=true"]').click()
        other.locator('.pl-edit a[href^="/search"]').click()
        expect(other.locator(".search-page-input")).to_have_value("Arcade")
        other.locator(".search-reset").click()
        other.locator(".search-page-input").fill("Sonic")
        other.locator(".search-name").fill("Renamed")
        other.locator("button.save-search").click()
        other.locator("a.save-search").click()
        expect(other).to_have_url(url)
        expect(other.locator(".pl-header h1")).to_have_text("Renamed")
    finally:
        other.close()
    remove_list(page, "Renamed")


def test_manual_playlist_picker_and_detail(page):
    page.set_viewport_size({"width": 375, "height": 812})
    goto_hydrated(page, "/search?system=nintendo_nes", timeout=60000)
    row = page.locator(".scoped-games .game-list-item").first
    expect(row).to_be_visible()
    game = row.locator(".game-list-row-link").get_attribute("href")
    row.locator(".pl-add").click()
    name = "Weekend games"
    picker = page.locator(".pl-picker")
    picker.locator("input").fill(name)
    picker.locator("form button").click()
    choice = picker.locator(".pl-choice").filter(has_text=name)
    expect(choice).to_have_attribute("aria-pressed", "true")
    picker.locator(".pl-done").click()
    goto_hydrated(page, game, timeout=60000)
    page.locator(".game-launch-row .pl-add").click()
    expect(choice).to_have_attribute("aria-pressed", "true")
    choice.click()
    expect(choice).to_have_attribute("aria-pressed", "false")
    choice.click()
    expect(choice).to_have_attribute("aria-pressed", "true")
    picker.locator(".pl-done").click()
    page.locator('.nav-tab[href="/"]').click()
    page.locator(".pl-card").filter(has_text=name).click()
    expect(page.locator(".pl-row")).to_have_count(1)
    assert page.evaluate("document.body.scrollWidth <= innerWidth")
    expect(page.locator(".pl-art-options")).to_have_count(0)
    page.locator(".pl-filters .collection-filters").click()
    page.locator(".choose-systems").click()
    page.locator(".system-picker input[type=checkbox]").first.check()
    expect(page.locator(".search-scope .filter-chip-active")).to_have_count(1)
    page.locator(".choose-systems").click()
    page.locator(".pl-filters .search-page-input").fill("no matches here")
    expect(page.locator(".pl-row")).to_have_count(0)
    expect(page.locator(".pl-summary button[disabled]")).to_be_visible()
    page.locator(".pl-clear").click()
    expect(page.locator(".pl-row")).to_have_count(1)
    edit = page.locator('.pl-summary a[href*="edit=true"]')
    expect(edit.locator(".action-icon")).to_be_visible()
    expect(edit.locator(".action-label")).to_be_hidden()
    expect(edit).to_have_accessible_name("Edit")
    row = page.locator(".pl-row .game-list-item")
    expect(row.locator(".pl-add")).to_be_visible()
    expect(row.locator(".game-list-launch-btn")).to_have_count(1)
    edit.click()
    position = row.get_by_role("spinbutton", name="Move to position")
    expect(position).to_have_value("1")
    expect(row.locator(".pl-add, .game-list-launch-btn")).to_have_count(0)
    expect(row.get_by_role("button", name="Move up")).to_be_disabled()
    expect(row.get_by_role("button", name="Move down")).to_be_disabled()
    position.fill("2")
    expect(row.get_by_role("button", name="Move to position")).to_be_visible()
    assert not position.evaluate("el => el.validity.valid")
    position.press("Escape")
    expect(position).to_have_value("1")
    expect(row.get_by_role("button", name="Move to position")).to_have_count(0)
    assert row.evaluate("el => el.scrollWidth <= el.clientWidth")
    remove = row.locator(".pl-danger")
    expect(remove.locator(".action-icon")).to_be_visible()
    expect(remove).to_have_accessible_name("Remove from playlist")
    remove.click()
    expect(page.locator(".pl-row")).to_have_count(0)
    remove_list(page, name)


def test_manual_playlist_reorder(page):
    goto_hydrated(page, "/search?system=nintendo_nes", timeout=60000)
    games = page.locator(".scoped-games .game-list-item")
    expect(games.nth(1)).to_be_visible()
    name = "Reorder games"
    picker = page.locator(".pl-picker")
    games.first.locator(".pl-add").click()
    picker.locator("input").fill(name)
    picker.locator("form button").click()
    choice = picker.locator(".pl-choice").filter(has_text=name)
    expect(choice).to_have_attribute("aria-pressed", "true")
    picker.locator(".pl-done").click()
    games.nth(1).locator(".pl-add").click()
    choice.click()
    expect(choice).to_have_attribute("aria-pressed", "true")
    picker.locator(".pl-done").click()
    goto_hydrated(page, "/playlists", timeout=60000)
    page.locator(".pl-manager").filter(has_text=name).locator(".pl-link").click()
    rows = page.locator(".pl-row")
    expect(rows).to_have_count(2)
    first = rows.first.locator(".game-list-row-link").get_attribute("href")
    rows.first.get_by_role("button", name="Move down").click()
    expect(rows.last.locator(".game-list-row-link")).to_have_attribute("href", first)
    rows.last.get_by_role("spinbutton").fill("1")
    rows.last.get_by_role("button", name="Move to position").click()
    expect(rows.first.locator(".game-list-row-link")).to_have_attribute("href", first)
    page.reload(wait_until="domcontentloaded")
    wait_hydrated(page, timeout=60000)
    expect(rows.first.locator(".game-list-row-link")).to_have_attribute("href", first)
    remove_list(page, name)


def test_manager_order_and_home_visibility(page):
    names = ["Travel", "Friends"]
    page.add_init_script("localStorage.setItem('rc.playlists.compact', '1')")
    goto_hydrated(page, "/playlists", timeout=60000)
    form = page.locator(".pl-page > .pl-panel form").first
    for name in names:
        form.locator("input").fill(name)
        form.locator("button").click()
        expect(page.locator(".pl-title").filter(has_text=name)).to_be_visible()
    titles = page.locator(".pl-title strong")
    expect(titles.first).to_have_text("Friends")
    page.locator(".pl-manager").first.locator("button").nth(1).click()
    expect(titles.first).to_have_text("Travel")
    first = page.locator(".pl-manager").first
    first.locator(".pl-link").click()
    first = page.locator(".pl-edit")
    with page.expect_response(lambda r: "change_playlist" in r.url):
        first.locator("input[type=checkbox]").uncheck()
    expect(first.locator("input[type=checkbox]")).not_to_be_checked()
    page.reload(wait_until="domcontentloaded")
    wait_hydrated(page, timeout=60000)
    expect(first.locator("input[type=checkbox]")).not_to_be_checked()
    page.locator('.nav-tab[href="/"]').click()
    expect(page.locator(".pl-card").filter(has_text="Friends")).to_be_visible()
    expect(page.locator(".pl-card").filter(has_text="Travel")).to_have_count(0)
    expect(page.locator(".pl-card .scroll-card-name")).to_have_text("Friends")
    page.locator('.nav-tab[href="/search"]').click()
    links = page.locator(".pl-links .discover-link")
    expect(links).to_have_text(["Travel", "Friends"])
    expect(page.locator(".pl-shelf img")).to_have_count(0)
    links.first.click()
    expect(page.locator(".pl-header h1")).to_have_text("Travel")
    for name in names:
        remove_list(page, name)


def test_public_playlist_limit(page):
    goto_hydrated(page, "/playlists", timeout=60000)
    if insider_access(page):
        pytest.skip("Requires public access")
    form = page.locator(".pl-create")
    names = ["Morning", "Afternoon", "Evening"]
    for name in names:
        form.locator("input").fill(name)
        form.locator("button").click()
        expect(page.locator(".pl-manager").filter(has_text=name)).to_be_visible()
    form.locator("input").fill("Night")
    form.locator("button").click()
    expect(page.locator(".pl-page .pl-limit[role=status]")).to_contain_text("up to 3 playlists of each type")
    expect(page.locator(".pl-page [role=alert]")).to_have_count(0)
    expect(form.locator("input")).to_have_value("Night")
    expect(page.locator(".pl-manager")).to_have_count(3)
    link = page.locator(".pl-limit a")
    expect(link).to_have_text("Unlimited with RC Insiders")
    link.click()
    expect(page.locator("#settings-insiders")).to_be_visible(timeout=15000)
    for name in names:
        remove_list(page, name)


def test_smart_playlist_limit_on_mobile(page):
    page.set_viewport_size({"width": 375, "height": 812})
    names = ["Arcade", "Puzzle", "Sports", "Racing"]
    for name in names:
        goto_hydrated(page, f"/search?q={name}", timeout=60000)
        if insider_access(page):
            pytest.skip("Requires public access")
        page.locator("button.save-search").click()
        page.locator(".search-name").fill(name)
        page.locator("button.save-search").click()
        if name != names[-1]:
            expect(page.locator("a.save-search")).to_be_visible()
    expect(page.locator(".search-name")).to_have_value(names[-1])
    link = page.locator(".search-tools .pl-limit a")
    expect(link).to_have_text("Unlimited with RC Insiders")
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    link.click()
    expect(page.locator("#settings-insiders")).to_be_visible(timeout=15000)
    for name in names[:-1]:
        remove_list(page, name)


def test_playlist_artwork_survives_reload(page, playlist_access):
    goto_hydrated(page, "/playlists", timeout=60000)
    form = page.locator(".pl-page > .pl-panel form").first
    name = "Cover test"
    form.locator("input").fill(name)
    form.locator("button").click()
    page.locator(".pl-title").filter(has_text=name).click()
    page.locator('.pl-summary a[href*="edit=true"]').click()
    expect(page.locator(".pl-art-options")).to_be_visible()
    if playlist_access != "default":
        assert insider_access(page) == (playlist_access == "insider")
    if not insider_access(page):
        expect(page.locator(".pl-art-editor")).to_have_count(0)
        expect(page.locator(".pl-art-options")).to_contain_text("Custom artwork")
        expect(page.locator('.pl-art-options a[href="/settings#settings-insiders"]')).to_be_visible()
        remove_list(page, name)
        return
    page.reload(wait_until="domcontentloaded", timeout=60000)
    wait_hydrated(page, timeout=60000)
    editor = page.locator(".pl-art-editor")
    expect(editor.locator(".pl-segment legend")).to_have_text(["Artwork source", "Cover layout"])
    expect(editor.locator(".pl-segment .action-icon")).to_have_count(6)
    expect(editor.locator(".pl-primary .action-label")).to_be_visible()
    page.set_viewport_size({"width": 360, "height": 780})
    expect(editor.locator(".pl-segment .action-label:visible")).to_have_count(0)
    expect(editor.locator(".pl-primary .action-label")).to_be_hidden()
    expect(editor.locator(".pl-primary")).to_have_accessible_name("Save")
    expect(editor.locator(".pl-primary .action-icon")).to_be_visible()
    modes = editor.locator(".pl-segment").first.locator("button")
    expect(modes.first).to_have_attribute("aria-pressed", "true")
    editor.locator(".pl-segment").nth(1).locator("button").last.click()
    expect(editor.locator(".pl-art")).to_have_attribute("data-layout", "panorama")
    editor.locator(".pl-primary").click()
    expect(page.locator(".pl-header .pl-art")).to_have_attribute("data-layout", "panorama")
    modes.nth(1).click()
    expect(editor.locator(".pl-art")).to_have_attribute("data-layout", "icons")
    modes.last.click()
    upload = editor.locator("form")
    expect(upload).to_be_visible()
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    # A real PNG larger than Axum's default 2 MiB multipart limit.
    image = base64.b64decode(page.evaluate("""() => {
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = 900;
        const ctx = canvas.getContext("2d");
        const pixels = ctx.createImageData(900, 900);
        for (let i = 0; i < pixels.data.length; i += 65536)
            crypto.getRandomValues(pixels.data.subarray(i, i + 65536));
        ctx.putImageData(pixels, 0, 0);
        return canvas.toDataURL().split(",")[1];
    }"""))
    assert 2 * 1024**2 < len(image) < 8 * 1024**2
    upload.locator("input[type=file]").set_input_files(
        {"name": "header.png", "mimeType": "image/png", "buffer": image}
    )
    with page.expect_response(lambda r: r.request.method == "POST" and r.url.endswith("/art")) as result:
        upload.locator("button").click()
    assert result.value.status == 303
    page.wait_for_load_state("domcontentloaded")
    wait_hydrated(page, timeout=60000)
    art = page.locator('.pl-header .pl-art img[src*="/art"]')
    expect(art).to_be_visible()
    assert art.evaluate("async image => { await image.decode(); return image.naturalWidth > 0 }")
    remove_list(page, name)


def test_favourites_backup_preview(page, playlist_access):
    goto_hydrated(page, "/favorites", timeout=60000)
    backup = page.locator(".fav-backup")
    expect(backup).to_be_visible()
    expect(backup.locator("summary")).to_be_visible()
    expect(backup).not_to_have_attribute("open", "")
    backup.locator("summary").click()
    if playlist_access != "default":
        assert insider_access(page) == (playlist_access == "insider")
    if not insider_access(page):
        expect(backup.locator('a[href="/settings#settings-insiders"]')).to_be_visible()
        expect(backup.locator("input, a[download]")).to_have_count(0)
        assert page.request.get(f"{PI_URL}/api/favorites/export.zip").status == 403
        return
    expect(backup.locator("button")).to_be_disabled()
    with page.expect_download() as transfer:
        backup.locator("a[download]").click()
    backup.locator("input").set_input_files(transfer.value.path())
    backup.locator("button").click()
    expect(backup).to_contain_text("New 0")
    expect(backup.locator("button")).to_be_disabled()

    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        for index in range(3000):
            name = f"Missing{index}.nes"
            path = "roms/nintendo_nes/" + ("directory" * 10 + "/") * 7 + name
            archive.writestr(f"nintendo_nes@{name}.fav", path)
    assert 2 * 1024**2 < data.tell() < 12 * 1024**2
    backup.locator("input").set_input_files(
        {"name": "large.zip", "mimeType": "application/zip", "buffer": data.getvalue()}
    )
    with page.expect_response(lambda r: r.url.endswith("/api/favorites/import")) as result:
        backup.locator("button").click()
    assert result.value.status == 200
    assert result.value.json() == [0, 0, 3000, 0]


def test_random_match_respects_search(page):
    goto_hydrated(page, "/search?system=nintendo_nes", timeout=60000)
    row = page.locator(".scoped-games .game-list-item").first
    expect(row).to_be_visible()
    search = page.locator(".search-page-input")
    random = page.locator(".random-game-btn")
    search.fill("not-a-game-288920")
    expect(random).to_be_disabled()
    expect(row).to_have_count(0)
    search.fill("")
    expect(random).to_be_enabled()
    random.click()
    expect(page).to_have_url(re.compile(r"/games/nintendo_nes/"))
