"""Rebuild the compact local rail dataset from the previous playable map DLL.

The places dataset credits GTAVIMap by jeanropke (https://jeanropke.github.io/GTAVIMap/).
Other inputs are the user's pre-existing catalog, media index and POIs. This
tool never starts the game and only uses the two published asset accessors.
"""
import argparse
import collections
import ctypes as c
import hashlib
import json
import math
import re
from pathlib import Path

project = Path(__file__).resolve().parents[1]
parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument("dll",type=Path,help="Path to backed-up playable collectors_map.dll")
path=parser.parse_args().dll.resolve()
if hashlib.sha256(path.read_bytes()).hexdigest().upper()!='D54E6DB329AEA7F7853BFC759CBD9F1D96E46B17F4C9B64A8C316F7B0B89307B':raise ValueError("DLL hash mismatch")
dll=c.CDLL(str(path))
count=dll.collectors_map_embedded_asset_count_v1
count.argtypes=[]
count.restype=c.c_uint32
get=dll.collectors_map_get_embedded_asset_v1
get.argtypes=[c.c_uint32,*[c.POINTER(t) for t in (c.c_void_p,c.c_size_t)]*2]
get.restype=c.c_int
files={}
for i in range(count()):
 p,q=c.c_void_p(),c.c_void_p()
 a,b=c.c_size_t(),c.c_size_t()
 if get(i,c.byref(p),c.byref(a),c.byref(q),c.byref(b))!=0: raise ValueError("no asset")
 name=c.string_at(p,a.value).decode()
 if name.endswith('.json') or name=='ui/ign-icon-atlas.png':files[name]=c.string_at(q,b.value)

def asset(name):
    return json.loads(files["data/"+name+".json"].decode("utf-8-sig"))

points=asset("places")["pts"]
media=asset("ign-media-index")
# Some media titles have UTF-8 bytes interpreted as Windows-1252.
for items in media.values():
    for row in items:
        if any(c in row[2] for c in ("\xc3","\xc2","\xe2")):
            try:
                row[2]=row[2].encode("cp1252").decode("utf-8")
            except UnicodeError:
                pass
cards=[x for x in asset("catalog")["collectibles"] if x.get("cardSet")]
extra=asset("extra_pois")

def places(key,default):
    pts=points[key]
    for i,ident in enumerate(pts["id"]):
        label=pts.get("t",{}).get(str(i))
        number=pts.get("k",{}).get(str(i),i+1)
        yield ident, label or f"{default} {number:02}", pts["p"][3*i:3*i+3]

groups=collections.defaultdict(list)
class MissingHeight(int):
    """Keep unknown Z distinguishable from measured sea level during import."""
def add(category,group,name,xyz):
    if len(xyz)==2: xyz=[*xyz,MissingHeight(0)]
    assert len(xyz)==3 and all(math.isfinite(x) for x in xyz) and any(xyz[:2])
    groups[category,group].append((" ".join(name.split()),*xyz))

def order(category,names):
    for group in names.split("|"):
        groups[category,group]=[]

card_group="Collectible Cards"
order(card_group,"Los Santos Corkers|Vice City Flamingos|Liberty City Swingers|Vice City Narcos|Los Santos Panic|Liberty City Penetrators|Vice City Manatees|Los Santos Pounders|Liberty City Wrath|Vice City Club de F\u00fatbol|Backyard Wrestling|America's Next Top Hooker|Jack of Hearts|Delights|Nine1Nine|Right Wing: America's Hero|ED Comics Universe|The Legends of Ratface")
locations=list(places("cards","Card"))
card_pos={ident:xyz for ident,_,xyz in locations}
multiplicity=collections.Counter(card.get("placeId") for card in cards)
for card in cards:
    group=card["cardSet"]
    name=card["name"]
    base,_,color=name.rpartition(" (")
    color=color.rstrip(")")
    ident=card.get("placeId")
    if not ident:
        # Ten missing place IDs have unique names in the local media index.
        target=f"{base} - {color}" if base else f"{name} - Standard"
        matches=[row[:2] for row in media["collectible_cards"] if row[2]==target]
        assert len(matches)==1, name
        xyz=matches[0]
    elif multiplicity[ident]>1:
        # For reused IDs the exact set, name and color disambiguate variants.
        matches=[xyz for i,(_,label,xyz) in enumerate(locations)
                 if points["cards"]["s"][str(i)]==group
                 and label.startswith(base+" - ") and label.endswith(color)]
        assert len(matches)==1, name
        xyz=matches[0]
    else:
        xyz=card_pos[ident]
    add(card_group,group,name,xyz)
for rows in groups.values():
    rows.sort()
assert len(groups)==18 and len(cards)==len({r[1:3] for rows in groups.values() for r in rows})==480

treasures="Kenton's Treasures"
for key,group,default in [("doubloons","Gold Doubloon","Gold Doubloon"),("kenton","Shipwreck","Shipwreck")]:
    for _,label,xyz in places(key,default):
        add(treasures,group,label,xyz)
# The shipwreck index supplies an eighth location absent from places.
for x,y,label,*_ in media["kentons_chest"]:
    if label=="Nuestra Se\u00f1ora del Ocio":
        add(treasures,"Shipwreck",label,[x,y])
for x,y,label,*_ in media["collectible_kentons_chest"]:
    add(treasures,"Kenton's Treasure",label,[x,y])
for row in extra:
    if row["subcat"]=="treasures":
        add(treasures,"Kenton's Treasure",row["name"],[row["wx"],row["wy"]])

vehicles="Standout Vehicles"
order(vehicles,"Ultra-Luxe|Street Racer|Stock Car|Race Bikes|Demolition Derby|Mudder|Donks|Lowriders|Hot Rods|Ripped & Shredded|Retro|All-Terrain|Driveshaft Famous|Chopper|Topper|Blinged Up|Girly Pop|Patriot|Swamp Style|Leonida Man|Fine Art|Law & Order|Clout Chaser|Pedal Power|Throwback")
for x,y,label,desc,*_ in media["unique_vehicles"]:
    match=re.search(r"\*\*Collection:\*\* (.+?)\s*#(\d+)",desc)
    assert match, label
    add(vehicles,match[1],label,[x,y])

for category,group,key,default in [
 ("Exploration","Underwater Discoveries","underwater","Underwater Discovery"),
 ("Exploration","Meteorite","meteorites","Meteorite"),
 ("Exploration","Book Swap","book-swaps","Book Swap"),
 ("Exploration","Unique Weapon Variant",None,None),
 ("Exploration","Cocaine Flamingo","flamingos","Cocaine Flamingo"),
 ("Exploration","Magazine, Book, or Comic","reading","Reading Material"),
 ("Exploration","Unique Playlist","playlists","Unique Playlist"),
 ("Exploration","1010 Mural","murals","1010 Mural"),
 ("WAiNK Locations","Landmark","landmarks","Landmark"),
 ("WAiNK Locations","Curiosity","curiosities","Curiosity"),
 ("WAiNK Locations","Sculpture","sculptures","Sculpture"),
 ("WAiNK Locations","Peewee Billboard","billboards","Peewee Billboard"),
 ("WAiNK Locations","No Flusher Tag","no-flusher","No Flusher Tag"),
]:
    if key in ("murals","playlists"):
        # Match the title to a known XYZ point, preserving native elevation.
        index=media["camera" if key=="murals" else "playlist"]
        used=set()
        for _,_,xyz in places(key,default):
            nearest=min(index,key=lambda row:math.dist(row[:2],xyz[:2]))
            assert math.dist(nearest[:2],xyz[:2])<12 and nearest[2] not in used
            used.add(nearest[2])
            add(category,group,nearest[2],xyz)
    elif key is not None:
        for _,label,xyz in places(key,default):
            add(category,group,label,xyz)
    else:
        for x,y,label,*_ in media["unique_weapons"]:
            add(category,group,label,[x,y])

for x,y,label,*_ in sorted(media["ahol_art"],key=lambda x:x[2]):
    group=label.split()[0]
    add("Ahol Street Art","Bucket" if group=="Buckets" else group,label,[x,y])

out=project/"data"/"rail.tsv"
out.parent.mkdir(exist_ok=True)
lines=[]
for (category,group),rows in groups.items():
    assert rows, group
    labels=collections.Counter(r[0] for r in rows)
    seen=collections.Counter()
    for label,x,y,z in rows:
        seen[label]+=1
        if labels[label]>1:
            label+=f" #{seen[label]}"
        lines.append("\t".join(map(str,(category,group,label,x,y,z))))
print(f"{len(lines)} points, {len(groups)} subgroups")
out.write_text("\n".join(lines)+"\n",encoding="utf-8",newline="\n")
