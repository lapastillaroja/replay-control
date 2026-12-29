"""Shared browser journeys and the browser interface choice."""

import time
from urllib.parse import parse_qs, urlsplit

import pytest
from playwright.sync_api import expect

from conftest import CONTAINER, PI_URL, goto_hydrated, open_authenticated, wait_hydrated


def switch(page, interface):
    button = page.locator(f'button:has([data-layout="{interface}"])')
    expect(button).to_be_enabled()
    original = page.url
    with page.expect_navigation(wait_until="domcontentloaded", timeout=60000):
        button.click()
    wait_hydrated(page, timeout=60000)
    expect(page).to_have_url(original)
    expect(page.locator("html")).to_have_attribute("data-interface", interface)


def open_modern(page):
    goto_hydrated(page, "/settings?section=settings-appearance", timeout=60000)
    expect(page.locator(".interface-picker")).to_be_visible()
    expect(page.locator("html")).to_have_attribute("data-interface", "modern")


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
        open_modern(page)
    else:
        open_modern(page)
        switch(page, "classic")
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
    if interface == "modern":
        page.set_viewport_size({"width": 3200, "height": 1200})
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
            assert page.locator(".page").evaluate("""page => {
                const rect = page.getBoundingClientRect();
                const css = getComputedStyle(page);
                const logo = document.querySelector('.modern-header .app-title-link').getBoundingClientRect();
                const settings = document.querySelector('.modern-header .nav-tab:last-child').getBoundingClientRect();
                return Math.abs(logo.left - rect.left - parseFloat(css.paddingLeft)) < 1
                    && Math.abs(settings.right - rect.right + parseFloat(css.paddingRight)) < 1;
            }"""), path
    if interface == "modern":
        page.set_viewport_size({"width": 320, "height": 844})
        controls = page.locator(".now-playing-controls-row button")
        expect(controls).to_have_count(7)
        assert controls.evaluate_all("buttons => new Set(buttons.map(b => b.offsetTop)).size === 1")


def test_interface_sections_and_recovery(page, browser):
    open_modern(page)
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
@pytest.mark.usefixtures("modern_library")
def test_direct_game_link_uses_one_recommendation_snapshot(page, interface):
    open_modern(page)
    if interface == "classic":
        switch(page, "classic")
    goto_hydrated(page, "/", timeout=60000)
    game = page.locator(".home-feed .hero-card").first
    if not game.count():
        system = page.locator("a.system-card").first
        if not CONTAINER and not system.count():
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


@pytest.mark.usefixtures("modern_library")
def test_modern_home_controls(page):
    open_modern(page)
    page.locator('.nav-tab[href="/"]').click()
    expect(page.locator(".home-page a[href^='#home-']")).to_have_count(0)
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
    open_modern(page)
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
            assert 0 < 900 - box["y"] - box["height"] <= 8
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
    expect(page.locator(".modern-insiders")).to_have_count(0)
    search.fill("")
    expect(search).to_have_value("")
    expect(page.locator("#settings-insiders")).to_be_visible()
    expect(page.locator('#settings-insiders a[href="https://www.patreon.com/cw/ReplayControl"]')).to_be_visible()
    expect(page.locator("#settings-insiders .insider-benefits")).to_have_attribute(
        "href", "https://replaycontrol.com/#insiders"
    )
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
    open_modern(page)
    page.locator('.nav-tab[href="/settings"]').click()
    expect(page.locator(".settings-overview")).to_be_visible()
    page.wait_for_function("window.events?.readyState === 1")
    page.evaluate("""() => {
        const installable = {
            version: "9.9.9", tag: "v9.9.9", prerelease: false,
            release_notes_url: "https://example.org", published_at: "",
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


def test_save_slot_preference(page):
    open_modern(page)
    toggle = page.locator(".save-slot-preference input")
    expect(toggle).to_be_checked()
    toggle.uncheck()
    page.reload(wait_until="domcontentloaded")
    wait_hydrated(page, timeout=60000)
    expect(toggle).not_to_be_checked()
    toggle.check()
    expect(toggle).to_be_checked()


@pytest.mark.usefixtures("modern_library")
def test_modern_favourites_views_and_preview(page):
    open_modern(page)
    page.locator('.nav-tab[href="/favorites"]').click()
    expect(page.locator(".favorites-page")).to_be_visible()
    page.locator(".favorites-collection, .favorites-page .empty-state").first.wait_for()
    if not CONTAINER and not page.locator(".favorites-collection").count():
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
    page.set_viewport_size({"width": 390, "height": 844})
    toggle = page.locator(".organize-toggle")
    featured = page.locator(".favorites-featured").bounding_box()
    organizer = toggle.bounding_box()
    assert featured["y"] + featured["height"] <= organizer["y"]
    assert organizer["y"] + organizer["height"] <= page.locator(".favorites-collection").bounding_box()["y"]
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


@pytest.mark.usefixtures("modern_library")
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
    if not CONTAINER and not system.count():
        pytest.skip("Requires a system with games")
    system.click()
    expect(page.locator(".scoped-games .game-list-item").first).to_be_visible()
    page.locator(".choose-systems").click()
    page.reload(wait_until="domcontentloaded")
    wait_hydrated(page, timeout=60000)
    expect(page.locator(".search-scope .filter-chip-active")).to_have_count(1)
    page.locator(".search-reset").click()
    expect(page.locator(".search-empty-panel")).to_be_visible()


def test_modern_collection_navigation_and_offline_info(page):
    open_modern(page)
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


@pytest.mark.usefixtures("modern_library")
def test_modern_card_scale_with_large_text(page):
    page.set_viewport_size({"width": 1920, "height": 1080})
    goto_hydrated(page, "/favorites", timeout=60000)
    featured = page.locator(".featured-game").first
    if not CONTAINER and not featured.count():
        pytest.skip("Requires a favourite")
    art = featured.locator(".hero-thumb, .hero-thumb-placeholder")
    normal = page.locator(".scroll-card-thumb, .scroll-card-thumb-placeholder").first
    for large in (False, True):
        page.evaluate("large => document.documentElement.classList.toggle('font-large', large)", large)
        for width in (1920, 3840):
            page.set_viewport_size({"width": width, "height": 1080})
            cover = art.bounding_box()
            assert cover["width"] <= 308 and cover["height"] <= 336
            if normal.count():
                regular = normal.bounding_box()
                assert regular["width"] <= 176
                assert cover["height"] == pytest.approx(regular["height"] * 1.75, abs=1)
        for width in (320, 390, 700, 1440, 1920):
            page.set_viewport_size({"width": width, "height": 1080})
            assert featured.evaluate("el => el.scrollWidth <= el.clientWidth")
            assert featured.locator(".featured-actions").evaluate_all(
                "rows => rows.every(el => el.scrollWidth <= el.clientWidth)"
            )


def test_modern_search_periods_and_defaults(page):
    open_modern(page)
    preference = page.locator(".search-preference input")
    expect(preference).not_to_be_checked()
    page.locator('#settings-library-games a[href="/playlists"]').click()
    page.locator(".pl-page a[href='/search']").click()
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
    page.locator(".search-reset").click()
    page.locator(".search-page-input").fill("Puzzle")
    page.locator('.nav-tab[href="/settings"]').click()
    preference.check()
    page.locator('.nav-tab[href="/search"]').click()
    active = page.locator('.search-filters button[aria-pressed="true"]')
    expect(active).to_have_count(4)
    active.first.click()
    expect(active).to_have_count(3)
    page.locator('.nav-tab[href="/"]').click()
    goto_hydrated(page, "/search?q=Puzzle&variants=all")
    expect(page.locator(".search-page-input")).to_have_value("Puzzle")
    expect(active).to_have_count(0)
    page.reload(wait_until="domcontentloaded")
    wait_hydrated(page, timeout=60000)
    expect(active).to_have_count(0)


@pytest.mark.parametrize("route", ["/", "/favorites"])
def test_featured_saves_fit_mobile_card(page, route, connected_replayos):
    if CONTAINER:
        open_authenticated(page, "/")
    page.set_viewport_size({"width": 390, "height": 844})
    with page.expect_response(lambda r: r.request.resource_type == "document") as document:
        goto_hydrated(page, route, timeout=60000)
    card = page.locator(".featured-game").first
    if not CONTAINER and not card.count():
        pytest.skip("Requires a recent game or favourite")
    slots = card.locator(".resume-slot")
    rendered = document.value.text().count('class="resume-slot"')
    if not CONTAINER and not rendered and not slots.count():
        pytest.skip("Requires RePlayOS with saves for the featured game")
    assert 1 <= rendered <= 3
    expect(slots).to_have_count(rendered)
    expect(slots.first).to_be_visible()
    timestamps = slots.locator("img").evaluate_all(
        'images => images.map(img => Number(new URL(img.src).searchParams.get("modified")))'
    )
    if CONTAINER:
        assert timestamps == [1700000004, 1700000003, 1700000002]
        expect(card.locator(".game-action-launch")).to_be_visible()
    assert all(timestamps)
    assert timestamps == sorted(timestamps, reverse=True)
    for width in (320, 390, 425, 480, 540, 700):
        page.set_viewport_size({"width": width, "height": 844})
        expect(slots.first).to_be_visible()
        expect(card.locator(".launch-label")).to_be_hidden()
        launch = card.locator(".game-action-launch")
        if launch.count():
            expect(launch).to_be_visible()
            edges = card.locator(".featured-actions button:visible").evaluate_all(
                """buttons => buttons.map(button => {
                    const style = getComputedStyle(button);
                    return [style.border, style.borderRadius, style.backgroundClip];
                })"""
            )
            assert all(edge == edges[0] for edge in edges)
            button = launch.bounding_box()
            assert 44 <= button["height"] <= 48
            assert abs(button["width"] - button["height"] * 4 / 3) <= 1
            for slot in card.locator(".resume-slot:visible").all():
                box = slot.bounding_box()
                assert abs(box["width"] - button["width"]) <= 1
                assert abs(box["height"] - button["height"]) <= 1
                assert abs(box["y"] - button["y"]) <= 1
        height = card.bounding_box()["height"]
        hide = page.add_style_tag(content=".featured-game .resume-slot {display:none}")
        try:
            assert height <= card.bounding_box()["height"] + 3
        finally:
            hide.evaluate("style => style.remove()")


def test_detail_shelf_controls_without_window_resize(page):
    """A recommendation shelf may mount before its container has a width."""
    if CONTAINER:
        from conftest import reset_library, restart_app_and_scan, seed_rom

        reset_library()
        for number in range(1, 10):
            seed_rom("nintendo_nes", f"Galaxy Quest {number}.nes")
        restart_app_and_scan(["nintendo_nes"])
        path = "/games/nintendo_nes/Galaxy%20Quest%201.nes"
    else:
        import os

        path = os.environ.get("SHELF_GAME_PATH")
        if not path:
            pytest.skip("Set SHELF_GAME_PATH to a game with a long series row")
    try:
        page.set_viewport_size({"width": 390, "height": 844})
        page.emulate_media(reduced_motion="reduce")
        # Simulate a delayed layout (a suspended or initially hidden parent).
        page.add_init_script("""{
            const style = document.createElement("style");
            style.id = "pending-layout";
            style.textContent = ".game-shelf {display:none !important}";
            document.addEventListener("DOMContentLoaded", () => document.head.append(style));
        }""")
        open_authenticated(page, path)
        shelf = page.locator(".game-shelf:has(.scroll-card-row > :nth-child(5))").first
        expect(shelf).to_be_attached(timeout=30000)
        page.evaluate("document.getElementById('pending-layout').remove()")
        expect(shelf).to_be_visible(timeout=30000)
        row = shelf.locator(".scroll-card-row")
        assert row.evaluate("el => el.scrollWidth > el.clientWidth")
        expect(shelf.locator(".shelf-next")).to_be_visible()
        shelf.locator(".shelf-next").click()
        expect(shelf.locator(".shelf-prev")).to_be_visible()
        shelf.locator(".shelf-prev").click()
        expect(shelf.locator(".shelf-prev")).to_be_disabled()
        previous = page.url
        shelf.locator("a").first.click()
        page.wait_for_url(lambda url: str(url) != previous)
        wait_hydrated(page, timeout=60000)
        expect(shelf.locator(".shelf-next")).to_be_visible(timeout=30000)
    finally:
        if CONTAINER:
            reset_library()
            restart_app_and_scan(expect_systems=())
