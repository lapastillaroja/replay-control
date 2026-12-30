"""Exercise series diagnostics without contacting Wikidata."""
import runpy
from pathlib import Path

audit = runpy.run_path(
    str(Path(__file__).resolve().parents[2] / "scripts/audit-wikidata-series.py")
)["audit"]


def game(qid, series, sequel=""):
    return dict(game_id=qid, game_title="Game " + qid, series_id=series,
                system="nintendo_nes", platform_inferred=False, aliases=[],
                follows_id="", followed_by_id=sequel)


def test_conflicting_and_self_links_are_reviewable():
    rows = [game("Q1", "Q9", "Q2"), game("Q2", "Q1", "Q1")]
    links = [{"game": {"value": "Q1"}, "follows": {"value": qid}}
             for qid in ["Q1", "Q2", "Q3"]]
    flags = {row[0] for row in audit(rows, [], links)}
    assert flags == {"cycle", "self link", "multiple targets", "missing inverse",
                     "series points to game", "inferred inverse"}


def test_platform_review_keeps_official_revisions_and_excludes_hacks():
    rom = dict(base_title="Game Q1", system="nintendo_snes", classification="revision",
               is_hack="no", is_translation="no", display_name="Game Q1")
    rows = [game("Q1", "Q9")]
    for suffix in ["[a]", "[T+Eng]", "[BIOS]", "(Hack)", "(Homebrew)"]:
        assert not audit(rows, [dict(rom, rom_filename=f"Game Q1 {suffix}.sfc")])
    result = audit(rows, [dict(rom, rom_filename="Game Q1 (Rev A).sfc")])
    assert result[0][:2] == ("verify platform or RC mapping", "Q1")


def test_alias_collisions_report_the_alias_owner():
    first = game("Q1", "Q9")
    first["aliases"] = ["GAME Q2"]
    findings = audit([first, game("Q2", "Q9")], [])
    assert [row[:2] for row in findings] == [("alias matches another game", "Q1")]


def test_sequel_inference_preserves_ambiguity_and_rejects_cycles():
    resolve = runpy.run_path(
        str(Path(__file__).resolve().parents[2] / "scripts/wikidata-series-extract.py")
    )["resolve_links"]

    def link(game, prop, target):
        return {"game": {"value": game}, prop: {"value": target}}

    links = resolve([
        link("Q1", "followedBy", "Q2"),
        link("Q1", "followedBy", "Q3"),
        link("Q2", "follows", "Q1"),
        link("Q4", "follows", "Q5"),
        link("Q5", "follows", "Q4"),
        link("Q6", "follows", "Q6"),
    ])
    assert set(links) == {("Q2", "follows"), ("Q3", "follows")}


def test_incoming_only_sequel_is_fetched_once_with_platform_and_aliases(monkeypatch):
    fetch = runpy.run_path(
        str(Path(__file__).resolve().parents[2] / "scripts/wikidata-series-extract.py")
    )["fetch_incoming_games"]
    calls = []
    row = {"game": {"value": "Q2"}, "platform": {"value": "Q751719"},
           "alias": {"value": "Regional name"}}

    def query(text):
        calls.append(text)
        return {"results": {"bindings": [row]}}

    monkeypatch.setitem(fetch.__globals__, "sparql_query", query)
    first = game("Q1", "Q8", "Q2")
    last = game("Q3", "Q8", "Q1")
    last["follows_id"] = "Q2"
    aliases = {}
    assert list(fetch([first, last], [], aliases)) == [row]
    assert aliases == {"Q2": {"Regional name"}}
    assert list(fetch([first, last], [row], aliases)) == []
    assert len(calls) == 1 and "VALUES ?game { wd:Q2 }" in calls[0]


def test_same_named_franchise_needs_direct_evidence_and_keeps_local_order(monkeypatch):
    include = runpy.run_path(
        str(Path(__file__).resolve().parents[2] / "scripts/wikidata-series-extract.py")
    )["annotate_parent_series"]
    links = [{"child": {"value": "Q4"}, "parent": {"value": qid}} for qid in ("Q5", "Q7")]
    monkeypatch.setitem(include.__globals__, "sparql_query",
                        lambda query: {"results": {"bindings": links}})
    rows = [dict(game("Q1", "Q4"), series_name="Series", series_order=2),
            dict(game("Q2", "Q5"), series_name="Series"),
            dict(game("Q3", "Q6"), series_name="Series"),
            dict(game("Q8", "Q7"), series_name="Different")]
    include(rows)
    assert [r.get("parent_series_id") for r in rows] == ["Q5", None, None, None]
    assert rows[0]["series_order"] == 2


def test_audit_distinguishes_inferred_inverse_from_upstream_data():
    rows = [game("Q1", "Q9", "Q2"), dict(game("Q2", ""), follows_id="Q1")]
    links = [{"game": {"value": "Q1"}, "followedBy": {"value": "Q2"}}]
    assert {row[:2] for row in audit(rows, [], links)} == {
        ("inferred inverse", "Q2"), ("possible missing series", "Q2")}
