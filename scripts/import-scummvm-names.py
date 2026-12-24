"""Import a saved RePlayOS ScummVM Game IDs page into a local catalog."""
import argparse
import sqlite3
from collections import Counter
from html.parser import HTMLParser
from pathlib import Path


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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("page", type=Path)
    parser.add_argument("catalog", type=Path)
    args = parser.parse_args()
    names = read_names(args.page.read_text(encoding="utf8"))
    with sqlite3.connect(args.catalog.resolve().as_uri() + "?mode=rw", uri=True) as db:
        db.execute("SELECT key FROM db_meta LIMIT 1")
        db.execute("BEGIN")
        db.execute("DROP TABLE IF EXISTS scummvm_name")
        db.execute("CREATE TABLE scummvm_name (id TEXT PRIMARY KEY, title TEXT NOT NULL) WITHOUT ROWID")
        db.executemany("INSERT INTO scummvm_name VALUES (?, ?)", names.items())
    print(f"Imported {len(names)} ScummVM names")


if __name__ == "__main__":
    main()
