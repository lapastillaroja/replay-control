"""Persist the message duration on the fixture or an opt-in device without sending a message."""

import os

import pytest
from playwright.sync_api import expect

from conftest import CONTAINER, open_authenticated

pytestmark = [pytest.mark.usefixtures("connected_replayos"), pytest.mark.skipif(
    not CONTAINER and not os.environ.get("REPLAYOS_MESSAGE_DURATION_TEST"),
    reason="requires an authenticated RePlayOS device",
)]


def test_duration_change_persists_without_sending(page):
    open_authenticated(page, "/settings/replayos")
    duration = page.locator(".replayos-duration-select")
    expect(duration).to_be_visible(timeout=30000)
    previous = duration.input_value()
    chosen = "10" if previous != "10" else "5"
    changed = False

    try:
        with page.expect_response(
            lambda response: "/sfn/save_replayos_message_duration" in response.url
        ) as save:
            duration.select_option(chosen)
        assert save.value.ok
        changed = True
        expect(duration).to_be_enabled()
        open_authenticated(page, "/settings/replayos")
        expect(page.locator(".replayos-duration-select")).to_have_value(chosen)
    finally:
        if changed:
            open_authenticated(page, "/settings/replayos")
            duration = page.locator(".replayos-duration-select")
            expect(duration).to_be_visible(timeout=30000)
            with page.expect_response(
                lambda response: "/sfn/save_replayos_message_duration" in response.url
            ) as restore:
                duration.select_option(previous)
            assert restore.value.ok


def test_duration_save_failure_restores_previous_choice(page):
    save_requests = []

    def intercept(route):
        if "/sfn/save_replayos_message_duration" in route.request.url:
            save_requests.append(route.request.post_data)
            route.fulfill(status=500, content_type="text/plain", body="Test save failure")
        else:
            route.continue_()

    page.route("**/sfn/**", intercept)
    open_authenticated(page, "/settings/replayos")

    duration = page.locator(".replayos-duration-select")
    expect(duration).to_be_visible(timeout=30000)
    previous = duration.input_value()
    duration.select_option("10" if previous != "10" else "5")

    expect(page.get_by_text("Could not save the message duration.", exact=False)).to_be_visible()
    expect(duration).to_have_value(previous)
    assert len(save_requests) == 1
    assert "duration_secs" in save_requests[0]
