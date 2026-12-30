"""Convert the RePlayOS ScummVM Game IDs page into an offline catalog input."""
import argparse
import json
import sys
from collections import Counter
from html.parser import HTMLParser
from pathlib import Path
from tempfile import NamedTemporaryFile


class GameTable(HTMLParser):
    def __init__(self):
        super().__init__()
        self.rows = []
        self.row = []
        self.in_cell = False

    def handle_starttag(self, tag, attrs):
        if tag == "tr":
            self.row = []
        elif tag == "td":
            self.row.append("")
            self.in_cell = True

    def handle_data(self, data):
        if self.in_cell:
            self.row[-1] += data

    def handle_endtag(self, tag):
        if tag == "td":
            self.in_cell = False
        elif tag == "tr" and self.row:
            self.rows.append([cell.strip() for cell in self.row])


def read_names(source):
    table = GameTable()
    table.feed(source)
    table.close()
    if not table.rows:
        raise ValueError("Missing ScummVM game table")
    counts = Counter(row[0].lower() for row in table.rows)
    names = {}
    for game, engine, key, title, mode in table.rows:
        unique = counts[game.lower()] == 1
        if (not all((game, engine, title)) or key.lower() != f"{engine}_{game}".lower()
                or mode != ("Unique" if unique else "Ambiguous")):
            raise ValueError(f"Unexpected ScummVM entry for {key}")
        for alias in ([game, key] if unique else [key]):
            if alias.lower() in names:
                raise ValueError(f"Duplicate ScummVM ID {alias}")
            names[alias.lower()] = title
    return names


def write_snapshot(source, destination):
    if "</table>" not in source:
        raise ValueError("Incomplete ScummVM game table")
    names = read_names(source)
    with NamedTemporaryFile("w", encoding="utf8", dir=destination.parent, delete=False) as out:
        json.dump(names, out, ensure_ascii=False, sort_keys=True, indent=2)
        out.write("\n")
    Path(out.name).replace(destination)
    print(f"Imported {len(names)} ScummVM names")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("snapshot", type=Path)
    args = parser.parse_args()
    write_snapshot(sys.stdin.buffer.read().decode("utf8"), args.snapshot)


if __name__ == "__main__":
    main()
