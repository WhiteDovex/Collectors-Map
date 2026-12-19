"""Generate per-location hover hints from the verified local catalog backup."""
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


import html, unicodedata

def tidy(s):
    if not s:
        return ''
    if any(c in s for c in ('\xc3','\xc2','\xe2')):
        try:
            # Undefined CP1252 bytes (notably 0x9d in a closing double
            # quote) were retained by the original importer as controls.
            raw=b''.join(bytes([ord(c)]) if 0x80<=ord(c)<=0x9f else c.encode('cp1252') for c in s)
            s=raw.decode('utf8')
        except UnicodeError:
            pass
    return html.unescape(s).replace('\ufffd',"'").strip()

def key(s):
    s=re.sub(r' #\d+$','',tidy(s))
    return re.sub('[^a-z0-9]','',unicodedata.normalize('NFKD',s.casefold()))

def hint(s):
    s=tidy(s)
    m=re.search(r'\*{0,2}Location:\*{0,2}\s*',s,re.I)
    if m:
        wreck=re.match(r'Found at the (.+?)\.\s*$',s[:m.start()])
        s=(wreck[1]+'. ' if wreck else '')+s[m.end():]
    elif s.startswith(('**Treasure:**','**Treasures:**')):
        s='Contains '+', '.join(a.strip()[2:] for a in s.splitlines() if a.startswith('- '))
    elif s.startswith('**'):
        return ''
    s=re.split(r'\n\s*\n|\*\*[^*\n]+:\*\*',s)[0]
    s=re.sub(r'!?\[([^]]*)\]\([^)]*\)',r'\1',s)
    s=re.sub(r'https?://\S+|<[^>]*>|\*+|\|\||_','',s)
    s=' '.join(s.split()).strip(' -#')
    s=re.sub(r'^One Gold Doubloon in the set of Gold Doubloons [\d-]+, [^.]+\. ','',s)
    if len(s)<4 or s.lower() in {'none','n/a','unknown','null','no description','tbd','todo','coming soon'}:
        return ''
    if len(s)>180:
        s=s[:179].rsplit(' ',1)[0].rstrip(' .,;:')+'\u2026'
    return s

media=asset('ign-media-index')
index=collections.defaultdict(list)
coords=collections.defaultdict(list)
for slug,records in media.items():
    for x,y,title,desc,*_ in records:
        text=hint(desc)
        if text:
            k=key(title)
            index[slug,k].append((x,y,text))
            coords[slug].append((x,y,text))
named=collections.defaultdict(set)
for record in asset('ign-marker-media-by-id')['byId'].values():
    text=hint(record.get('description'))
    if text:
        named[record['iconSlug'],key(record['name'])].add(text)
# Several wrecks have no location text but their items name the dive site.
for wreck in ('Bobcat Dive Site','Belpoint Strait','Nuestra Se\u00f1ora del Ocio'):
    items=[t for _,_,t,desc,*_ in media['collectible_kentons_chest'] if wreck in tidy(desc)]
    if items:
        named['kentons_chest',key(wreck)].add('Contains '+', '.join(dict.fromkeys(items)))
extra=collections.defaultdict(list)
regions={'vice':'Vice City','keys':'Leonida Keys','grassrivers':'Grassrivers','kalaga':'Mount Kalaga','gellhorn':'Port Gellhorn'}
for row in asset('extra_pois')+asset('weapons'):
    if row.get('id')=='weapon-spawn-102':
        extra[key('Laird 350 Sniper (hunter stand)')].append((row['wx'],row['wy'],'Inside the elevated wooden hunting stand, on the floor beside the chair.'))
        continue
    region=tidy(row.get('region'))
    text=hint(row.get('desc') or row.get('description')) or regions.get(region,region.title())
    if text:
        extra[key(row['name'])].append((row['wx'],row['wy'],text))
rows=[line.split('\t') for line in (project/'data/expanded.tsv').read_text(encoding='utf8').splitlines()]
suffix={'stunt_jumps':'stuntjump','knife_flights':'knifeflight','base_jumps':'basejump'}
by_location={'collectible_cards':18,'base_jumps':16,
             'magazine':16,'safes':10,'clothes_hanger':10,'wymans_untowables':22}
result=['']*len(rows)
used=collections.defaultdict(set)
pending=collections.defaultdict(list)
for i,(category,group,title,x,y,z,slug) in enumerate(rows):
    x,y=float(x),float(y)
    if category=='Standout Vehicles':
        slug='unique_vehicles'
    k=key(title)
    if slug=='cocaine_pill_white':
        hits=index[slug,k]
        if hits:
            assert len(hits)==1 and math.dist(hits[0][:2],(x,y))<=16
            result[i]=hits[0][2]
    else:
        for name in (k,k+suffix.get(slug,'')):
            hits=index[slug,name]
            if hits:
                match=min(hits,key=lambda v:math.dist(v[:2],(x,y)))
                # Bridge coordinates can denote different ends of a crossing.
                limit=530 if slug=='under_the_bridges' else 150
                if math.dist(match[:2],(x,y))<=limit:
                    used[slug].add(match)
                    result[i]=match[2]
                    break
            if len(named[slug,name])==1 and not hits and slug not in ('collectible_doubloons','magazine'):
                result[i]=next(iter(named[slug,name]))
                break
    if not result[i] and slug in by_location:
        pending[slug].append((i,x,y))
    if not result[i]:
        matches=extra.get(k,[])
        if matches:
            match=min(matches,key=lambda v:math.dist(v[:2],(x,y)))
            if math.dist(match[:2],(x,y))<=20:
                result[i]=match[2]
        if key(result[i])==k:
            result[i]=''

# Do not reuse a single hint for adjacent locations. Prefer exact names
# above, then pair remaining same-type sites with close published positions.
for slug,items in pending.items():
    candidates=sorted((d,i,v) for i,x,y in items for v in coords[slug]
                      if v not in used[slug] and (d:=math.dist((x,y),v[:2]))<=by_location[slug])
    for d,i,v in candidates:
        if not result[i] and v not in used[slug]:
            result[i]=v[2]
            used[slug].add(v)

for line in (project/'data/egg_sources.tsv').read_text('utf8').splitlines():
    action,source,x,y,name,text=line.split('\t')
    i,=[i for i,r in enumerate(rows) if r[1]=='Easter eggs' and r[2]==name
        and math.dist((float(x),float(y)),(float(r[3]),float(r[4])))<85]
    if action=='enrich':
        assert source=='waink-curiosity-070' and 'dog' in result[i],source
    else:
        assert not result[i] or result[i]==text,source
    result[i]=text
assert len(rows)==len(result)==10033
assert all(not re.search(r'[\t\r\n]|https?://',s) and len(s)<=180 for s in result)
assert any(r[2]=='Western Dirt Rocket Zombie Bobber' and 'Forest Mill Rd' in s for r,s in zip(rows,result))
assert sum(bool(s) for r,s in zip(rows,result) if r[1]=='Gold Doubloon')==99
(project/'data/hover.tsv').write_text(''.join(f'{i}\t{s}\n' for i,s in enumerate(result)),encoding='utf8',newline='\n')
print(sum(bool(s) for s in result),'hints for',len(rows),'locations')
