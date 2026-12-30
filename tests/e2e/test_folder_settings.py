"""Exercise the live settings editor without sending commands to a Pi."""

import json
import time
from urllib.parse import unquote_plus

from playwright.sync_api import expect

from conftest import confirm_in_app_dialog, goto_hydrated
from test_native_games import native_library  # noqa: F401


def test_folder_editor(page, native_library):
    system = "native_games"
    filename = "Game Maker.zgm"
    path = f"/roms/{system}/Ports/{filename}"
    playing = dict(
        type="Playing", system=system, system_display="Native Games",
        filename=filename, display_name="Game Maker", started_at_unix_secs=int(time.time()),
        box_art_url=None, play_state="Playing", disc=None,
    )
    saved = {}
    writes = []
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))

    def snapshot(scope):
        return dict(
            identity=dict(system=system, game_file="/media/usb" + path),
            scope=scope, configured=scope in saved,
            overrides=[
                dict(setting=name, value=saved.get(scope) if name == "MonitorX" else None,
                     inherited=0, global_default=0)
                for name in ["MonitorX", "DisplayFilter", "AnalogFilter"]
            ],
        )

    def intercept(route):
        url = route.request.url
        if "get_active_override_configs" in url:
            route.fulfill(json={s.lower(): snapshot(s) for s in ("Game", "Folder", "System")})
        elif "save_active_override_config" in url:
            writes.append(unquote_plus(route.request.post_data))
            saved["Folder"] = 2
            route.fulfill(json="Applied")
        elif "remove_active_override_settings" in url:
            writes.append(unquote_plus(route.request.post_data))
            saved.clear()
            route.fulfill(json=True)
        else:
            route.continue_()

    page.route("**/sfn/**", intercept)
    page.add_init_script("""{
        const Original = window.EventSource;
        window.EventSource = class extends Original {
            constructor(url, ...args) {
                super(url, ...args);
                if (url === '/sse/events') window.eventsForTest = this;
            }
        };
    }""")
    goto_hydrated(page, f"/games/{system}/{filename}")
    page.wait_for_function("window.eventsForTest?.readyState === 1")
    page.evaluate("data => window.eventsForTest.dispatchEvent(new MessageEvent('message', {data}))",
                  json.dumps(dict(stream="now_playing", payload=playing)))

    def select(scope):
        page.locator(".active-game-settings-scopes").get_by_role("button", name=scope, exact=True).click()

    form = page.locator(".active-game-settings-scope-content:not([hidden])")
    select("Folder")
    expect(form.get_by_text("Display filter", exact=True)).to_be_visible()
    expect(form.get_by_text("Analog filter", exact=True)).to_be_visible()
    form.locator(".step-control").nth(1).click()
    select("System")
    select("Folder")
    expect(form.locator(".compact-control-value").first).to_have_text("+2")
    assert not writes
    form.locator(".active-game-settings-apply").click()
    expect(form.locator(".active-game-settings-remove")).to_be_visible()
    assert len(writes) == 1 and "Folder" in writes[0] and "MonitorX" in writes[0]
    assert "DisplayFilter" not in writes[0] and "AnalogFilter" not in writes[0]
    select("System")
    expect(form.locator(".active-game-settings-priority")).to_be_visible()
    select("Game")
    form.locator(".step-control").nth(1).click()
    expect(form.locator(".compact-control-value").first).to_have_text("+4")
    select("Folder")
    form.locator(".active-game-settings-remove").click()
    confirm_in_app_dialog(page, "Remove and restart")
    expect(page.get_by_text("Folder settings removed.", exact=False)).to_be_visible()
    assert len(writes) == 2 and "Folder" in writes[1]
    expect(form.locator(".active-game-settings-apply")).to_be_disabled()
    select("System")
    expect(form.locator(".active-game-settings-priority")).to_have_count(0)
    assert not errors
