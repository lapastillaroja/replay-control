"""Exercise the optional name import with synthetic IDs."""

import runpy
from pathlib import Path

import pytest

read_names = runpy.run_path(
    str(Path(__file__).resolve().parents[2] / "scripts/import-scummvm-names.py")
)["read_names"]


def row(game, engine, title, mode="Unique"):
    cells = [game, engine, f"{engine}_{game}", title, mode]
    return "<tr>" + "".join(f"<td><code>{text}</code></td>" for text in cells) + "</tr>"


def test_unique_and_ambiguous_ids():
    page = row("first", "A", "First &amp; Last")
    page += row("shared", "A", "One", "Ambiguous")
    page += row("shared", "B", "Two", "Ambiguous")
    assert read_names(page) == {
        "first": "First & Last",
        "a_first": "First & Last",
        "a_shared": "One",
        "b_shared": "Two",
    }


@pytest.mark.parametrize("html", [
    "<table></table>",
    row("same", "a", "One") + row("same", "b", "Two"),
    row("same", "a", "One", "Ambiguous") * 2,
])
def test_rejects_missing_or_inconsistent_data(html):
    with pytest.raises(ValueError):
        read_names(html)
