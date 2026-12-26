"""Writes src/words.rs from tools/words.py and checks it: python tools/lang.py"""
import json, os, re, sys
here = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, here)
from words import W
q = lambda s: json.dumps(s, ensure_ascii=False)
bad = [w[0] for w in W if len(w) != 6 or any(not x for x in w)]
bad += [w[0] for w in W if any(x.count("{}") != w[0].count("{}") or x.count("\n") != w[0].count("\n") for x in w)]
keys = [w[0] for w in W]
bad += [k for k in set(keys) if keys.count(k) > 1]
if bad: sys.exit("wrong entries: " + repr(bad))
out = "//! Written by tools/lang.py from tools/words.py. Do not edit by hand.\n/// German, then English, French, Spanish, Italian, Portuguese.\npub const WORDS: &[[&str; 6]] = &[\n"
out += "".join("    [" + ", ".join(q(x) for x in w) + "],\n" for w in W) + "];\n"
open(os.path.join(here, "..", "src", "words.rs"), "w", encoding="utf-8", newline="\n").write(out)
print(len(W), "entries")
