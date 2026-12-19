"""Import optional groups and the supplied dashboard atlas from a verified old build."""
import collections, json, math, re, runpy, sys, struct
from pathlib import Path
src=Path(__file__).with_name('recover_catalog.py')
d=runpy.run_path(str(src))
asset,groups,media,points,project=(d[k] for k in ('asset','groups','media','points','project'))
data=project/'data'
atlas=json.loads(d['files']['ui/ign-icon-atlas-index.json'])
png=d['files']['ui/ign-icon-atlas.png']
width,height=struct.unpack('>II',png[16:24])
(data/'atlas.png').write_bytes(png)
with (data/'atlas.tsv').open('w',encoding='utf8',newline='\n') as f:
 for name,r in sorted(atlas.items()):
    x,y,w,h=[r[k] for k in ('x','y','width','height')]
    assert 0<=x<x+w<=width and 0<=y<y+h<=height
    print(name,x,y,w,h,sep='\t',file=f)
categories={
"Collectible Cards":"collectible_cards","Kenton's Treasures":"collectible_kentons_chest",
"Standout Vehicles":"unique_vehicles","Exploration":"mag_glass","WAiNK Locations":"waink_locations",
"Ahol Street Art":"ahol_art","Stunts":"stunt_jumps","Activities":"activity_racing","Vehicles":"vehicle",
"Robberies":"safes","Style":"unique_style","Weapons":"unique_weapons","Finds":"collectible_watch",
"Food & Drink":"cafes_and_takeout","Missions":"trailer","Properties":"safe_house","Local Places":"camera"}
icons={}
for cat,group in groups:
 icons[cat,group]={
 'Gold Doubloon':'collectible_meteorites','Shipwreck':'kentons_chest',
 'Meteorite':'collectible_doubloons','Book Swap':'magazine','Unique Weapon Variant':'unique_weapons',
 'Cocaine Flamingo':'cocaine_pill_white','Magazine, Book, or Comic':'magazine',
 'Unique Playlist':'playlist','1010 Mural':'camera'}.get(group,categories[cat])
sections={
'Stunts':'stunt-jumps:stunt_jumps base-jumps:base_jumps under-bridges:under_the_bridges knife-flights:knife_flights parachuting:base_jumps',
'Activities':'hoops:basket_ball_hoops pool:pool_tables golf:golf_course minigolf:mini_golf_course arcade:arcade_cabinets fishing:fishing_challenge hunting:hunting shooting-ranges:shooting_ranges gyms:gyms clubs:n1n races:activity_racing drone-races:drone_race meditations:meditation_spot car-meets:vehicle',
'Vehicles':'randy-wishlist:randy_vehicle moses-vehicles:moses_vehicle wyman:wymans_untowables mod-shops:mod_shop pay-n-spray:pay_n_spray gas-stations:gas_station fuel-pumps:gas_station chargers:electric_charge_station car-washes:car_wash rentals:rental_vehicles bus-stops:bus_stops trains:train_station ferries:ferry_terminals car-dealerships:vehicle vehicle-spawns:vehicle',
'Robberies':'safes:safes keypad-doors:safes atm-towables:atms_towable banks:banks big-banks:big_banks atms:atms payday-loans:payday_loans pawn-shops:pawn_shop jewelry:high_end_jewelry labs:cocaine_pill effigies:mag_glass gang-compounds:gang_criminal',
'Style':'clothes:casual_and_streetwear footwear:footwear hair:hair_and_beauty tattoos:tattoos electronics:electronics clothing-pickups:clothes_hanger style-magazines:unique_style tattoo-magazines:tattoo',
'Weapons':'gun-stores:ammu_nations armor-spawns:unique_style',
'Finds':'watches:watch yellow-loot-boxes:collectible_kentons_chest hidden-packages:mag_glass bottles:mag_glass scoops:mag_glass',
'Food & Drink':'convenience:convenience_store fast-food:fast_food cafes:cafes_and_takeout liquor:liquor_store bars:bar street-food:kiosk',
'Missions':'side-missions:trailer contacts:trailer encounters:mag_glass easter-eggs:mag_glass vice-city-portals:mag_glass',
'Properties':'safehouses:safe_house garages:garages garages-for-sale:cash_garage_dropoff',
'Local Places':'marinas:watercraft parking-garages:garages cinemas:camera cities-towns:mag_glass fire-stations:mag_glass hospitals:mag_glass local-landmarks:camera police-stations:mag_glass airports:aircraft_plane helipads:aircraft_helicopter'}
names={i['id']:i['name'] for i in asset('places')['cats']}
by_id=asset('ign-marker-media-by-id')['byId']
extra=collections.defaultdict(list)
for r in asset('extra_pois'):
 extra[r['subcat']].append(r)
 names.setdefault(r['subcat'],r['catName'])
def clean(text):
 return ' '.join(text.replace('\ufffd','-').replace('~','-').split())
def add(cat,g,slug,label,xyz):
 icons[cat,g]=slug
 d['add'](cat,g,clean(label),xyz)
def near(rows,xy):
 return min(((math.dist(xy[:2],r[1:3]),i) for i,r in enumerate(rows)),default=(1e9,-1))
# Join the one treasure with a saved name and wreck but no media coordinates.
treasure_key=("Kenton's Treasures","Kenton's Treasure")
treasure_names=collections.Counter(v['name'] for v in by_id.values() if v['iconSlug']=='collectible_kentons_chest')
missing=treasure_names-collections.Counter(r[0] for r in groups[treasure_key])
assert missing=={'Ornate Pocket Watch':1}
watch,=[r for r in extra['kenton'] if r['name']=='Ornate Pocket Watch (Urca de Santa Sierra)']
add(*treasure_key,'collectible_kentons_chest','Ornate Pocket Watch',[watch['wx'],watch['wy']])
assert not treasure_names-collections.Counter(r[0] for r in groups[treasure_key])
for cat,section in sections.items():
 for pair in section.split():
    key,slug=pair.split(':')
    group=names[key]
    if key=='races':
        # A track can have several events with the same start position.
        types={'hit_n_run_vc':"Hit 'N' Run VC",'mud_club':'Thrillbilly Mud Club',
               'animal_crackers':'Animal Crackers','time_trial':'Racing Challenge','track_race':'Track Races'}
        for r in extra[key]:
            title=r['name']
            if title.startswith("Top Fun Drones") or title.endswith(' - Grayson'):continue
            start,_,end=title.partition(' - ')
            candidates=[v for v in by_id.values() if v['iconSlug'] in types and v['name'].lower().startswith(start.lower()) and v['name'].lower().endswith(' - '+end.lower())]
            if len(candidates)==1:
                slug=candidates[0]['iconSlug']
                title=candidates[0]['name']
            else:slug='time_trial' if 'Trial' in title or 'Stunt Run' in title else 'track_race'
            add(cat,types[slug],slug,title,[r['wx'],r['wy']])
        continue
    if key in ('clothes','jewelry'):
        styles={'Souvenirs & swimwear':'souvenir_swimwear','Casual & streetwear':'casual_and_streetwear',
         'Footwear':'footwear','Sportswear':'sportswear','Formal wear':'formal','Shops':'clothes_hanger',
         'Thrift stores':'thrift','Low-End Jewelry Store':'low_end_jewelry','High-End Jewelry Store':'high_end_jewelry'}
        for i,(_,title,xyz) in enumerate(d['places'](key,group)):
            section_name=points[key]['s'].get(str(i),group)
            if key=='jewelry':
                section_name='Low-End Jewelry Store' if title.lower() in [v['name'].lower() for v in by_id.values() if v['iconSlug']=='low_end_jewelry'] else 'High-End Jewelry Store'
            add(cat,section_name,styles[section_name],title,xyz)
        continue
    if key=='footwear':continue
    old=groups[cat,group]
    if key in points and key!='drone-races':
        for ident,title,xyz in d['places'](key,group):
            if tuple(xyz) not in {r[1:] for r in old}:add(cat,group,slug,title,xyz)
    for r in extra[key] if key not in points or key in ('encounters','easter-eggs','drone-races','banks','rentals') else []:
        if key=='rentals' and r['name'] in {row[0] for row in old}:continue
        xy=[r['wx'],r['wy']]
        dist,i=near(old,xy)
        if dist<3 and key!='drone-races':
            if old[i][0].startswith(group) or old[i][0] in ['Safe','ATM']:
                old[i]=(clean(r['name']),*old[i][1:])
        else:add(cat,group,slug,r['name'],xy)
    if key in ('safes','hoops','meditations','pool','watches','labs','wyman','clothing-pickups','moses-vehicles','randy-wishlist'):
        for x,y,title,*_ in media[slug]:
            dist,i=near(old,[x,y])
            if dist<12: old[i]=(clean(title),*old[i][1:])
            elif key in ('clothing-pickups','moses-vehicles','randy-wishlist'):add(cat,group,slug,title,[x,y])
    assert old,key
# Match the published names to the native gun store XYZs. Crosstown
# shares its shop with a pawn marker and only appears in that native list.
stores=groups['Weapons','Gun stores']
def store_name(s):
    return s.replace('\ufffd',"'").replace('\u2019',"'").replace('Empenos','Empeños')
saved_stores={store_name(r['name'].replace('Empe\ufffdos','Empeños')) for r in by_id.values() if r['iconSlug']=='ammu_nations'}
matched=set()
for r in extra['gun-stores']:
    name=store_name(r['name'])
    assert name in saved_stores,name
    xy=[r['wx'],r['wy']]
    dist,i=near(stores,xy)
    if dist<20:
        assert i not in matched
        matched.add(i)
        stores[i]=(name,*stores[i][1:])
    else:
        pawn,=[p for p in groups['Robberies','Pawn shops'] if p[0]==name and math.dist(p[1:3],xy)<20]
        stores.append(pawn)
assert saved_stores <= {r[0] for r in stores}
gang_icons=dict(zip(['Criminals','Kolt & Associates','San4San','Final Chapter','The Guardia Brothers','Kingfishers','PTT Youngin$','La Polilla Negra','M7'],
                    ['criminal','kolt','san4san','final_chapter','guardia_bros','kingfishers','ppty','polilla_negra','m7']))
for i,(_,title,xyz) in enumerate(d['places']('operations','Operation')):
 g=points['operations']['s'][str(i)]
 add('Robberies',g+' Operations','gang_'+gang_icons[g],title,xyz)
for x,y,title,*_ in media['uncommon_vehicle']:add('Vehicles','Uncommon Vehicles','uncommon_vehicle',title,[x,y])
for r in asset('weapons'):
 if not r['isUnique']:
    name='Laird 350 Sniper (hunter stand)' if r['id']=='weapon-spawn-102' else r['name']
    add('Weapons','Weapon Pickups','unique_weapons',name,[r['wx'],r['wy']])
 elif r["name"] in ("EJ's K17","Brainwasher 1922","Cursed Knife"):
    add('Exploration','Unique Weapon Variant','unique_weapons',r["name"],[r['wx'],r['wy']])
# Do not assign IGN's collectible numbers by array position. Nearby items
# (e.g. the two water-wheel fragments) each need their own coordinate.
def match_places(slug,keys,limit):
    refs=[(k,i,r) for k in keys for i,r in enumerate(groups[k])]
    candidates=sorted((dist,j,i) for j,m in enumerate(media[slug])
        for i,(_,_,row) in enumerate(refs)
        if (dist:=math.dist(m[:2],row[1:3]))<=limit)
    taken=set()
    matches={}
    for dist,j,i in candidates:
        if j in matches or i in taken:continue
        taken.add(i)
        matches[j]=refs[i]
    return matches

for slug,keys,limit in [
    ('unique_style',[('Style','Style Magazines'),('Style','Tattoo Magazines')],12),
    ('cocaine_pill',[('Robberies','Kitty Litter Labs')],55),
    ('watch',[('Finds','Luxury Watches')],36),
    ('waink_locations',[k for k in groups if k[0]=='WAiNK Locations'],140)]:
    matches=match_places(slug,keys,limit)
    assert len(matches)==len(media[slug]),slug
    for j,(k,i,row) in matches.items():
        groups[k][i]=(clean(media[slug][j][2]),*row[1:])

def numbered(slug,key,limit):
    matches=match_places(slug,[key],limit)
    used=set()
    result=[]
    for j,(x,y,title,*_) in enumerate(media[slug]):
        if j in matches:
            _,i,row=matches[j]
            used.add(i)
            pos=row[1:]
        else:
            # A second item can share a site with a known world point.
            # Keep its own published XY rather than reusing the other point.
            pos=(x,y,d['MissingHeight'](0))
        result.append((clean(title),*pos))
    rest=[(i,r) for i,r in enumerate(groups[key]) if i not in used]
    return result,rest

# Flamingo storage order is unrelated to the published numbers. Resolve
# each small cluster jointly so two names never claim the same native XYZ.
def flamingos():
    import itertools
    key=('Exploration','Cocaine Flamingo')
    sites=groups[key]
    names=sorted(media['cocaine_pill_white'],key=lambda m:int(m[2].split()[-1]))
    assert len(sites)==len(names)==125
    assert [m[2] for m in names]==[f'Cocaine Flamingo {i:02}' for i in range(1,126)]
    choices={i:{j:dist**2 for j,r in enumerate(sites)
                if (dist:=math.dist(m[:2],r[1:3]))<=16} for i,m in enumerate(names)}
    assignments={}
    remaining=set(choices)
    while remaining:
        cluster={min(remaining)}
        while True:
            local=set().union(*(choices[i] for i in cluster))
            linked={i for i in remaining if local.intersection(choices[i])}
            assert cluster<=linked
            if linked==cluster:break
            cluster=linked
        assert len(local)==len(cluster)<=6
        order=sorted(cluster)
        cost,pairing=min((sum(choices[i].get(j,math.inf) for i,j in zip(order,p)),p)
                         for p in itertools.permutations(sorted(local)))
        assert math.isfinite(cost)
        assignments.update(zip(order,pairing))
        remaining-=cluster
    assert len(set(assignments.values()))==125
    groups[key]=[(m[2],*sites[assignments[i]][1:]) for i,m in enumerate(names)]
flamingos()

# The saved index labels the seven swaps in a different order from places.
# Keep the precise native XYZ, joining by proximity instead of row number.
swap_key=('Exploration','Book Swap')
reading_key=('Exploration','Magazine, Book, or Comic')
swaps={}
native_reading=list(groups[reading_key])
for x,y,title,*_ in media['magazine']:
    if title.startswith('Book Swap '):
        distance,index=near(groups[swap_key],[x,y])
        assert distance<12 and index not in swaps
        swaps[index]=(title,*groups[swap_key][index][1:])
    elif near(native_reading,[x,y])[0]>20:
        # Additional sites such as the Hamlet magazine rack. Keep each
        # separately selectable, even when several share a single shelf.
        add(*reading_key,'magazine',title,[x,y])
assert len(swaps)==len(groups[swap_key])==7
groups[swap_key]=sorted(swaps.values())
# Eight drop-offs are listed alongside ordinary garages in places. Preserve
# the native grouping and use the exact saved marker identity per site.
garage_icons={r['name']:r['iconSlug'] for r in by_id.values()
              if r['iconSlug'] in ('garages','cash_garage_dropoff')}
assert len(garage_icons)==21
assert set(garage_icons)=={r[0] for k in ('Garages','Garages for sale')
                          for r in groups['Properties',k]}

hoop_key=('Activities','Basketball hoops')
hoops,rest=numbered('basket_ball_hoops',hoop_key,40)
assert len(rest)==1
six_idx,=[int(i) for i,n in points['hoops']['k'].items() if n==6]
assert list(rest[0][1][1:])==points['hoops']['p'][3*six_idx:3*six_idx+3]
six,=[v['name'] for v in by_id.values() if v['iconSlug']=='basket_ball_hoops' and v['name'].startswith('Hoop 6 ')]
hoops.append((six,*rest[0][1][1:]))
groups[hoop_key]=sorted(hoops,key=lambda r:int(r[0].split()[1]))
assert [int(r[0].split()[1]) for r in groups[hoop_key]]==list(range(1,101))

rock_key=('Exploration','Meteorite')
rocks,rest=numbered('collectible_doubloons',rock_key,100)
assert len(rocks)==269 and len(rest)==37
assert len({r[0] for r in rocks})==269
groups[rock_key]=sorted(rocks)
for i,row in rest:
    title=row[0]
    if re.fullmatch(r'Meteorite [0-9]+',title):
        title=f'Local fragment {i+1:03}'
    groups[rock_key].append((title,*row[1:]))
groups["Kenton's Treasures","Gold Doubloon"].sort(key=lambda r:int(r[0].split()[-1]))
# The export uses the collection slug for every standout. Use its explicit
# Type field for the more specific atlas sprites. A collection called
# Chopper, for instance, contains motorcycles, not helicopters.
vehicle_icons={}
for x,y,title,desc,*_ in media['unique_vehicles']:
    kind=re.search(r'\*\*Type:\*\* ([^\r\n]+)',desc)[1].strip()
    slug='unique_vehicles'
    if kind in ('Dirtbike','Chopper','Sportsbike','Superbike','Scooter','Quad Bike','Bicycle'):
        slug='unique_bikes'
    elif kind in ('Yacht','Powerboat','Riverboat','Personal Watercraft'):
        slug='unique_boat'
    elif kind in ('Jet','Plane'):
        slug='unique_plane'
    elif kind=='Helicopter':
        slug='unique_helicopter'
    vehicle_icons[x,y,title]=slug
for key,entries in groups.items():
    if key[0]=='Standout Vehicles':
        kinds={vehicle_icons[x,y,title] for title,x,y,z in entries}
        if len(kinds)==1:icons[key]=next(iter(kinds))
# Assign whole groups before writing the flat catalog. The menu, map preview,
# hover card and tracker then share exactly the same ordering and IDs.
def reorganize():
    global groups,icons,categories
    labels={'Weapons':'Unique Weapons','Vehicles':'Vehicle Services','Style':'Style Collectibles',
            'Finds':'Collectible Finds'}
    categories={labels.get(c,c):slug for c,slug in categories.items()}
    categories.update({'Vehicle Targets':'randy_vehicle','Standard Vehicles':'vehicle',
                       'Standard Weapons':'unique_weapons','Standard Loot':'collectible_kentons_chest',
                       'Style Shops':'clothes_hanger','Special Finds':'uncommon_vehicle'})
    routes={
        'Unique Weapons':['Unique Weapon Variant'],
        'Vehicle Targets':["Randy's Wish List","Vehicles for Moses","Wyman's Cars","Uncommon Vehicles"],
        'Standard Vehicles':['Vehicle spawns','Vehicle rentals'],
        'Standard Weapons':['Weapon Pickups','Body armor'],
        'Standard Loot':['Yellow loot boxes','Scoop Containers','Hidden packages'],
        'Local Places':['Gun stores']}
    targets={g:c for c,names in routes.items() for g in names}
    assert set(targets)<={g for _,g in groups}
    moved={}
    sprites={}
    for (c,g),entries in groups.items():
        dest=targets.get(g,labels.get(c,c))
        if c=='Style' and g not in ('Clothing pickups','Style Magazines','Tattoo Magazines'):
            dest='Style Shops'
        assert (dest,g) not in moved
        moved[dest,g]=entries
        sprites[dest,g]=icons[c,g]
    # Supplementary spawn lists also record some named variants. Only merge
    # a matching name (or a reviewed alias) AND a nearby special location.
    aliases={
        "Martha's Declasse":"Declasse Martha's Vamos",
        'Redneck W-22':'Redneck W-22 Small Game Rifle',
        'Cockroach Xtreme 556 Assault Rifle':'Cockroach Xtreme 556 Carbine Rifle',
        'Scraper VF5C':'Scrapper VF5C Compact Military SMG',
        'Convict Kalinga .50':'Convict Kalinga .50 Cal Pistol',
        'M306 TMR Rifle (Black Eagle Import)':'Black Eagle Import M306 TMR Marksman Elite Rifle',
        'Black Eagle Import Kalinga .50':'Black Eagle Import Kalinga .50 Cal Pistol'}
    for ordinary,g,unique,subgroup,slug in [
        ('Standard Vehicles','Vehicle spawns','Standout Vehicles','Special Vehicles','uncommon_vehicle'),
        ('Standard Weapons','Weapon Pickups','Unique Weapons','Special Weapons','unique_weapons')]:
        special=[r for (cat,_),items in moved.items() if cat==unique for r in items]
        keep=[]
        other=[]
        for r in moved[ordinary,g]:
            name=aliases.get(r[0],r[0])
            if any(name==s[0] and math.dist(r[1:3],s[1:3])<=25 for s in special):
                print('Merged nearby duplicate',r[0])
                continue
            if re.search(r'\b(rare|reward|gold|golden|legendary|unique)\b',r[0],re.I):
                other.append(r)
            else:keep.append(r)
        moved[ordinary,g]=keep
        moved['Special Finds',subgroup]=other
        sprites['Special Finds',subgroup]=slug
    assert set(categories)=={c for c,g in moved}
    groups,icons=moved,sprites
reorganize()

# Reviewed facts only. Keep the public source ID for each decision. Never
# append the whole feed: many points have different names across the maps.
def merge_eggs():
    def normalized(label):
        return re.sub('[^a-z0-9]', '', re.sub(r'^easter egg:\s*','',label.lower()))
    seen=set()
    existing=[r for entries in groups.values() for r in entries]
    key=('Missions','Easter eggs')
    for line in (data/'egg_sources.tsv').read_text('utf8').splitlines():
        action,source,x,y,name,hint=line.split('\t')
        xy=(float(x),float(y))
        assert source not in seen and hint and action in ('add','hint','enrich')
        seen.add(source)
        if action!='add':
            match,=[r for r in groups[key] if r[0]==name and math.dist(r[1:3],xy)<85]
            continue
        assert all(normalized(r[0])!=normalized(name) for r in existing),source
        assert all(math.dist(xy,r[1:3])>0.5 for r in existing),source
        assert all(math.dist(xy,r[1:3])>15 for r in groups[key]),source
        add(*key,'mag_glass',name,xy)
        existing.append(groups[key][-1])
merge_eggs()
with (data/'icons.tsv').open('w',encoding='utf8',newline='\n') as f:
 for cat,icon in categories.items():
    print(cat,'',icon,sep='\t',file=f)
    for (c,g),slug in icons.items():
        if cat==c:
            assert f'g.{slug}.a' in atlas,slug
            print(cat,g,slug,sep='\t',file=f)
specific={
 'Mod shops':dict(zip(['Ledford Motorcycles','Two Wheel Fury Motorsports','Dirt Merchants','Lowballers Customs','Vice Auto Customs','Coastal Auto Care','Whisler Motorsport','Stockyard Speedshop','Vice Vinyl','Rideout Customs','Euroform Automotive','Wasteland Off-Road','Capri Classic'],
 ['mod_shop_'+suffix for suffix in 'ledford 2_wheel_fury dirt lowballers vice_auto coastal whisler stockyard vinyl rideout euroform wasteland capri_classic'.split()])),
 'Clubs':{'The Vault':'the_vault','Delights Cabaret':'delights_cabaret','The Rusty Anchor':'rusty_anchor','Jack of Hearts':'jack_of_hearts'},
 'Contacts':{'Yasmani':'yasmani','Tyrone':'tyrone',"Brian's Lockup":'brian_lockup','Moses':'moses_vehicle','Randy':'randy_vehicle','Kenton':'kentons_chest'},
 'Racing Challenge':{'Thrillbilly Mud Club - Air Time Stunt Run':'mc_air_time_race',
   'Thrillbilly Mud Club - Hill Climb Trial':'mc_hill_climb','Thrillbilly Mud Club - Swamp Run Trial':'mc_swamp_run',
   'Thrillbilly Mud Club - Dirt Track Trial':'mc_track_race','Thrillbilly Mud Club - Oval Trial':'mc_time_trial',
   'Waning Sands - Motocross Stunt Run':'motocross_stunt_run','Mount Kalaga - Cycling Trial':'bike'}
}
out=[]
terrain=[]
mapped=set(icons.values())|set(categories.values())
for cat in categories:
 for (c,g),rows in groups.items():
    if cat!=c:continue
    rows=list(dict.fromkeys(rows))
    counts=collections.Counter(r[0] for r in rows)
    seen=collections.Counter()
    for title,x,y,z in rows:
        vehicle=vehicle_icons[x,y,title] if cat=='Standout Vehicles' else None
        seen[title]+=1
        if counts[title]>1:title+=f" #{seen[title]}"
        slug=vehicle or specific.get(g,{}).get(title,icons[cat,g])
        if cat=='Properties' and g in ('Garages','Garages for sale'):
            slug=garage_icons[title]
        if g=='Tattoo Magazines':slug='unique_style'
        if g=='Track Races':
            for kind,race in [('Elimination Races','elimination_race'),('Demolition Race','demolition_race'),('Keep It PG','keep_it_pg_race'),('Superbikes','superbike_race'),('Supercars','supercar_race')]:
                if kind in title:slug=race
        if g=='Vehicle rentals' and 'LomBike' in title:slug='bike'
        assert f'g.{slug}.a' in atlas
        mapped.add(slug)
        if isinstance(z,d['MissingHeight']): terrain.append(str(len(out)))
        out.append('\t'.join(map(str,(cat,g,title,x,y,z,slug))))
used=collections.Counter(r['iconSlug'] for r in by_id.values())
assert not set(used)-mapped
print(len(mapped),'distinct icons including every one of',len(used),'media types across',len(by_id),'local IGN records')
(data/'expanded.tsv').write_text('\n'.join(out)+'\n',encoding='utf8',newline='\n')
print(len(out),'locations',len(groups),'groups',len(categories),'categories',len(atlas),'sprites')
(data/'terrain.txt').write_text('\n'.join(terrain)+'\n',encoding='ascii',newline='\n')
