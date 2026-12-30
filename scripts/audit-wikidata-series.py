#!/usr/bin/env python3
"""Write review candidates as CSV. No network access or edits to Wikidata."""
import argparse
import csv
import json
import re
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EXCLUDED = re.compile(
    r"\[(?:h\d*|[abof]\d*|bios|t[-+][^\]]+)\]|"
    r"\([^)]*\b(?:hack|unl|aftermarket|homebrew|bootleg|pirate|translation)\b[^)]*\)", re.I
)


def normalize(title):
    return " ".join("".join(c for c in title.replace(" & ", " and ").lower() if c.isalnum() or c == " ").split())


def eligible(row):
    return (row["classification"] not in {"hack", "translation", "unlicensed", "homebrew", "pirate", "aftermarket"}
            and row["is_hack"] != "yes" and row["is_translation"] != "yes"
            and not EXCLUDED.search(row["rom_filename"]) and not EXCLUDED.search(row["display_name"]))


def audit(records, library, raw_links=()):
    findings = set()
    games = {}
    platforms = defaultdict(set)
    names = defaultdict(set)
    series = defaultdict(set)
    aliases = defaultdict(set)

    def flag(kind, game, evidence, system=""):
        findings.add((kind, game, games.get(game, {}).get("game_title", ""), system, evidence,
                      f"https://www.wikidata.org/wiki/{game}"))

    for row in records:
        game = row["game_id"]
        games[game] = row
        if row["series_id"]:
            series[game].add(row["series_id"])
        if not row["platform_inferred"]:
            platforms[game].add(row["system"])
        names[normalize(row["game_title"])].add(game)
        for alias in row["aliases"]:
            aliases[normalize(alias)].add(game)

    for key in names.keys() & aliases.keys():
        for game in aliases[key] - names[key]:
            flag("alias matches another game", game, f"{key}: {', '.join(sorted(names[key]))}")

    for game, ids in series.items():
        for target in ids.intersection(games):
            flag("series points to game", game, f"P179 {target}, check {', '.join(sorted(series.get(target, ()))) or 'series identity'}")

    links = defaultdict(set)
    for row in raw_links:
        game = row["game"]["value"].split("/")[-1]
        if game in games:
            for field in ("follows", "followedBy"):
                if field in row:
                    links[game, field].add(row[field]["value"].split("/")[-1])
    for (game, field), targets in links.items():
        reverse = "follows" if field == "followedBy" else "followedBy"
        for target in (targets - {game}) & games.keys():
            if not links.get((target, reverse)) and games[target][
                "follows_id" if reverse == "follows" else "followed_by_id"
            ] == game:
                flag("inferred inverse", target, f"{reverse} {game}")
        if game in targets:
            flag("self link", game, field)
        if len(targets - {game}) > 1:
            flag("multiple targets", game, f"{field}: {', '.join(sorted(targets))}")

    for game, row in games.items():
        for field, reverse in (("follows_id", "followed_by_id"), ("followed_by_id", "follows_id")):
            target = row[field]
            if target not in games:
                continue
            if not series[game] and series[target]:
                flag("possible missing series", game, f"{field} {target} in {', '.join(sorted(series[target]))}")
            back = games[target][reverse]
            if back != game:
                flag("conflicting link" if back else "missing inverse", game, f"{field} {target}, {reverse} {back or 'absent'}")
        path = set()
        current = game
        while current in games and current not in path:
            path.add(current)
            current = games[current]["followed_by_id"]
        if current == game:
            flag("cycle", game, "followed_by")

    for row in library:
        if not eligible(row):
            continue
        title = row["base_title"]
        system = row["system"]
        key = normalize(title)
        candidates = names[key] | aliases[key]
        if not candidates:
            stem = re.split(r" - | / |: ", title, maxsplit=1)[0]
            candidates = names[normalize(stem)]
            if len(candidates) == 1:
                flag("possible alias or distinct installment", next(iter(candidates)), title, system)
        if len(candidates) > 1:
            for game in candidates:
                flag("ambiguous title", game, title, system)
        elif candidates:
            game = next(iter(candidates))
            if system not in platforms[game] and not (
                system.startswith("arcade_") and any(p.startswith("arcade_") for p in platforms[game])
            ):
                flag("verify platform or RC mapping", game, title, system)
    return sorted(findings)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--library", type=Path, help="Private RC metadata CSV export")
    parser.add_argument("--snapshot", type=Path, default=ROOT / "data/wikidata/series.json")
    parser.add_argument("--links", type=Path, help="Optional raw sequel bindings from extraction")
    args = parser.parse_args()
    records = json.loads(args.snapshot.read_text())
    links = json.loads(args.links.read_text()) if args.links else []
    if args.library:
        with args.library.open(encoding="utf-8-sig", newline="") as source:
            findings = audit(records, csv.DictReader(source), links)
    else:
        findings = audit(records, (), links)
    writer = csv.writer(sys.stdout)
    writer.writerow(("review", "game_id", "title", "system", "evidence", "url"))
    for row in findings:
        writer.writerow(["'" + cell if cell.lstrip().startswith(("=", "+", "-", "@")) else cell for cell in row])


if __name__ == "__main__":
    main()
