//! Native collection catalog, generated from the prior mod's local assets by
//! tools/expand.py. The installed DLL needs no external data files.
use crate::rail_logic::Row;
use std::sync::OnceLock;

const TITLE: &str = "Collectors Map";
const PAGE: usize = 48;
static ROOT: OnceLock<Entry> = OnceLock::new();

struct Entry {
    id: u32,
    icon: [u16; 4],
    label: String,
    world: Option<[f32; 3]>,
    children: Vec<Entry>,
}

impl Entry {
    fn group(label: &str, icon: [u16; 4]) -> Self {
        Self {
            id: u32::MAX,
            icon,
            label: label.into(),
            world: None,
            children: Vec::new(),
        }
    }

    fn branch(&mut self, label: &str, icon: [u16; 4]) -> &mut Self {
        let i = self
            .children
            .iter()
            .position(|entry| entry.label == label)
            .unwrap_or_else(|| {
                self.children.push(Self::group(label, icon));
                self.children.len() - 1
            });
        &mut self.children[i]
    }

    fn paginate(&mut self) {
        for entry in &mut self.children {
            entry.paginate()
        }
        let count = self.children.len();
        if count <= PAGE {
            return;
        }
        let mut entries = std::mem::take(&mut self.children);
        // The local places file also contains unnamed fragments. Keep
        // them separate from the non-contiguous numbered IGN records.
        let numbered = self.label == "Meteorite";
        let local = if numbered {
            let end = entries
                .iter()
                .take_while(|r| {
                    r.label
                        .strip_prefix("Meteorite ")
                        .is_some_and(|n| n.parse::<u16>().is_ok())
                })
                .count();
            entries.split_off(end)
        } else {
            Vec::new()
        };
        let count = entries.len();
        let mut items = entries.into_iter();
        for start in (0..count).step_by(PAGE) {
            let children: Vec<_> = items.by_ref().take(PAGE).collect();
            let label = if numbered {
                format!(
                    "{}–{}",
                    children[0].label,
                    children
                        .last()
                        .unwrap()
                        .label
                        .trim_start_matches("Meteorite ")
                )
            } else {
                format!("{} {}–{}", self.label, start + 1, (start + PAGE).min(count))
            };
            self.children.push(Self {
                id: u32::MAX,
                icon: self.icon,
                label,
                world: None,
                children,
            });
        }
        if !local.is_empty() {
            self.children.push(Self {
                id: u32::MAX,
                icon: self.icon,
                label: "Other fragments".into(),
                world: None,
                children: local,
            });
        }
    }
}

// Bit 15 of tile X requests the neutral rendering in bridge/icons.cpp.
const NEUTRAL: u16 = 0x8000;
pub(crate) fn map_tile(mut glyph: [u16; 4]) -> [u16; 4] {
    let style = glyph[0] & NEUTRAL;
    glyph[0] &= !NEUTRAL;
    use std::collections::HashMap;
    static TILES: OnceLock<HashMap<[u16; 4], [u16; 4]>> = OnceLock::new();
    let mut tile = *TILES
        .get_or_init(|| {
            let mut menu = HashMap::new();
            let mut pins = HashMap::new();
            for line in include_str!("../data/atlas.tsv").lines() {
                let mut fields = line.split('\t');
                let mut key = fields.next().unwrap().split('.');
                let kind = key.next().unwrap();
                let slug = key.next().unwrap();
                let tile: [u16; 4] =
                    std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
                if kind == "m" {
                    pins.insert(slug, tile);
                } else {
                    menu.insert(slug, tile);
                }
            }
            menu.into_iter()
                .filter_map(|(name, rect)| Some((rect, *pins.get(name)?)))
                .collect()
        })
        .get(&glyph)
        .unwrap_or(&glyph);
    tile[0] |= style;
    tile
}

// Raw source IDs are also used by terrain, progress and hover data.
// A route changes display order only. "=" records retire aliases.
#[derive(Clone, Copy)]
struct Route {
    id: usize,
    source: &'static str,
    path: &'static str,
    label: &'static str,
    hint: &'static str,
}
fn routes() -> impl Iterator<Item = Route> {
    parse_routes(include_str!("../data/egg_routes.tsv"))
}
fn random_routes() -> impl Iterator<Item = Route> {
    parse_routes(include_str!("../data/random_routes.tsv"))
}
fn parse_routes(data: &'static str) -> impl Iterator<Item = Route> {
    data.lines().map(|line| {
        let mut f = line.split('\t');
        Route {
            id: f.next().unwrap().parse().unwrap(),
            source: f.next().unwrap(),
            path: f.next().unwrap(),
            label: f.next().unwrap(),
            hint: f.next().unwrap(),
        }
    })
}

fn all_routes() -> impl Iterator<Item = Route> {
    routes().chain(random_routes())
}

fn random_theme(title: &str) -> &'static str {
    let title = title.to_ascii_lowercase();
    if title.starts_with("random encounters ") {
        return "Unlabelled map markers";
    }
    if [
        "alien",
        "ufo",
        "ghost",
        "skunk ape",
        "bigfoot",
        "swamp monster",
        "witch",
        "paranormal",
        "satan",
        "ritual",
        "hollow earth",
        "spaceship",
        "dream",
    ]
    .iter()
    .any(|word| title.contains(word))
    {
        return "Strange & paranormal";
    }
    if [
        "bear",
        "dog",
        "cow",
        "gator",
        "alligator",
        "tiger",
        "iguana",
        "snake",
        "whale",
        "deer",
        "panther",
        "raccoon",
        "goose",
        "boar",
        "crocodile",
        "ape",
        "animal",
        "pet",
        "cat",
        "chicken",
        "pig",
        "wildlife",
        "fish",
        "shark",
        "parrot",
        "eagle",
        "horse",
        "dolphin",
        "turtle",
        "monkey",
    ]
    .iter()
    .any(|word| title.contains(word))
    {
        return "Animals & wildlife";
    }
    if [
        "challenge",
        "contest",
        "race",
        "rally",
        "target practice",
        "stunt",
        "trick",
        "performer",
        "fitness",
        "jump together",
        "apple shot",
        "mud pit",
        "wheelie",
        "choke-out",
    ]
    .iter()
    .any(|word| title.contains(word))
    {
        return "Challenges & competitions";
    }
    if [
        "robber",
        "robbery",
        "robbed",
        "thief",
        "theft",
        "mug",
        "carjack",
        "car jacking",
        "shoot",
        "gang",
        "police",
        "cop",
        "arrest",
        "bank",
        "hostage",
        "kidnap",
        "heist",
        "stash",
        "hitman",
        "drug",
        "gunpoint",
        "burglary",
        "prisoner",
        "murder",
        "killer",
        "ambush",
        "assault",
        "beating",
        "revenge",
        "crime",
        "biker",
        "dealer",
        "criminal",
        "taser",
        "sniper",
        "homicide",
        "undercover",
        "wanted",
        "loot",
        "attack",
        "fight",
        "thug",
        "thieves",
        "thieving",
        "the hunt",
    ]
    .iter()
    .any(|word| title.contains(word))
    {
        return "Crime & trouble";
    }
    if [
        "car",
        "truck",
        "van",
        "vehicle",
        "crash",
        "accident",
        "broken-down",
        "broken down",
        "stranded",
        "stuck",
        "roadside",
        "delivery",
        "tow truck",
        "rescue",
        "help ",
        "wounded",
        "injured",
        "fire",
        "plane",
        "boat",
        "driver",
        "ride",
        "push",
        "jump-start",
        "jump start",
        "traffic",
        "motorway",
        "highway",
        "fuel",
    ]
    .iter()
    .any(|word| title.contains(word))
    {
        return "Roadside & vehicle encounters";
    }
    "People & local stories"
}

fn numbered_family(title: &str) -> Option<&str> {
    if let Some((family, suffix)) = title.rsplit_once(" #")
        && !suffix.is_empty()
        && suffix.chars().all(|c| c.is_ascii_digit())
    {
        return Some(family);
    }
    for suffix in [" (2nd encounter)", " (3rd encounter)", " (4th encounter)"] {
        if let Some(family) = title.strip_suffix(suffix) {
            return Some(family);
        }
    }
    None
}

fn random_family_label(family: &str) -> String {
    if family.eq_ignore_ascii_case("Skunk Ape Effigy") {
        "Skunk Ape Effigies (choose any 3)".into()
    } else {
        family.into()
    }
}

fn build() -> Entry {
    let mut root = Entry::group(TITLE, [0; 4]);
    use std::collections::HashMap;
    let mut atlas = HashMap::new();
    for line in include_str!("../data/atlas.tsv").lines() {
        let mut fields = line.split('\t');
        let key = fields.next().unwrap();
        let rect: [u16; 4] = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
        if let Some(slug) = key.strip_prefix("g.").and_then(|s| s.strip_suffix(".a")) {
            atlas.insert(slug, rect);
        }
    }
    let mut icons = HashMap::new();
    for line in include_str!("../data/icons.tsv").lines() {
        let mut f = line.split('\t');
        let key = (f.next().unwrap(), f.next().unwrap());
        let mut tile = atlas[f.next().unwrap()];
        if key.0.starts_with("Standard ") {
            tile[0] |= NEUTRAL;
        }
        icons.insert(key, tile);
    }
    let all: Vec<_> = include_str!("../data/expanded.tsv")
        .lines()
        .map(|line| line.split('\t').collect::<Vec<_>>())
        .collect();
    let mut families = HashMap::<String, usize>::new();
    for row in &all {
        if row.get(0) == Some(&"Missions") && row.get(1) == Some(&"Random encounters") {
            if let Some(family) = row.get(2).and_then(|title| numbered_family(title)) {
                *families.entry(family.to_ascii_lowercase()).or_default() += 1;
            }
        }
    }
    let mut routed: HashMap<_, _> = all_routes().map(|r| (r.id, (r.source, None))).collect();
    let random_icon = icons[&("Missions", "Random encounters")];
    for (id, fields) in all.iter().enumerate() {
        let (Some(&cat), Some(&group), Some(&label)) =
            (fields.first(), fields.get(1), fields.get(2))
        else {
            continue;
        };
        let mut fields = fields.iter().skip(3);
        let pos = std::array::from_fn(|_| {
            fields
                .next()
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(f32::NAN)
        });
        let Some(slug) = fields.next() else { continue };
        if fields.next().is_some() || !pos.iter().all(|f| f.is_finite()) {
            continue;
        }
        let icon = icons[&(cat, group)];
        let entry = Entry {
            id: id as u32,
            icon: {
                let mut tile = atlas[slug];
                if cat.starts_with("Standard ") {
                    tile[0] |= NEUTRAL;
                }
                tile
            },
            label: label.into(),
            world: Some(pos),
            children: Vec::new(),
        };
        if let Some((source, slot)) = routed.get_mut(&id) {
            assert_eq!(label, *source, "stale catalog route {id}");
            *slot = Some(entry);
        } else if cat == "Missions" && group == "Random encounters" {
            let encounter = root
                .branch("Missions", icons[&("Missions", "")])
                .branch("Random encounters", random_icon);
            let theme = random_theme(label);
            let family = numbered_family(label)
                .filter(|f| families.get(&f.to_ascii_lowercase()).copied().unwrap_or(0) > 1);
            let parent = encounter.branch(theme, random_icon);
            if let Some(family) = family {
                parent
                    .branch(&random_family_label(family), random_icon)
                    .children
                    .push(entry);
            } else {
                parent
                    .branch("One-off encounters", random_icon)
                    .children
                    .push(entry);
            }
        } else {
            root.branch(cat, icons[&(cat, "")])
                .branch(group, icon)
                .children
                .push(entry);
        }
    }
    let icon = icons[&("Missions", "Easter eggs")];
    let eggs = root
        .branch("Missions", icons[&("Missions", "")])
        .branch("Easter eggs", icon);
    for route in routes().filter(|r| r.path != "=") {
        let mut item = routed.remove(&route.id).unwrap().1.unwrap();
        item.label = route.label.into();
        let mut parent = &mut *eggs;
        for part in route.path.split('/') {
            parent = parent.branch(part, icon);
        }
        parent.children.push(item);
    }
    let encounters = root
        .branch("Missions", icons[&("Missions", "")])
        .branch("Random encounters", random_icon);
    for route in random_routes().filter(|r| r.path != "=") {
        let mut item = routed.remove(&route.id).unwrap().1.unwrap();
        item.label = route.label.into();
        let mut parent = &mut *encounters;
        for part in route.path.split('/') {
            parent = parent.branch(part, random_icon);
        }
        parent.children.push(item);
    }
    encounters
        .children
        .sort_by_key(|entry| match entry.label.as_str() {
            "Storylines" => 0,
            "Animals & wildlife" => 1,
            "Challenges & competitions" => 2,
            "Crime & trouble" => 3,
            "People & local stories" => 4,
            "Roadside & vehicle encounters" => 5,
            "Strange & paranormal" => 6,
            "Unlabelled map markers" => 7,
            _ => 8,
        });
    root.paginate();
    root
}

#[derive(Clone, Copy)]
pub(crate) struct Point {
    pub id: u32,
    pub xyz: [f32; 3],
    pub icon: [u16; 4],
}
// Each branch is a slice of the same flat catalog. The UI thread never
// traverses the tree or allocates a copy of the marker list when hovering.
pub(crate) fn points(path: &[usize]) -> &'static [Point] {
    type Ranges = std::collections::HashMap<Vec<usize>, std::ops::Range<usize>>;
    static INDEX: OnceLock<(Vec<Point>, Ranges)> = OnceLock::new();
    fn collect(node: &Entry, path: &mut Vec<usize>, items: &mut Vec<Point>, ranges: &mut Ranges) {
        let start = items.len();
        for (i, c) in node.children.iter().enumerate() {
            if let Some(xyz) = c.world {
                items.push(Point {
                    id: c.id,
                    xyz,
                    icon: map_tile(c.icon),
                });
            } else {
                path.push(i);
                collect(c, path, items, ranges);
                path.pop();
            }
        }
        ranges.insert(path.clone(), start..items.len());
    }
    let (items, ranges) = INDEX.get_or_init(|| {
        let mut items = Vec::new();
        let mut ranges = Ranges::new();
        collect(
            ROOT.get_or_init(build),
            &mut Vec::new(),
            &mut items,
            &mut ranges,
        );
        (items, ranges)
    });
    ranges.get(path).map_or(&[], |range| &items[range.clone()])
}
pub(crate) fn overview_index(id: usize) -> Option<usize> {
    static INDEX: OnceLock<Vec<Option<usize>>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            let mut index = vec![None; details().len()];
            for (i, p) in points(&[]).iter().enumerate() {
                index[p.id as usize] = Some(i);
            }
            index
        })
        .get(id)
        .copied()
        .flatten()
}
pub fn preload() {
    let _ = points(&[]);
    let _ = details();
    crate::progress::start();
}

use std::ffi::CString;
pub(crate) struct Details {
    pub title: CString,
    pub category: CString,
    pub hint: CString,
}
pub(crate) fn details() -> &'static [Details] {
    static INFO: OnceLock<Vec<Details>> = OnceLock::new();
    INFO.get_or_init(|| {
        let mut rows: Vec<_> = include_str!("../data/expanded.tsv")
            .lines()
            .map(|line| {
                let mut fields = line.split('\t');
                let category = fields.next().unwrap();
                let group = fields.next().unwrap();
                let title = fields.next().unwrap();
                Details {
                    title: CString::new(title).unwrap_or_default(),
                    category: CString::new(if title == group { category } else { group })
                        .unwrap_or_default(),
                    hint: CString::default(),
                }
            })
            .collect();
        for line in include_str!("../data/hover.tsv").lines() {
            if let Some((id, hint)) = line.split_once('\t')
                && let Ok(i) = id.parse::<usize>()
                && let Some(row) = rows.get_mut(i)
            {
                row.hint = CString::new(hint).unwrap_or_default();
            }
        }
        for route in routes().filter(|r| r.path != "=") {
            let row = &mut rows[route.id];
            let name = route.path.rsplit('/').next().unwrap();
            row.category = CString::new(name).unwrap();
            if route.path.starts_with("Quest Lines/") {
                row.title = CString::new(route.label).unwrap();
            }
            if !route.hint.is_empty() {
                row.hint = CString::new(route.hint).unwrap();
            }
        }
        for route in random_routes().filter(|r| r.path != "=") {
            let row = &mut rows[route.id];
            row.category = CString::new(route.path.rsplit('/').next().unwrap())
                .unwrap_or_default();
            if route.source != route.label {
                row.title = CString::new(route.label).unwrap_or_default();
            }
        }
        for (id, line) in include_str!("../data/expanded.tsv").lines().enumerate() {
            let mut fields = line.split('\t');
            if fields.next() != Some("Missions") || fields.next() != Some("Random encounters") {
                continue;
            }
            let Some(title) = fields.next() else { continue };
            if numbered_family(title).is_some()
                && !random_routes().any(|r| r.id == id && r.path != "=")
            {
                let hint = if title.starts_with("Skunk Ape Effigy #") {
                    "There are 11 mapped effigy spots. Find any 3; the numbered locations are alternatives, not steps in order."
                } else {
                    "The number identifies a mapped sighting. These locations can be visited in any order; they are not numbered steps in a quest."
                };
                rows[id].hint = CString::new(hint).unwrap_or_default();
            }
        }
        rows
    })
}

fn lookup(path: &[usize]) -> Option<&'static Entry> {
    path.iter()
        .try_fold(ROOT.get_or_init(build), |entry, &i| entry.children.get(i))
}

pub fn title(path: &[usize]) -> String {
    lookup(path).map_or_else(|| TITLE.into(), |entry| entry.label.clone())
}

pub fn rows(path: &[usize]) -> Vec<Row> {
    let Some(node) = lookup(path) else {
        return Vec::new();
    };
    node.children
        .iter()
        .map(|entry| Row {
            icon: entry.icon,
            label: entry.label.clone(),
            world: entry.world,
            has_children: !entry.children.is_empty(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    #[test]
    fn overview_and_every_submenu_share_locations_in_display_order() {
        fn visit(path: &mut Vec<usize>) -> usize {
            let mut n = 0;
            let locations = points(path);
            for (i, row) in rows(path).into_iter().enumerate() {
                if let Some(xyz) = row.world {
                    assert_eq!(locations[n].xyz, xyz);
                    assert_eq!(locations[n].icon, map_tile(row.icon));
                    n += 1;
                } else {
                    path.push(i);
                    n += visit(path);
                    path.pop();
                }
            }
            assert_eq!(n, locations.len());
            n
        }
        assert_eq!(
            visit(&mut vec![]),
            include_str!("../data/expanded.tsv").lines().count()
                - all_routes().filter(|r| r.path == "=").count()
        );
        assert_eq!(points(&[1, 0]).len(), 99);
        assert_eq!(points(&[1, 0, 2]).len(), 3);
        assert!(points(&[usize::MAX]).is_empty());
    }
    #[test]
    fn metadata_matches_every_catalog_row() {
        let all = points(&[]);
        let labels = details();
        assert_eq!(
            all.len() + all_routes().filter(|r| r.path == "=").count(),
            labels.len()
        );
        for (i, p) in all.iter().enumerate() {
            assert_eq!(overview_index(p.id as usize), Some(i));
            assert!(!labels[p.id as usize].title.is_empty());
        }
        for &cat in &[0, 1, 2] {
            for p in points(&[cat]) {
                assert!(!labels[p.id as usize].hint.is_empty());
            }
        }
    }
    #[test]
    fn flamingo_numbers_follow_map_locations_across_pages() {
        let group = rows(&[3])
            .iter()
            .position(|r| r.label == "Cocaine Flamingo")
            .unwrap();
        let pins = points(&[3, group]);
        assert_eq!(pins.len(), 125);
        for (i, pin) in pins.iter().enumerate() {
            let info = &details()[pin.id as usize];
            assert_eq!(
                info.title.to_str().unwrap(),
                format!("Cocaine Flamingo {:02}", i + 1)
            );
        }
        assert_eq!(pins[2].xyz, [-5319., 8097., 0.]);
        assert!(
            details()[pins[2].id as usize]
                .hint
                .to_str()
                .unwrap()
                .contains("shipping containers")
        );
        assert_eq!(pins[25].xyz, [14., -1649., 3.]);
        assert_eq!(pins[26].xyz, [17., -1648., 3.]);
    }
    #[test]
    fn reviewed_eggs_are_unique_and_reach_their_hints() {
        let missions = rows(&[])
            .iter()
            .position(|r| r.label == "Missions")
            .unwrap();
        let group = rows(&[missions])
            .iter()
            .position(|r| r.label == "Easter eggs")
            .unwrap();
        let eggs = points(&[missions, group]);
        assert_eq!(eggs.len(), 334);
        let raw: Vec<_> = include_str!("../data/expanded.tsv").lines().collect();
        let hints: Vec<_> = include_str!("../data/hover.tsv").lines().collect();
        let mut used = HashSet::new();
        for r in routes() {
            assert!(used.insert(r.id));
            if r.path == "=" {
                assert!(overview_index(r.id).is_none());
                assert!(eggs.iter().any(|p| p.id == r.label.parse::<u32>().unwrap()));
            } else {
                assert!(eggs.iter().any(|p| p.id as usize == r.id));
                if r.path.starts_with("Quest Lines/") {
                    assert!(!details()[r.id].hint.is_empty());
                }
            }
        }
        for (id, row) in raw.iter().enumerate() {
            if matches!(
                row.split('\t').nth(1),
                Some("Easter eggs" | "Vice City Portals")
            ) {
                assert!(used.contains(&id));
            }
        }
        assert!(
            !rows(&[missions])
                .iter()
                .any(|r| r.label == "Vice City Portals")
        );
        assert_eq!(
            points(&[missions, group, 0, 0])
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>(),
            [6814, 7002, 7004, 6816]
        );
        assert_eq!(
            points(&[missions, group, 0, 1])
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>(),
            (6797..6811).collect::<Vec<_>>()
        );
        let mut sources = std::collections::HashSet::new();
        let mut targets = std::collections::HashSet::new();
        let mut added = 0;
        for line in include_str!("../data/egg_sources.tsv").lines() {
            let f: Vec<_> = line.split('\t').collect();
            assert!(sources.insert(f[1]));
            let matches: Vec<_> = eggs
                .iter()
                .filter(|p| raw[p.id as usize].split('\t').nth(2) == Some(f[4]))
                .collect();
            assert_eq!(matches.len(), 1, "{}", f[4]);
            let p = matches[0];
            assert!(targets.insert(p.id));
            assert_eq!(hints[p.id as usize].split_once('\t').unwrap().1, f[5]);
            let hint = routes()
                .find(|r| r.id == p.id as usize && !r.hint.is_empty())
                .map_or(f[5], |r| r.hint);
            assert_eq!(details()[p.id as usize].hint.to_bytes(), hint.as_bytes());
            if f[0] == "add" {
                added += 1;
                assert_eq!(
                    p.xyz[..2],
                    [f[2].parse::<f32>().unwrap(), f[3].parse::<f32>().unwrap()]
                );
                assert!(points(&[]).iter().all(|other| other.id == p.id
                    || (p.xyz[0] - other.xyz[0]).hypot(p.xyz[1] - other.xyz[1]) > 0.5));
            }
        }
        assert_eq!((added, targets.len()), (20, 52));
    }

    #[test]
    fn random_encounters_are_grouped_without_implying_order_for_sightings() {
        let missions = rows(&[])
            .iter()
            .position(|r| r.label == "Missions")
            .unwrap();
        let random = rows(&[missions])
            .iter()
            .position(|r| r.label == "Random encounters")
            .unwrap();
        let branches = rows(&[missions, random]);
        assert!(branches.iter().all(|r| r.world.is_none()));
        assert!(branches.iter().any(|r| r.label == "Animals & wildlife"));
        assert!(branches.iter().any(|r| r.label == "Unlabelled map markers"));
        let storylines = branches
            .iter()
            .position(|r| r.label == "Storylines")
            .unwrap();
        let conspiracy = rows(&[missions, random, storylines])
            .iter()
            .position(|r| r.label == "Alien Conspiracy Ranter")
            .unwrap();
        assert_eq!(
            points(&[missions, random, storylines, conspiracy])
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>(),
            [6035, 5674]
        );
        let bud = rows(&[missions, random, storylines])
            .iter()
            .position(|r| r.label == "Bud and the Falling Satellite")
            .unwrap();
        assert_eq!(
            points(&[missions, random, storylines, bud])
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>(),
            [5680, 6285]
        );
        let raw: Vec<_> = include_str!("../data/expanded.tsv").lines().collect();
        for (id, line) in raw.iter().enumerate() {
            if line.split('\t').nth(1) == Some("Random encounters") {
                assert!(
                    all_routes().any(|r| r.id == id)
                        || points(&[missions, random])
                            .iter()
                            .any(|p| p.id as usize == id),
                    "random marker {id}"
                );
            }
        }
        for route in random_routes().filter(|r| r.path == "=") {
            assert!(overview_index(route.id).is_none());
            let target = route.label.parse::<u32>().unwrap();
            assert!(points(&[]).iter().any(|p| p.id == target));
        }
        let families = branches
            .iter()
            .position(|r| r.label == "People & local stories")
            .unwrap();
        assert!(
            rows(&[missions, random, families])
                .iter()
                .any(|r| r.label == "Dumpster Lawyer" && r.has_children)
        );
    }
    #[test]
    fn kenton_order_and_numbered_doubloons() {
        assert_eq!(rows(&[])[1].label, "Kenton's Treasures");
        assert_eq!(
            rows(&[1])
                .iter()
                .map(|r| r.label.as_str())
                .collect::<Vec<_>>(),
            ["Gold Doubloon", "Shipwreck", "Kenton's Treasure"]
        );
        let mut i = 0;
        for p in 0..rows(&[1, 0]).len() {
            for r in rows(&[1, 0, p]) {
                i += 1;
                assert_eq!(r.label, format!("Gold Doubloon {i:02}"));
                assert_eq!(r.icon, [768, 192, 96, 96]);
                assert_eq!(map_tile(r.icon), [480, 1332, 60, 60]);
                assert!(r.world.is_some());
            }
        }
        assert_eq!(i, 99);
    }
    #[test]
    fn standout_map_icons_follow_vehicle_type() {
        let all = points(&[2]);
        for (tile, count) in [
            ([840, 1272, 60, 60], 167),
            ([1320, 1332, 60, 60], 42),
            ([1260, 1332, 60, 60], 17),
            ([720, 1272, 60, 60], 3),
            ([0, 1392, 60, 60], 8),
        ] {
            assert_eq!(all.iter().filter(|p| p.icon == tile).count(), count);
        }
        for (index, row) in rows(&[2]).into_iter().enumerate() {
            if matches!(row.label.as_str(), "Race Bikes" | "Chopper" | "Pedal Power") {
                assert_eq!(map_tile(row.icon), [1320, 1332, 60, 60]);
                assert!(
                    points(&[2, index])
                        .iter()
                        .all(|p| p.icon == map_tile(row.icon))
                );
            }
        }
    }

    #[test]
    fn street_racer_uses_vehicle_markers() {
        let group = rows(&[2])
            .iter()
            .position(|r| r.label == "Street Racer")
            .unwrap();
        let cars = rows(&[2, group]);
        assert_eq!(cars.len(), 13);
        assert!(
            cars.iter()
                .all(|r| r.world.is_some() && map_tile(r.icon) == [840, 1272, 60, 60])
        );
    }
    #[test]
    fn cards_include_every_color_variant() {
        let sets = rows(&[0]);
        assert_eq!(sets.len(), 18);
        assert_eq!(sets[0].label, "Los Santos Corkers");
        assert_eq!(sets[1].label, "Vice City Flamingos");
        assert_eq!(rows(&[0, 0])[0].world, Some([-5106., 4250., 14.]));
        let mut positions = HashSet::new();
        for i in 0..sets.len() {
            let cards = rows(&[0, i]);
            assert_eq!(
                cards.len(),
                [
                    24, 24, 24, 24, 24, 24, 24, 24, 24, 30, 12, 24, 36, 18, 36, 36, 36, 36
                ][i]
            );
            for row in cards {
                let [x, y, _] = row.world.unwrap();
                assert!(
                    positions.insert((x.to_bits(), y.to_bits())),
                    "{}",
                    row.label
                );
            }
        }
        assert_eq!(positions.len(), 480);
    }
    #[test]
    fn all_vehicle_collections_match() {
        let sizes: Vec<_> = (0..rows(&[2]).len()).map(|i| rows(&[2, i]).len()).collect();
        assert_eq!(
            sizes,
            vec![
                12, 13, 7, 5, 6, 6, 5, 5, 10, 11, 14, 14, 8, 7, 6, 15, 15, 11, 10, 22, 15, 4, 7, 6,
                3
            ]
        );
        assert_eq!(sizes.iter().sum::<usize>(), 237);
    }
    #[test]
    fn saved_index_locations_and_garage_icons() {
        let swaps = rows(&[3, 2]);
        assert_eq!(swaps.len(), 7);
        assert_eq!(swaps[0].label, "Book Swap 1");
        assert_eq!(swaps[0].world, Some([-5030., -3157., 3.]));
        assert_eq!(swaps[6].world, Some([-6658., 57., 8.]));
        let reading = points(&[3, 4]);
        assert_eq!(reading.len(), 102);
        for x in [-2225.8, -2222.5, -2219.3] {
            assert!(reading.iter().any(|r| r.xyz[0] == x));
        }
        let ordinary = rows(&[15, 1]);
        let sale = rows(&[15, 2]);
        let icon = |name: &str| {
            ordinary
                .iter()
                .chain(&sale)
                .find(|r| r.label == name)
                .unwrap()
                .icon
        };
        assert_eq!(icon("Domestic Timbers"), icon("7th Avenue Garage"));
        assert_ne!(
            map_tile(icon("Domestic Timbers")),
            map_tile(icon("Pegassi Residences Garage"))
        );
    }

    #[test]
    fn all_paths_are_navigable() {
        fn visit(path: &mut Vec<usize>) -> usize {
            let cols = rows(path);
            assert!((1..=PAGE).contains(&cols.len()));
            let mut labels = HashSet::new();
            let mut points = 0;
            for (i, col) in cols.into_iter().enumerate() {
                let [x, y, w, h] = col.icon;
                let category = path.first().copied().unwrap_or(i);
                assert_eq!(x & NEUTRAL != 0, (18..=20).contains(&category));
                assert!(w > 0 && h > 0 && (x & !NEUTRAL) + w <= 1380 && y + h <= 1452);
                path.push(i);
                assert_eq!(title(path), col.label);
                assert!(
                    labels.insert(col.label.clone()) && !col.label.is_empty(),
                    "{}",
                    col.label
                );
                if col.has_children {
                    assert_eq!(col.world, None);
                    points += visit(path);
                } else {
                    let xyz = col.world.unwrap();
                    assert!(xyz.iter().all(|v| v.is_finite()));
                    assert!(xyz[0] != 0.0 || xyz[1] != 0.0);
                    points += 1;
                }
                path.pop();
            }
            points
        }
        assert_eq!(rows(&[]).len(), 23);
        assert_eq!(
            visit(&mut vec![]),
            include_str!("../data/expanded.tsv").lines().count()
                - all_routes().filter(|r| r.path == "=").count()
        );
        assert_eq!((0..23).map(|i| rows(&[i]).len()).sum::<usize>(), 176);
        assert_eq!(rows(&[1, 1]).len(), 8);
        let treasures = rows(&[1, 2]);
        assert_eq!(treasures.len(), 46);
        assert_eq!(
            treasures
                .iter()
                .find(|r| r.label == "Ornate Pocket Watch")
                .unwrap()
                .world,
            Some([-1867., -7002., 0.])
        );
        let weapons = rows(&[16]);
        let shops = rows(&[
            16,
            weapons
                .iter()
                .position(|r| r.label == "Gun stores")
                .unwrap(),
        ]);
        assert_eq!(
            shops
                .iter()
                .find(|r| r.label == "Pawn & Gun - Crosstown")
                .unwrap()
                .world,
            Some([-758., 653., 4.])
        );
        assert_eq!(rows(&[3, 1]).len(), 7);
        assert_eq!(rows(&[3, 1, 6]).len(), 37);
        assert!(rows(&[usize::MAX]).is_empty());
    }
    #[test]
    fn named_locations_and_numeric_ranges() {
        let rocks: Vec<_> = (0..6).flat_map(|i| rows(&[3, 1, i])).collect();
        assert_eq!(rocks.len(), 269);
        assert!(rocks.windows(2).all(|rs| rs[0].label < rs[1].label));
        assert_eq!(rocks.last().unwrap().world, Some([-8778., -6756.4, 0.]));
        assert!(rows(&[3, 1])[5].label.ends_with("304"));
        assert_eq!(rows(&[3, 1])[6].label, "Other fragments");
        let hoops: Vec<_> = (0..3).flat_map(|p| rows(&[7, 0, p])).collect();
        assert_eq!(hoops.len(), 100);
        for (i, r) in hoops.iter().enumerate() {
            assert!(r.label.starts_with(&format!("Hoop {} ", i + 1)));
        }
        assert_eq!(hoops[5].world, Some([-3224., -6732., 2.]));
        let style: Vec<_> = rows(&[10])
            .iter()
            .enumerate()
            .filter(|(_, r)| r.label.ends_with("Magazines"))
            .flat_map(|(i, _)| rows(&[10, i]))
            .collect();
        assert_eq!(style.len(), 45);
        assert!(
            style
                .iter()
                .any(|r| r.label == "Tattoo - Vice City Monster Sculpture")
        );
    }
}
