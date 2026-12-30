#!/usr/bin/env python3
"""Build Xiaoqiu's full-pinyin lexicon from a verified Wanxiang release on Python 3.9+."""
import argparse
from functools import lru_cache
from hashlib import sha256
from io import TextIOWrapper
from pathlib import Path
import re
import shutil
import tempfile
import unicodedata
from urllib.request import urlopen
from zipfile import ZipFile


HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
VERSION = "18.4.3"
BASE = "https://github.com/amzxyz/rime-wanxiang/releases/download"
URL = f"{BASE}/v{VERSION}/rime-wanxiang-base.zip"
SHA = "c9c599ea24ae3e1711784d0e11ea77f1d8d541bde147e868e29909a635135439"
CACHE = ROOT / ".cache" / "lexicon" / f"rime-wanxiang-base-{VERSION}.zip"
OUT = ROOT / "assets" / "lexicon" / "pinyin.tsv"
HAN = re.compile(r"[〇\u3400-\u4dbf\u4e00-\u9fff\U00020000-\U0003134f]{1,8}")
PINYIN = re.compile(r"[a-z]{1,6}( [a-z]{1,6})*")
TABLES = ("zi", "jichu", "duoyin", "diming", "mingren", "yiren")


def verify(path):
    if sha256(path.read_bytes()).hexdigest() != SHA:
        raise ValueError(f"Unexpected SHA-256 for {path} (expected {SHA})")


def download():
    CACHE.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=CACHE.parent) as temp:
        path = Path(temp) / CACHE.name
        with urlopen(URL, timeout=90) as source, path.open("wb") as dest:
            shutil.copyfileobj(source, dest)
        verify(path)
        path.replace(CACHE)


@lru_cache(maxsize=None)
def detone(syllable):
    # ü decomposes to u + diaeresis before its tone mark.
    letters = unicodedata.normalize("NFD", syllable.lower()).replace("u\u0308", "v")
    result = "".join(c for c in letters if not unicodedata.combining(c))
    return {"n": "en", "m": "mu"}.get(result, result)


def words(source, table):
    for line in source:
        if line.strip() == "...":
            break
    else:
        raise ValueError(f"No dictionary body found in {table}")
    for line in source:
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.rstrip("\n\r").split("\t")
        word, tone = fields[:2]
        if not HAN.fullmatch(word):
            continue
        # Rime permits entries without an explicit weight.
        weight = int(fields[2]) if len(fields) == 3 else 1
        if weight < 1:
            continue
        # Many rare extension characters have no glyph in the standard fonts.
        if table == "zi" and weight == 1 and ord(word) > 0xffff:
            continue
        # Long entries use a different scale, often 10 even for common names.
        if table == "jichu" and len(word) in (3, 4) and weight < 100:
            continue
        if table in ("mingren", "yiren") and weight < 150:
            continue
        syllables = tuple(detone(s) for s in tone.split())
        if len(syllables) != len(word) or "hm" in syllables:
            continue
        reading = " ".join(syllables)
        if not PINYIN.fullmatch(reading):
            raise ValueError(f"Unknown pinyin in {line!r}")
        yield reading, word, weight
        # nve and lve are canonical. Also support the common nue and lue inputs.
        if "ve" in reading:
            yield reading.replace("ve", "ue"), word, weight


def build(archive):
    verify(archive)
    entries = {}
    characters = set()
    rare_in_words = set()

    def add(reading, word, weight):
        if len(word) == 1:
            characters.add(word)
        elif max(word) > "\uffff":
            rare_in_words.update((s, c) for s, c in zip(reading.split(), word) if c > "\uffff")
        key = reading + "\t" + word
        # Merging tone variants by maximum avoids boosting polyphonic words.
        if entries.get(key, 0) < weight:
            entries[key] = weight

    with ZipFile(archive) as data:
        for table in TABLES:
            with data.open(f"dicts/{table}.dict.yaml") as raw:
                source = TextIOWrapper(raw, encoding="utf-8-sig")
                for fields in words(source, table):
                    add(*fields)
            print(f"{table}: {len(entries):,} distinct entries so far", flush=True)

    with (HERE / "extra.tsv").open(encoding="utf-8") as extra:
        for line in extra:
            pinyin, word, weight = line.rstrip().split("\t")
            if not (HAN.fullmatch(word) and PINYIN.fullmatch(pinyin)
                    and len(pinyin.split()) == len(word) and int(weight) > 0):
                raise ValueError(f"Invalid extra entry: {line!r}")
            add(pinyin, word, int(weight))

    # Keep a standalone input path for rare characters appearing in retained words.
    for syllable, char in sorted(rare_in_words):
        if char not in characters:
            add(syllable, char, 1)

    OUT.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=OUT.parent) as temp:
        dest = Path(temp) / OUT.name
        with dest.open("w", encoding="utf-8", newline="\n") as out:
            for key in sorted(entries):
                out.write(f"{key}\t{entries[key]}\n")
        dest.replace(OUT)
    print(f"{len(entries):,} rows, {OUT.stat().st_size:,} bytes")
    print(f"sha256 {sha256(OUT.read_bytes()).hexdigest()}  {OUT.name}")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--archive", type=Path, help="Local verified Base ZIP for offline builds")
    options = cli.parse_args()
    if options.archive is None and not CACHE.is_file():
        download()
    build(options.archive or CACHE)
