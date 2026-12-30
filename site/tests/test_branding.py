"""Check the built Hugo pages, including minified and subpath builds."""

import json
import struct
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urljoin, urlsplit

import pytest


PUBLIC = Path(__file__).resolve().parents[1] / "public"


class Head(HTMLParser):
    def __init__(self, path):
        super().__init__()
        self.meta = {}
        self.links = {}
        self.feed((PUBLIC / path / "index.html").read_text().split("</head>")[0])

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == "base":
            self.base = attrs["href"]
        elif tag == "meta":
            key = attrs.get("property") or attrs.get("name")
            self.meta.setdefault(key, []).append(attrs.get("content"))
        elif tag == "link":
            self.links.setdefault(attrs.get("rel"), []).append(attrs["href"])


def png_size(path):
    with path.open("rb") as image:
        assert image.read(8) == b"\x89PNG\r\n\x1a\n"
        image.seek(16)
        return struct.unpack(">II", image.read(8))


@pytest.mark.parametrize(
    "path,lang,headline",
    [
        ("", "en", "Pick a game."),
        ("es", "es", "Elige un juego."),
        ("ja", "ja", "スマホで選ぶ。"),
        ("docs/features/settings", "en", "Pick a game."),
    ],
)
def test_share_card(path, lang, headline):
    head = Head(path)
    card = f"social/{lang}.png"
    url = urljoin(Head("").base, card)
    assert urlsplit(url).netloc
    assert head.meta["og:image"] == head.meta["twitter:image"] == [url]
    assert head.meta["twitter:card"] == ["summary_large_image"]
    assert head.meta["og:image:type"] == ["image/png"]
    width, height = png_size(PUBLIC / card)
    assert (width, height) == (1200, 630)
    assert head.meta["og:image:width"] == [str(width)]
    assert head.meta["og:image:height"] == [str(height)]
    assert head.meta["og:image:alt"] == head.meta["twitter:image:alt"]
    assert headline in head.meta["og:image:alt"][0]


def test_site_icons():
    head = Head("")
    root = urlsplit(head.base).path
    assert head.links["icon"] == [root + "favicon.ico", root + "icon.svg"]
    assert head.links["apple-touch-icon"] == [root + "apple-touch-icon.png"]
    assert png_size(PUBLIC / "apple-touch-icon.png") == (180, 180)
    ico = (PUBLIC / "favicon.ico").read_bytes()
    assert struct.unpack_from("<HHH", ico) == (0, 1, 3)
    for index, size in enumerate((16, 32, 48)):
        width, height, length, offset = struct.unpack_from("<BB6xII", ico, 6 + index * 16)
        assert (width, height) == (size, size)
        assert 0 < length <= len(ico) - offset

    assert head.links["manifest"] == [root + "manifest.webmanifest"]
    manifest = json.loads((PUBLIC / "manifest.webmanifest").read_text())
    assert urljoin(root, manifest["start_url"]) == root
    assert {icon["sizes"] for icon in manifest["icons"]} == {"192x192", "512x512"}
    for icon in manifest["icons"]:
        assert urljoin(root, icon["src"]) == root + icon["src"]
        assert png_size(PUBLIC / icon["src"]) == tuple(map(int, icon["sizes"].split("x")))
