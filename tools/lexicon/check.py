#!/usr/bin/env python3
"""Audit the complete TSV, including polyphones and word alignment."""
from collections import Counter
from pathlib import Path
from hashlib import sha256
import re

OUT = Path(__file__).resolve().parents[2] / "assets" / "lexicon" / "pinyin.tsv"
EXPECTED = {
    "en": {"嗯"}, "ng": {"嗯"}, "nv": {"女"}, "lv": {"绿"},
    "nve": {"虐"}, "nue": {"虐"}, "lve": {"略"}, "lue": {"略"},
    "xing": {"行"}, "hang": {"行"}, "yin hang hang zhang": {"银行行长"},
    "zhang": {"长"}, "chang": {"长"}, "zhang da": {"长大"}, "chang an": {"长安"},
    "yin yue": {"音乐"}, "kuai le": {"快乐"}, "chong qing": {"重庆"},
    "chong xin": {"重新"}, "zhong yao": {"重要"}, "xi an": {"西安"},
    "xian": {"先"}, "shi yan": {"实验", "试验", "食盐", "誓言"},
    "ni hao": {"你好"}, "shi jie": {"世界"}, "jin tian tian qi": {"今天天气"},
    "shu ru fa": {"输入法"}, "xiao qiu pin yin shu ru fa": {"小秋拼音输入法"},
    "da yu yan mo xing": {"大语言模型"}, "shen jing wang luo": {"神经网络"},
    "zhong hua ren min gong he guo": {"中华人民共和国"},
}


def check():
    missing = {reading: words.copy() for reading, words in EXPECTED.items()}
    previous = ""
    counts = Counter()
    syllables, monosyllables = set(), set()
    chars, single_chars = set(), set()
    total, largest = 0, 0
    reading_re = re.compile(r"[a-z]{1,6}( [a-z]{1,6})*")
    with OUT.open(encoding="utf-8") as rows:
        for number, line in enumerate(rows, 1):
            key, raw = line.rstrip("\n").rsplit("\t", 1)
            reading, word = key.split("\t")
            if key <= previous:
                raise ValueError(f"Unsorted or duplicate row {number}")
            previous = key
            parts = reading.split()
            if not reading_re.fullmatch(reading) or not 1 <= len(parts) == len(word) <= 8:
                raise ValueError(f"Invalid reading at row {number}: {key}")
            if not raw.isdecimal() or not 1 <= int(raw) < 2**32:
                raise ValueError(f"Invalid weight at row {number}")
            counts[len(word)] += 1
            syllables.update(parts)
            chars.update(word)
            if len(word) == 1:
                monosyllables.add(reading)
                single_chars.add(word)
            total += int(raw)
            largest = max(largest, int(raw))
            if reading in missing:
                missing[reading].discard(word)
    missing = {r: w for r, w in missing.items() if w}
    if missing or chars != single_chars or syllables != monosyllables:
        raise ValueError((missing, chars - single_chars, syllables - monosyllables))
    print(f"{sum(counts.values()):,} unique entries, {len(chars):,} characters, "
          f"{len(syllables)} distinct syllable spellings")
    print(f"weight sum {total:,}, maximum {largest:,}")
    print(f"sha256 {sha256(OUT.read_bytes()).hexdigest()}  {OUT.name}")


if __name__ == "__main__":
    check()
