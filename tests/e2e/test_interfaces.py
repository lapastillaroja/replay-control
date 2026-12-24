"""Shared browser journeys and the per-browser Modern preview."""

import time
from urllib.parse import parse_qs, urlsplit

import pytest
from playwright.sync_api import expect

from conftest import CONTAINER, PI_URL, goto_hydrated, wait_hydrated


def switch(page, interface):
    button = page.locator(f'button:has([data-layout="{interface}"])')
    expect(button).to_be_enabled()
    original = page.url
    with page.expect_navigation(wait_until="domcontentloaded", timeout=60000):
        button.click()
    wait_hydrated(page, timeout=60000)
    expect(page).to_have_url(original)
    expect(page.locator("html")).to_have_attribute("data-interface", interface)


def choose_preview(page):
    goto_hydrated(page, "/settings?section=settings-appearance", timeout=60000)
    expect(page.locator(".interface-picker")).to_be_visible()
    if page.locator('button:has([data-layout="modern"])').is_disabled():
        pytest.skip("Requires a dev overlay or activated preview")
    switch(page, "modern")


@pytest.mark.parametrize("interface", ["classic", "modern"])
def test_shared_routes(page, interface):
    page.add_init_script("""{
        const Original = window.EventSource;
        window.streams = [];
        window.EventSource = class extends Original {
            constructor(url, ...args) {
                super(url, ...args);
                if (url === '/sse/events') window.streams.push(this);
            }
        };
    }""")
    if interface == "modern":
        choose_preview(page)
    else:
        goto_hydrated(page, "/settings", timeout=60000)
    page.wait_for_function("window.streams[0]?.readyState === 1")
    page.evaluate("""payload => {
        window.streams[0].dispatchEvent(new MessageEvent('message', {
            data: JSON.stringify({stream: 'now_playing', payload})
        }));
    }""", dict(
        type="Playing", system="nintendo_nes", system_display="NES",
        filename="Fixture.nes", display_name="Fixture", started_at_unix_secs=int(time.time()),
        box_art_url=None, play_state="Playing", disc=None,
    ))
    for path, selector in [
        ("/", ".systems-grid"),
        ("/favorites", ".favorites-page"),
        ("/search", ".search-page"),
        ("/settings", ".settings-page"),
    ]:
        page.locator(f'.nav-tab[href="{path}"]').click()
        expect(page.locator(selector).first).to_be_visible(timeout=15000)
        expect(page.locator(".sticky-status-stack")).to_have_count(1)
        expect(page.locator(".bottom-nav")).to_have_count(1)
        expect(page.locator(".now-playing-bar")).to_contain_text("Fixture")
        assert page.evaluate("window.streams.length === 1")
    if interface == "modern":
        page.set_viewport_size({"width": 320, "height": 844})
        controls = page.locator(".now-playing-controls-row button")
        expect(controls).to_have_count(7)
        assert controls.evaluate_all("buttons => new Set(buttons.map(b => b.offsetTop)).size === 1")


def test_preview_sections_and_recovery(page, browser):
    choose_preview(page)
    expect(page.locator(".settings-section")).to_have_count(8)
    page.set_viewport_size({"width": 375, "height": 750})
    expect(page.locator(".interface-picker")).to_be_visible()
    assert page.evaluate("document.body.scrollWidth <= innerWidth")
    switch(page, "classic")
    switch(page, "modern")

    recovery = browser.new_context(
        java_script_enabled=False,
        ignore_https_errors=True,
        storage_state=page.context.storage_state(),
    )
    try:
        other = recovery.new_page()
        other.goto(f"{PI_URL}/interface")
        other.locator("button").click()
        expect(other.locator("html")).to_have_attribute("data-interface", "classic")
        goto_hydrated(page, "/settings#settings-updates", timeout=60000)
        expect(page.locator("#settings-updates")).to_be_visible()
        expect(page.locator("html")).to_have_attribute("data-interface", "modern")
    finally:
        recovery.close()


@pytest.mark.parametrize("interface", ["classic", "modern"])
def test_direct_game_link_uses_one_recommendation_snapshot(page, interface):
    if interface == "modern":
        choose_preview(page)
    goto_hydrated(page, "/", timeout=60000)
    game = page.locator(".home-feed .hero-card").first
    if not game.count():
        system = page.locator("a.system-card").first
        if not system.count():
            pytest.skip("Requires at least one game in the library")
        system.click()
        game = page.locator(".rom-list a[href^='/games/'], .scoped-games a[href^='/games/']").first
    expect(game).to_be_visible(timeout=15000)
    requests = []
    page.on("request", lambda request: requests.append(request.url))
    goto_hydrated(page, game.get_attribute("href"), timeout=60000)
    expect(page.locator(".game-launch-row")).to_be_visible()
    expect(page.locator(".game-info-table")).to_be_visible()
    page.locator('.nav-tab[href="/favorites"]').click()
    expect(page.locator(".favorites-page")).to_be_visible()
    assert not any("/sfn/get_related_games" in url for url in requests)


def test_modern_home_controls(page):
    choose_preview(page)
    page.locator('.nav-tab[href="/"]').click()
    order = page.locator(".system-order button")
    expect(order).to_have_count(3)
    expect(order.first).to_have_attribute("aria-pressed", "true")
    order.last.click()
    expect(order.last).to_have_attribute("aria-pressed", "true", timeout=30000)
    page.reload(wait_until="domcontentloaded")
    wait_hydrated(page, timeout=60000)
    expect(order.last).to_have_attribute("aria-pressed", "true", timeout=30000)
    page.locator('.nav-tab[href="/favorites"]').click()
    expect(page.locator(".favorites-page")).to_be_visible()
    page.locator('.nav-tab[href="/"]').click()
    expect(order.last).to_have_attribute("aria-pressed", "true", timeout=30000)
    order.first.click()
    expect(order.first).to_have_attribute("aria-pressed", "true")
    expect(page).to_have_url(f"{PI_URL}/")
    assert page.evaluate("localStorage.getItem('replay_home_system_order')") is None
    cards = page.locator(".home-library .system-card").evaluate_all("""els =>
        els.map(el => [el.classList.contains('empty'), el.querySelector('.system-card-name').textContent])
    """)
    assert cards == sorted(cards, key=lambda item: (item[0], item[1].lower()))
    for width in (1536, 390):
        page.set_viewport_size({"width": width, "height": 900})
        assert page.evaluate("document.body.scrollWidth <= innerWidth")
    # Small fixture libraries may fit in one row.
    shelf = page.locator(".game-shelf:has(.shelf-next:enabled)").first
    if shelf.count():
        shelf.locator(".shelf-next").click()
        expect(shelf.locator(".shelf-prev")).to_be_enabled()
        shelf.locator(".shelf-prev").click()
        expect(shelf.locator(".shelf-prev")).to_be_disabled()


def test_modern_settings_overview_and_search(page):
    choose_preview(page)
    goto_hydrated(page, "/settings", timeout=60000)
    expect(page.locator(".settings-views")).to_have_count(0)
    expect(page.locator('#settings-library-games a[href="/settings/github"]')).to_have_count(1)
    expect(page.locator("#settings-access .analytics-section")).to_have_count(1)
    expect(page.locator("#settings-replayos .menu-item")).to_have_count(2)
    expect(page.locator(".wifi-shortcut")).to_have_count(0)
    expect(page.locator(".settings-overview .settings-section")).to_have_count(8)
    expect(page.locator(".settings-sidebar")).to_have_count(0)
    page.reload(wait_until="domcontentloaded")
    wait_hydrated(page, timeout=60000)
    expect(page.locator(".settings-overview .settings-section")).to_have_count(8)
    for width in (1536, 900, 768, 390, 320):
        page.set_viewport_size({"width": width, "height": 900})
        expect(page.locator(".nav-tab img.nav-icon")).to_have_count(4)
        nav = page.locator(".bottom-nav")
        box = nav.bounding_box()
        if width < 900:
            assert 0 < box["x"] and box["x"] + box["width"] < width
            assert 0 < 900 - box["y"] - box["height"] < 50
            assert nav.evaluate("el => parseFloat(getComputedStyle(el).borderRadius) >= el.offsetHeight / 2")
        else:
            assert box["y"] < 80
        assert page.evaluate("document.body.scrollWidth <= innerWidth")
    search = page.locator(".settings-find")
    search.fill("wifi")
    expect(page.locator("#settings-device-network")).to_be_visible()
    expect(page.locator(".settings-section")).to_have_count(1)
    search.fill("no-such-setting")
    expect(page.locator(".settings-overview [role=status]")).to_be_visible()
    page.locator(".modern-insiders").click()
    expect(search).to_have_value("")
    expect(page.locator("#settings-insiders")).to_be_in_viewport()
    expect(page.locator(".settings-section")).to_have_count(8)


def test_modern_update_shortcut(page):
    page.add_init_script("""{
        const Original = window.EventSource;
        window.EventSource = class extends Original {
            constructor(url, ...args) {
                super(url, ...args);
                if (url === '/sse/events') window.events = this;
            }
        };
    }""")
    choose_preview(page)
    page.locator('.nav-tab[href="/settings"]').click()
    expect(page.locator(".settings-overview")).to_be_visible()
    page.wait_for_function("window.events?.readyState === 1")
    page.evaluate("""() => {
        const installable = {
            version: "9.9.9", tag: "v9.9.9", prerelease: false,
            release_notes_url: "https://example.org", published_at: "",
            binary_size: 1, site_size: 1
        };
        window.events.dispatchEvent(new MessageEvent('message', {
            data: JSON.stringify({stream: "config", payload: {
                type: "UpdatesChecked", updates: {installable}
            }})
        }));
    }""")
    notice = page.locator(".update-notice-banner")
    expect(notice).to_have_count(1)
    expect(page.locator(".settings-shortcuts")).to_contain_text("9.9.9")
    notice.click()
    expect(page.locator("#settings-updates .update-banner")).to_be_visible()
    expect(page.locator("#settings-updates")).to_be_in_viewport()


@pytest.mark.parametrize("interface", ["classic", "modern"])
def test_saved_search_discovery(page, interface):
    choose_preview(page)
    if interface == "classic":
        switch(page, "classic")
    home = page.locator('.nav-tab[href="/"]')
    settings = page.locator('.nav-tab[href="/settings"]')
    link = page.locator(".saved-searches .discover-link")
    name = page.locator(".search-name")
    save = page.locator(".save-search")
    query = page.locator(".search-page-input")
    home.click()
    expect(page.locator(".systems-grid")).to_be_visible()
    expect(page.locator(".saved-searches")).to_have_count(0)

    path = "/search?q=Example%20%26%20Test&multiplayer=true&min_rating=4&min_year=1991&max_year=1995"
    goto_hydrated(page, path, timeout=60000)
    save.click()
    assert "Example & Test" in name.input_value()
    assert "1991–1995" in name.input_value()
    name.fill("Cabinet night")
    save.click()
    expect(name).to_have_count(0)
    home.click()
    expect(link).to_have_text("Cabinet night")
    page.reload(wait_until="domcontentloaded")
    wait_hydrated(page, timeout=60000)
    expect(link).to_have_attribute("href", path)
    link.click()
    expect(query).to_have_value("Example & Test")
    expect(page.locator("button.filter-chip-active").first).to_be_visible()
    settings.click()
    page.locator('a[href="/settings/searches"]').click()
    page.locator(".saved-row a").nth(1).click()
    expect(name).to_have_value("Cabinet night")
    name.fill("Co-op picks")
    query.fill("Puzzle")
    save.click()
    expect(name).to_have_count(0)
    home.click()
    expect(link).to_have_text("Co-op picks")
    expect(link).to_have_attribute("href", path.replace("Example%20%26%20Test", "Puzzle"))
    page.locator('.nav-tab[href="/search"]').click()
    expect(link).to_have_text("Co-op picks")
    link.click()
    expect(query).to_have_value("Puzzle")
    expect(link).to_have_count(0)
    page.locator(".search-reset").click()
    page.locator(".saved-searches .section-link").click()
    page.locator(".delete-search").click()
    expect(page.locator(".saved-row span")).to_be_visible()
    page.locator(".delete-search").click()
    expect(page.locator(".saved-search-settings .saved-row")).to_have_count(0)
    expect(page.locator(".saved-search-settings a")).to_be_visible()
    home.click()
    expect(page.locator(".systems-grid")).to_be_visible()
    expect(page.locator(".saved-searches")).to_have_count(0)


def test_save_slot_preference(page):
    choose_preview(page)
    toggle = page.locator(".save-slot-preference input")
    expect(toggle).to_be_checked()
    toggle.uncheck()
    page.reload(wait_until="domcontentloaded")
    wait_hydrated(page, timeout=60000)
    expect(toggle).not_to_be_checked()
    toggle.check()
    expect(toggle).to_be_checked()


def test_modern_favourites_views_and_preview(page):
    choose_preview(page)
    page.locator('.nav-tab[href="/favorites"]').click()
    expect(page.locator(".favorites-page")).to_be_visible()
    page.locator(".favorites-collection, .favorites-page .empty-state").first.wait_for()
    if not page.locator(".favorites-collection").count():
        pytest.skip("Requires a favourite")
    expect(page.locator(".favorites-featured .featured-game .hero-card")).to_be_visible()
    expect(page.locator(".favorites-stats")).to_have_count(0)
    summary = page.locator(".favorites-collection .fav-filter-count")
    expect(summary).to_contain_text("Systems")
    tabs = page.locator(".collection-views button")
    tabs.nth(1).click()
    expect(page.locator(".fav-group-title").first).to_be_visible()
    search = page.locator(".fav-filter-input")
    search.fill("no-such-favourite-8439")
    expect(summary).to_contain_text("0 /")
    expect(page.locator(".fav-item")).to_have_count(0)
    search.fill("")
    expect(page.locator(".fav-item").first).to_be_visible()
    if tabs.count() == 3:
        tabs.last.click()
        expect(page.locator(".fav-group .fav-system").first).to_be_visible()
    tabs.first.click()
    expect(page.locator(".fav-list .fav-item").first).to_be_visible()
    toggle = page.locator(".organize-toggle")
    toggle.click()
    choices = page.locator(".group-choices")
    choices.first.locator("button").nth(1).click()
    choices.last.locator("button").nth(1).click()
    expect(page.locator(".organize-preview-tree > div").first).to_be_visible()
    for width in (1536, 390, 320):
        page.set_viewport_size({"width": width, "height": 930})
        assert page.evaluate("document.body.scrollWidth <= innerWidth")
    toggle.click()
    expect(toggle).to_have_attribute("aria-expanded", "false")


def test_scoped_search_and_old_links(page):
    goto_hydrated(page, "/developer/Capcom?system=nintendo_nes&coop=true", timeout=60000)
    expect(page.locator(".search-scope .filter-chip-active")).to_have_count(2)
    assert "/search?" in page.url and "developer=Capcom" in page.url and "coop=true" in page.url
    goto_hydrated(page, "/board/cps2", timeout=60000)
    expect(page.locator(".search-scope")).to_contain_text("CPS-2")
    page.locator(".search-scope .filter-chip-active").click()
    expect(page.locator(".search-empty-panel")).to_be_visible()
    page.locator(".choose-systems").click()
    system = page.locator(".system-picker label").first
    if not system.count():
        pytest.skip("Requires a system with games")
    system.click()
    expect(page.locator(".scoped-games .game-list-item").first).to_be_visible()
    page.locator(".choose-systems").click()
    page.reload(wait_until="domcontentloaded")
    wait_hydrated(page, timeout=60000)
    expect(page.locator(".search-scope .filter-chip-active")).to_have_count(1)
    page.locator(".search-reset").click()
    expect(page.locator(".search-empty-panel")).to_be_visible()


def test_empty_search_limits_shortcuts_and_keeps_full_manager(page):
    choose_preview(page)
    page.locator('.nav-tab[href="/search"]').click()
    query = page.locator(".search-page-input")
    for index in range(6):
        query.fill(f"Series {index}")
        page.locator(".save-search").click()
        page.locator(".search-name").fill(f"Collection {index}")
        page.locator(".save-search").click()
        expect(page.locator(".search-name")).to_have_count(0)
        page.locator(".search-reset").click()
    links = page.locator(".saved-searches .discover-link")
    expect(links).to_have_text([f"Collection {index}" for index in range(5, 0, -1)])
    links.first.click()
    expect(query).to_have_value("Series 5")
    page.locator(".search-reset").click()
    links.first.click()
    expect(query).to_have_value("Series 5")
    page.locator(".search-reset").click()
    page.locator(".saved-searches .section-link").click()
    expect(page.locator(".saved-row")).to_have_count(6)


def test_modern_collection_navigation_and_offline_info(page):
    choose_preview(page)
    requests = []
    page.on("request", lambda request: requests.append(request.url))
    goto_hydrated(page, "/games/nintendo_nes?min_year=1985", timeout=60000)
    header = page.locator(".collection-header")
    expect(header.locator("h1")).to_contain_text("NES")
    expect(header.locator(".collection-counts")).to_be_visible(timeout=15000)
    assert parse_qs(urlsplit(page.url).query)["min_year"] == ["1985"]
    expect(page.locator(".random-game-btn")).to_be_visible()
    page.set_viewport_size({"width": 375, "height": 820})
    expect(header.locator("p")).to_be_hidden()
    toggle = page.locator(".collection-filters")
    expect(toggle).to_be_visible()
    toggle.click()
    expect(page.locator(".search-filters")).to_be_visible()
    chip = page.locator(".search-filters button").first
    chip.click()
    toggle.click()
    expect(chip).to_be_visible()
    expect(header).to_be_visible()
    header.locator(".collection-about button").click()
    expect(header.locator("p")).to_be_visible()
    assert not any("wikipedia.org" in url for url in requests)
    page.locator(".search-reset").click()
    expect(header).to_have_count(0)
    goto_hydrated(page, "/search?developer=Capcom", timeout=60000)
    expect(header.locator("h1")).to_have_text("Capcom")
    expect(header.locator(".collection-about")).to_be_visible()
    page.locator(".choose-systems").click()
    system = page.locator(".system-picker label").first
    if system.count():
        system.click()
        expect(header).to_have_count(0)
        system.click()
        expect(header.locator("h1")).to_have_text("Capcom")
    goto_hydrated(page, "/search?board=cps2", timeout=60000)
    expect(header.locator("h1")).to_contain_text("CPS-2")
    goto_hydrated(page, "/settings", timeout=60000)
    switch(page, "classic")
    goto_hydrated(page, "/games/nintendo_nes", timeout=60000)
    expect(page.locator(".system-rom-view")).to_be_visible()
    expect(header).to_have_count(0)


@pytest.mark.skipif(not CONTAINER, reason="Changes a fixture favourite")
def test_modern_collection_favourite_count(page, seeded_game):
    choose_preview(page)
    goto_hydrated(page, f"/search?system={seeded_game['system']}", timeout=60000)
    counts = page.locator(".collection-counts span").nth(1)
    expect(counts).to_have_text("0 favorites")
    page.locator(".scoped-games .rom-fav-btn").first.click()
    expect(counts).to_have_text("1 favorites", timeout=10000)


def test_modern_search_periods_and_defaults(page):
    choose_preview(page)
    preference = page.locator(".search-preference input")
    expect(preference).not_to_be_checked()
    page.locator('a[href="/settings/searches"]').click()
    page.locator(".saved-search-settings a").click()
    year = page.locator(".year-filter")
    year.click()
    editor = page.locator(".year-editor")
    editor.get_by_text("1990s").click()
    expect(year).to_contain_text("1990s")
    expect(page).to_have_url(f"{PI_URL}/search?min_year=1990&max_year=1999")
    year.click()
    fields = editor.locator("input")
    fields.first.fill("2001")
    apply = editor.locator("button[type=submit]")
    expect(apply).to_be_disabled()
    fields.first.fill("1988")
    fields.last.fill("1993")
    apply.click()
    expect(year).to_contain_text("1988–1993")
    page.locator(".save-search").click()
    expect(page.locator(".search-name")).to_have_value("📼 1988–1993")
    page.locator(".save-search").click()
    page.locator(".search-reset").click()
    page.locator(".search-page-input").fill("Puzzle")
    page.locator(".save-search").click()
    page.locator(".save-search").click()
    page.locator('.nav-tab[href="/settings"]').click()
    preference.check()
    page.locator('.nav-tab[href="/search"]').click()
    active = page.locator('.search-filters button[aria-pressed="true"]')
    expect(active).to_have_count(4)
    active.first.click()
    expect(active).to_have_count(3)
    page.locator('.nav-tab[href="/"]').click()
    page.locator(".saved-searches .discover-link").first.click()
    expect(page.locator(".search-page-input")).to_have_value("Puzzle")
    expect(active).to_have_count(0)
    page.reload(wait_until="domcontentloaded")
    wait_hydrated(page, timeout=60000)
    expect(active).to_have_count(0)
