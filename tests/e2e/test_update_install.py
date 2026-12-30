"""Modern update navigation in the unpackaged browser fixture.

The package suite exercises APT and DNF, service restart and reconnection.
"""

import pytest
from playwright.sync_api import expect

from conftest import (
    CONTAINER,
    SEL_UPDATING_PAGE,
    click_check,
    click_update_now,
    goto_hydrated,
    goto_settings,
    wait_for_banner,
)

pytestmark = pytest.mark.skipif(not CONTAINER, reason="requires the unpackaged test service")


def test_direct_navigation_without_pending_update(page):
    goto_hydrated(page, "/updating")
    expect(page.locator(f"{SEL_UPDATING_PAGE} a[href='/settings']")).to_be_visible()


def test_unmanaged_build_cannot_replace_itself(clean_pi, page):
    goto_settings(page)
    click_check(page)
    wait_for_banner(page)
    click_update_now(page)
    expect(page.locator(SEL_UPDATING_PAGE)).to_contain_text(
        "Update Now requires a Replay Control package", timeout=15000
    )
    assert page.evaluate("sessionStorage.getItem('replay-control-pending-update-version')") is None
