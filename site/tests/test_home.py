"""Run with pytest and Playwright after building the Hugo site."""

import re
from pathlib import Path
from urllib.parse import urlsplit

import pytest
from playwright.sync_api import expect, sync_playwright


@pytest.fixture(scope="module")
def browser():
    with sync_playwright() as playwright:
        instance = playwright.chromium.launch()
        yield instance
        instance.close()


@pytest.mark.parametrize(
    "locale,language,width",
    [("es-MX", "es", 390), ("ja-JP", "ja", 1440), ("fr-FR", "en", 320)],
)
def test_home_language(browser, locale, language, width):
    public = Path(__file__).resolve().parents[1] / "public"
    page = browser.new_page(locale=locale, viewport={"width": width, "height": 900})
    page.set_default_timeout(5000)
    # Use the generated base URL so both custom-domain and project builds work.
    html = (public / "index.html").read_text()
    base = re.search(r'<base href="?([^" >]+)', html)[1]

    def serve(route):
        url = route.request.url
        if not url.startswith(base):
            return route.abort()
        path = public / urlsplit(url[len(base) :]).path
        if path.is_dir():
            path /= "index.html"
        route.fulfill(path=path)

    page.route("**/*", serve)
    page.goto(base + "#preview", wait_until="commit")
    active = page.locator(".languages [aria-current]")
    expect(active).to_have_attribute("lang", language)
    assert page.url.endswith("#preview")
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    install = page.locator(".btn.fire").evaluate("link => link.href")
    assert install == base + "docs/features/installation/"
    expect(page.locator("#support")).to_contain_text("Neti Control")

    page.locator('.languages [lang="en"]').click()
    expect(page).to_have_url(base + "#preview")
    page.reload()
    expect(active).to_have_attribute("lang", "en")
    page.locator('.languages [lang="ja"]').click()
    expect(page).to_have_url(base + "ja/#preview")
    page.goto(base, wait_until="commit")
    expect(active).to_have_attribute("lang", "ja")
    page.goto(base + "es/")
    expect(active).to_have_attribute("lang", "es")
    page.close()
