"""Read-only checks for a loaded multidisc game on the fixture or an opt-in device."""

import os

import pytest
from playwright.sync_api import expect

from conftest import CONTAINER, open_authenticated


@pytest.mark.skipif(
    not CONTAINER and not os.environ.get("ACTIVE_MULTIDISC_GAME"),
    reason="requires an already loaded multidisc game",
)
def test_more_panel_has_save_states_without_disc_management(page, running_game):
    requests = []
    page.on("request", lambda request: requests.append(request.url))
    open_authenticated(page, "/")

    # Keep the read-only disc indicator, but no disc-changing controls.
    expect(page.locator(".now-playing-bar-disc")).to_be_visible(timeout=30000)
    page.locator(".now-playing-control-more").click()
    panel = page.locator(".now-playing-more-panel")
    expect(panel.locator(".save-states-step-group")).to_be_visible()
    expect(panel.locator(".compact-controls-panel")).to_have_count(1)
    expect(panel.locator(".media-actions")).to_have_count(0)
    page.locator(".now-playing-control-more").click()
    expect(panel).to_have_count(0)
    assert not any("replay_media" in url for url in requests)
