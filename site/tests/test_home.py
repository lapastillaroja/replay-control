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
    expect(page.locator(".hardware img")).to_have_attribute("src", re.compile(r"/replayos-logo.png$"))
    expect(page.locator(".hero .phone img")).to_have_attribute("src", re.compile(r"/preview-detail-390.png$"))
    expect(page.locator(".hero .label")).to_contain_text("Replay Control 2.0")
    expect(page.locator("main")).not_to_contain_text(re.compile(r"1\.3\.2|Coming soon|Muy pronto|近日公開予定"))
    for img in page.locator(".hero img").all():
        img.evaluate("image => image.decode()")
    support = page.locator("#support")
    expect(support).to_contain_text("RC Insiders")
    expect(support).not_to_contain_text(re.compile(r"Neti Control|€|ユーロ|\$|USD|EUR"))
    if language == "en":
        expect(page.locator("#preview .tabs")).to_contain_text("Favorites")
        expect(support).to_contain_text("customize")
    patreon = page.locator("#support .btn")
    expect(patreon).to_have_attribute("href", "https://www.patreon.com/cw/ReplayControl")
    expect(patreon).to_contain_text(
        {"en": "Join on Patreon", "es": "Únete en Patreon", "ja": "Patreon で参加"}[language]
    )
    assert "HTTPS" not in page.locator("#insiders").text_content()
    expect(page.locator("#preview .label")).to_contain_text(
        {"en": "New in 2.0", "es": "Novedades de la versión 2.0", "ja": "2.0 の新機能"}[language]
    )
    steps = page.locator("#steps details")
    for index, screen in enumerate(("preview-games-390", "preview-discover-390", "preview-fav-390", "tour-media")):
        step = steps.nth(index)
        if not step.evaluate("step => step.open"):
            step.locator("summary").click()
        expect(page.locator("#current")).to_have_attribute("src", re.compile(rf"/{screen}\.png$"))
        page.locator("#current").evaluate("image => image.decode()")
    tabs = page.locator("#preview .tabs a")
    for tab in tabs.all():
        tab.click()
        expect(tab).to_have_attribute("aria-current", "true")
        expect(page.locator("#study")).to_have_attribute("alt", tab.inner_text())
        page.locator("#study").evaluate("image => image.decode()")
        assert page.locator("#study").evaluate("""image =>
            Math.abs(image.height - image.width * image.naturalHeight / image.naturalWidth) < 2
        """)
        size = 390 if width <= 600 else 1440
        assert page.locator("#study").evaluate("image => image.currentSrc").endswith(f"-{size}.png")
    expect(page.locator('#preview .tabs a[href*="playlists-"]')).to_have_count(1)
    install = page.locator(".btn.fire").evaluate("link => link.href")
    assert install == page.url.split("#")[0] + "#install"
    section = page.locator("#install")
    expect(section).to_contain_text("2.2.19")
    expect(section.locator("h3")).to_have_count(2)
    expect(section).to_contain_text("1.x")
    note = section.locator(".install-address")
    expect(note).to_be_visible()
    expect(note).to_contain_text({"en": "Information", "es": "Información", "ja": "情報"}[language])
    expect(note).to_contain_text("replay.local")
    expect(note.locator("strong").filter(has_text="192.168.1.50")).to_have_text("192.168.1.50")
    paths = section.locator(".install-paths h3 + p")
    expect(paths.first).to_contain_text("EXTRAS → REPLAY_CONTROL_INSTALLER")
    expect(paths.last).to_contain_text(re.compile("EXTRAS.*REPLAY_CONTROL_UNINSTALLER.*REPLAY_CONTROL_INSTALLER"))
    expect(section).not_to_contain_text(re.compile(r"beta|ベータ", re.I))
    expect(section).not_to_contain_text("--version")
    section.locator("summary").click()
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    commands = section.locator("code")
    expect(commands.first).to_have_text("ssh root@replay.local")
    command = "curl -fsSL https://replaycontrol.com/install.sh | bash"
    expect(commands.last).to_have_text(command)
    page.evaluate("""Object.defineProperty(navigator, 'clipboard', {value: {
        writeText: async text => { window.copied = text; }
    }})""")
    section.locator("button").last.click()
    assert page.evaluate("window.copied") == command
    page.evaluate("() => { navigator.clipboard.writeText = async () => { throw new Error() } }")
    section.locator("button").first.click()
    assert page.evaluate("window.getSelection().toString()") == "ssh root@replay.local"
    expect(section.locator("a.btn")).to_have_attribute("href", "https://replay.local:8443/")
    assert page.locator(".install-guide").evaluate("link => link.href") == install
    systems = page.locator(".systems figure")
    expect(systems).to_have_count(8)
    for icon in ("sony_ps2", "native_games"):
        systems.locator(f'img[src$="/{icon}.png"]').evaluate("image => image.decode()")
    guide = browser.new_page(viewport={"width": width, "height": 900})
    guide.route("**/*", serve)
    docs = section.locator("div > a.link").evaluate("link => link.href")
    assert docs == base + "docs/features/installation/#stable-release"
    guide.goto(docs)
    expect(guide.locator("#stable-release")).to_be_visible()
    expect(guide.locator("pre").filter(has_text=command).first).to_be_visible()
    if width < 992:
        menu = guide.locator('[aria-controls="offcanvasNavMain"]')
        expect(menu).to_be_visible()
        logo = guide.locator(".navbar-brand img").bounding_box()
        button = menu.bounding_box()
        assert button["y"] < logo["y"] + logo["height"]
        assert logo["y"] < button["y"] + button["height"]
    guide.close()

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
