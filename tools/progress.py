"""Rebuild progress.tsv from the same backed-up DLL accepted by expand.py.
The tracker ASI is read as data only, to cross-check each item hash.
"""
import argparse
import collections
import ctypes as c
import hashlib
import json
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("dll", type=Path)
parser.add_argument("tracker", type=Path)
args = parser.parse_args()
root = Path(__file__).resolve().parents[1]
tracker = args.tracker.read_bytes()
assert (0xB2C37E9607C2C225).to_bytes(8, 'little') in tracker
assert hashlib.sha256(args.dll.read_bytes()).hexdigest() == "d54e6db329aea7f7853bfc759cbd9f1d96e46b17f4c9b64a8c316f7b0b89307b"
dll = c.CDLL(str(args.dll.resolve()))
count = dll.collectors_map_embedded_asset_count_v1
count.argtypes = []
count.restype = c.c_uint32
get = dll.collectors_map_get_embedded_asset_v1
get.argtypes = [c.c_uint32, *[c.POINTER(t) for t in (c.c_void_p, c.c_size_t)] * 2]
get.restype = c.c_int
assets = {}
for i in range(count()):
    p, q = c.c_void_p(), c.c_void_p()
    a, b = c.c_size_t(), c.c_size_t()
    if get(i, c.byref(p), c.byref(a), c.byref(q), c.byref(b)):
        raise ValueError("unavailable asset")
    key = c.string_at(p, a.value).decode()
    if key in ("data/catalog.json", "data/marker-game-hash-map.audit.json", "data/places.json"):
        assets[key] = json.loads(c.string_at(q, b.value).decode("utf-8-sig"))

rows = [line.split('\t') for line in (root / "data/expanded.tsv").read_text(encoding="utf8").splitlines()]
cards = {}
positions = collections.defaultdict(list)
for i, (cat, group, title, x, y, z, _) in enumerate(rows):
    if cat == "Collectible Cards":
        assert (group, title) not in cards
        cards[group, title] = i
    positions[group, float(x), float(y), float(z)].append(i)

mapped = {}
def bind(i, key):
    h = int(key, 16)
    assert h and h.to_bytes(4, "little") in tracker
    assert i not in mapped and h not in mapped.values()
    mapped[i] = h

catalog = assets["data/catalog.json"]["collectibles"]
keys = {r["name"]: int(r["key_hash"], 16) for r in catalog if not r.get("cardSet")}
for item in catalog:
    if item.get("cardSet"):
        # Names include colour and rarity. Shared place IDs are ambiguous.
        bind(cards[item["cardSet"], item["name"]], item["key_hash"])

for item in assets["data/marker-game-hash-map.audit.json"]["mappings"]:
    cat = item["source_category"]
    if cat not in ("doubloons", "hoops"):
        continue
    p = assets["data/places.json"]["pts"][cat]
    idx = p["id"].index(item["marker_id"].split("-")[-1])
    number = p["k"][str(idx)]
    xyz = p["p"][3*idx:3*idx+3]
    if cat == "doubloons":
        i, = positions["Gold Doubloon", *xyz]
        assert rows[i][2] == f"Gold Doubloon {number:02}"
        key = f"golddoubloonlocation{number:03}"
    else:
        candidates = positions["Basketball hoops", *xyz]
        if len(candidates) != 1 or not rows[candidates[0]][2].startswith(f"Hoop {number} "):
            continue
        i, = candidates
        key = f"basketballhoop{number}"
    assert keys[key] == int(item["game_hash"],16)
    bind(i, item["game_hash"])

print(collections.Counter(rows[i][0] for i in mapped))
with (root/"data/progress.tsv").open("w",encoding="utf8",newline="\n") as out:
    for i, h in sorted(mapped.items()):
        print(i, f"{h:08x}", *rows[i][:3], sep="\t", file=out)
