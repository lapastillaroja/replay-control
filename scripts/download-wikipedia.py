#!/usr/bin/env python3
"""Refresh curated offline Wikipedia excerpts. Run from the repository root."""
import json
import re
import sys
import time
from pathlib import Path
from urllib.parse import quote
from urllib.request import Request, urlopen

ROOT = Path("data/wikipedia")
OUTPUT = ROOT / "summaries.json"


def fetch(url):
    time.sleep(0.15)
    req = Request(url, headers={"User-Agent": "ReplayControlCatalog/1.0 (https://github.com/lapastillaroja/replay-control)"})
    with urlopen(req, timeout=15) as response:
        return response.read().decode()


def summary(lang, slug):
    article = json.loads(fetch(f"https://{lang}.wikipedia.org/api/rest_v1/page/summary/{slug}"))
    if article["type"] != "standard" or article["lang"] != lang:
        raise ValueError("not a matching article")
    text = re.sub(r" +([,.;])", r"\1", " ".join(article["extract"].split()))
    # Stop at a sentence boundary without splitting company abbreviations.
    end = re.search(r"。|(?<!vs)[.!?](?= [A-ZÁÉÍÓÚ¿])", text[95:415])
    if end:
        text = text[:96 + end.start()]
    elif len(text) > 420:
        text = text[:415].rsplit(" ", 1)[0] + "…"
    url = article["content_urls"]["desktop"]["page"]
    if "/List_of_" in url or not text or not url.startswith(f"https://{lang}.wikipedia.org/wiki/"):
        raise ValueError("invalid article")
    return article["wikibase_item"], dict(text=text, url=url, revision=str(article["revision"]))


def download(title, previous):
    qid, en = summary("en", quote(title.replace(" ", "_")))
    if previous and previous["id"] != qid:
        raise ValueError("article identity changed")
    item = {**previous, "id": qid, "en": en}
    html = fetch(quote(en["url"], safe=":/%"))
    for lang in ("es", "ja"):
        match = re.search(fr'https://{lang}.wikipedia.org/wiki/([^"#? ]+)', html)
        if match:
            try:
                translated_id, translation = summary(lang, quote(match[1], safe="%"))
                if translated_id == qid:
                    item[lang] = translation
            except (OSError, ValueError, KeyError) as error:
                print(title, lang, error, file=sys.stderr)
    return item


def main():
    old = json.loads(OUTPUT.read_text()) if OUTPUT.exists() else {}
    result = {}
    for line in (ROOT / "topics.tsv").read_text().splitlines():
        keys, title = line.split("\t")
        keys = keys.split(",")
        item = old.get(keys[0], {})
        try:
            item = download(title, item)
        except (OSError, ValueError, KeyError) as error:
            print(title, error, file=sys.stderr)
        if item:
            for key in keys:
                result[key] = item
    if not result or old.keys() - result.keys():
        sys.exit("Refusing to drop existing topics")
    OUTPUT.write_text(json.dumps(result, ensure_ascii=False, indent=2, sort_keys=True) + "\n")


if __name__ == "__main__":
    main()
