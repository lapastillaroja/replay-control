"""
End-to-end coverage for importing `.fav` favorite markers.

`POST /api/favorites/import` accepts one or more multipart `.fav` files. Each
marker is matched against the local library by its `<system>@<rom>.fav`
filename; matching ROMs are added to `_favorites/` and the JSON summary reports
added and skipped markers. Container only — mutates `/media/usb`.
"""

import json
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import pytest

from conftest import CONTAINER, FAVORITES_DIR, PI_URL, exec_cmd, list_files

pytestmark = pytest.mark.skipif(
    not CONTAINER,
    reason="favorites-import e2e mutates container storage and is unsafe for Pi targets",
)

BOUNDARY = "----e2eFavImportBoundary7MA4YWxkTrZu0gW"


def _multipart(files: list[tuple[str, bytes]]) -> tuple[bytes, str]:
    out = bytearray()
    for filename, content in files:
        out += f"--{BOUNDARY}\r\n".encode()
        out += (
            f'Content-Disposition: form-data; name="files"; filename="{filename}"\r\n'
            "Content-Type: text/plain\r\n\r\n"
        ).encode()
        out += content + b"\r\n"
    out += f"--{BOUNDARY}--\r\n".encode()
    return bytes(out), f"multipart/form-data; boundary={BOUNDARY}"


def _import(files: list[tuple[str, bytes]]) -> tuple[int, dict | None]:
    body, content_type = _multipart(files)
    req = Request(
        f"{PI_URL}/api/favorites/import",
        data=body,
        method="POST",
        headers={"Content-Type": content_type},
    )
    try:
        with urlopen(req, timeout=20) as resp:
            return resp.status, json.loads(resp.read().decode())
    except HTTPError as exc:
        return exc.code, None


def test_import_adds_matching_favorites_and_reports_missing(seeded_game):
    system, rom = seeded_game["system"], seeded_game["rom_filename"]
    rom_path = seeded_game["rom_path"]
    valid = f"{system}@{rom}.fav"
    missing = f"{system}@Missing Game.nes.fav"
    invalid = "not-a-marker.fav"
    before = list_files(FAVORITES_DIR)

    status, summary = _import(
        [
            (valid, rom_path.encode()),
            (missing, f"{system}/Missing Game.nes".encode()),
            (invalid, b"not a marker"),
        ]
    )
    assert status == 200, f"import should succeed, got {status}"
    assert summary["added"] == 1, summary
    reasons = [skip["reason"] for skip in summary["skipped"]]
    assert reasons.count("rom_not_found") == 1, summary
    assert reasons.count("invalid_filename") == 1, summary

    after = list_files(FAVORITES_DIR)
    assert len(after) == len(before) + 1, f"expected one new favorite: {before} -> {after}"
    assert valid in after
    assert missing not in after
    assert exec_cmd(f'cat "{FAVORITES_DIR}/{valid}"') == rom_path

    # Re-importing the same marker is a no-op and reports it as existing.
    status, summary = _import([(valid, rom_path.encode())])
    assert status == 200, f"re-import should succeed, got {status}"
    assert summary["added"] == 0, summary
    assert [skip["reason"] for skip in summary["skipped"]] == ["already_favorite"], summary
    assert len(list_files(FAVORITES_DIR)) == len(after)
