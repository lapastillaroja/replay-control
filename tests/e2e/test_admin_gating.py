"""
End-to-end coverage for the auth guard's role gating.

The container normally boots in standalone mode. To exercise the real gating this
module relaunches the app with a RePlayOS marker at `/opt/replay` and first setup
completed, then asserts the middleware's decisions for an unauthenticated
caller:

  - admin/default server fns reject anonymous with 401
  - the guard lets public server fns through (not 401)
  - admin/browsing pages redirect anonymous callers to /login
  - static/health endpoints stay open

The connected_replayos fixture sets a test code and password and restores
standalone on teardown.
"""

import base64

import pytest
from playwright.sync_api import expect

from conftest import (
    ADMIN_PW,
    CONTAINER,
    PI_URL,
    goto_hydrated,
    http_status,
    post_sfn,
    wait_hydrated,
)

pytestmark = [
    pytest.mark.usefixtures("connected_replayos"),
    pytest.mark.skipif(not CONTAINER, reason="Requires the RePlayOS container fixture"),
]


def test_admin_server_fn_rejects_anonymous():
    # Non-public server fn + anonymous caller -> guard returns 401 (fail-closed).
    # A 401 here also confirms the instance is in RePlayOS host (standalone would
    # bypass the guard and return 200).
    assert post_sfn("clear_images") == 401


def test_unknown_server_fn_is_fail_closed_for_anonymous():
    # An unclassified /sfn path defaults to Admin, so anonymous gets 401, not 404.
    assert post_sfn("definitely_not_a_real_server_fn") == 401


def test_guard_lets_public_server_fn_through():
    # The guard classifies by normalized name: a public fn (get_auth_status) is
    # NOT blocked with 401, unlike an admin fn. It passes through to Leptos,
    # which returns 400 here only because the real handler is registered at a
    # hashed route, not this normalized snake path. The point under test is the
    # guard's decision (not 401), not Leptos routing.
    status = post_sfn("get_auth_status")
    assert status != 401, f"public server fn must not be blocked by the guard, got {status}"
    assert status in (200, 400), f"unexpected status for public server fn: {status}"


def test_admin_page_redirects_anonymous_to_login():
    status, location = http_status("/settings/access")
    assert status in (302, 303, 307), f"expected redirect, got {status}"
    assert "/login" in location, f"admin page should redirect to /login, got {location!r}"


def test_browsing_page_redirects_anonymous_to_login():
    status, location = http_status("/")
    assert status in (302, 303, 307), f"expected redirect, got {status}"
    assert "/login" in location, f"browsing page should redirect anonymous to /login, got {location!r}"


def test_health_endpoint_stays_open():
    status, _ = http_status("/api/version")
    assert status == 200


@pytest.mark.parametrize("device", ["desktop", "iPhone", "iPad"])
def test_home_screen_icon_is_public(page, device):
    if device != "desktop":
        page.set_extra_http_headers({"User-Agent": f"Mozilla/5.0 ({device}) AppleWebKit/605.1.15 Mobile/15E148"})
    goto_hydrated(page, "/login", timeout=60000)
    icon = page.locator('link[rel="apple-touch-icon"]')
    expect(icon).to_have_attribute("sizes", "180x180")
    response = page.request.get(f"{PI_URL}/apple-touch-icon.png", max_redirects=0)
    assert response.status == 200
    assert response.headers["content-type"] == "image/png"
    if device == "desktop":
        expect(icon).to_have_attribute("href", "/apple-touch-icon.png")
    else:
        prefix, data = icon.get_attribute("href").split(",", 1)
        assert prefix == "data:image/png;base64"
        assert base64.b64decode(data, validate=True) == response.body()
    assert icon.evaluate("""async link => {
        const image = new Image();
        image.src = link.href;
        await image.decode();
        return image.naturalWidth === 180 && image.naturalHeight === 180;
    }""")


def test_login_mascot_has_transparent_background(page):
    goto_hydrated(page, "/login", timeout=60000)
    mascot = page.locator(".login-character")
    expect(mascot).to_be_visible()
    assert mascot.evaluate("""async image => {
        await image.decode();
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = 32;
        const context = canvas.getContext("2d");
        context.drawImage(image, 0, 0, 32, 32);
        const { data, width } = context.getImageData(0, 0, canvas.width, canvas.height);
        const alpha = (x, y) => data[4 * (y * width + x) + 3];
        return alpha(16, 16) > 240 && alpha(2, 2) === 0 && alpha(29, 2) === 0;
    }""")


# ── Positive login path (needs python3 + a known root password) ───────────


@pytest.mark.parametrize("field,credential", [
    ("#login-net-control-code", "123456"),
    ("#login-admin-password", ADMIN_PW),
], ids=["user", "admin"])
def test_login_returns_directly_to_requested_search(page, field, credential):
    path = "/search?system=nintendo_nes"
    goto_hydrated(page, path, timeout=60000)
    assert "/login?" in page.url
    destinations = []

    def record_navigation(request):
        if request.is_navigation_request():
            destinations.append(request.url)

    page.on("request", record_navigation)
    page.fill(field, credential)
    page.press(field, "Enter")
    page.wait_for_url(f"{PI_URL}{path}", timeout=60000)
    wait_hydrated(page, timeout=60000)
    expect(page.locator(".game-list-row-link").first).to_be_visible()
    assert destinations == [f"{PI_URL}{path}"]


def test_admin_login_with_wrong_password_is_rejected(page):
    goto_hydrated(page, "/login")
    page.fill("#login-admin-password", "definitely-the-wrong-password")
    page.get_by_role("button", name="Sign in as admin").click()
    # An inline error appears and we stay on /login (no session granted).
    expect(page.locator(".login-field-error")).to_be_visible(timeout=10000)
    assert "/login" in page.url
