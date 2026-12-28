"""Browse directly launched Native Games and ScummVM archives."""

import pytest
from playwright.sync_api import expect

from conftest import (
    CONTAINER,
    goto_hydrated,
    reset_library,
    restart_app_and_scan,
    seed_rom,
)


@pytest.fixture()
def native_library():
    if not CONTAINER:
        pytest.skip("Requires disposable container storage")
    reset_library()
    try:
        seed_rom("native_games/Ports", "Game Maker.zgm")
        seed_rom("native_games/Ports", "Test Duke.ZDKN")
        seed_rom("native_games", "scumm_monkey.zsvm")
        seed_rom("native_games", "Alone in the Dark - Derceto Redux.zaitd")
        seed_rom("native_games", "hidden.zip")
        seed_rom("scummvm", "another.zsvm")
        seed_rom("scummvm", "MONKEY.zsvm")
        restart_app_and_scan(expect_systems=("scummvm", "native_games"))
        yield
    finally:
        reset_library()
        restart_app_and_scan(expect_systems=())


def test_native_formats_and_archive_detail(page, native_library):
    goto_hydrated(page, "/search?system=native_games")
    expect(page.locator('a[href*="/games/native_games/"]')).to_have_count(4)
    expect(page.locator('a[href$="Redux.zaitd"]')).to_have_count(1)
    expect(page.locator('a[href$="Duke.ZDKN"]')).to_have_count(1)
    icon = page.locator('img[src$="/native_games.png"]').first
    expect(icon).to_have_js_property("complete", True)
    assert icon.evaluate("(img) => img.naturalWidth") > 0

    page.evaluate("window.nativeNavigation = true")
    monkey = page.locator('a[href$="scumm_monkey.zsvm"]')
    expect(monkey).to_contain_text("The Secret of Monkey Island")
    monkey.click()
    expect(page.get_by_text("Renaming a ScummVM archive")).to_be_visible()
    assert page.evaluate("window.nativeNavigation === true")
    page.go_back()
    page.locator('a[href$="Maker.zgm"]').click()
    expect(page.get_by_text("/roms/native_games/Ports/Game Maker.zgm")).to_be_visible()

    goto_hydrated(page, "/search?system=scummvm")
    expect(page.locator('a[href$="another.zsvm"]')).to_have_count(1)
    expect(page.locator('a[href$="MONKEY.zsvm"]')).to_contain_text("The Secret of Monkey Island")
