//! Preferences are independent of game saves, the host and the DLL filename.
use crate::rail_catalog;
use crate::rail_logic::{Page, Row};

// Only menu paths have a section prefix. Keep catalog and progress IDs intact.
const SECTIONS: [(&str, &[usize]); 3] = [
    ("Collections", &[0, 1, 3, 4, 5, 10, 11, 12, 22]),
    ("Activities", &[7, 6, 2, 17, 14, 9]),
    ("Locations", &[16, 15, 8, 13, 21, 18, 19, 20]),
];
pub const INDEX: usize = SECTIONS.len();

fn catalog_path(path: &[usize]) -> Option<Vec<usize>> {
    let [section, category, tail @ ..] = path else {
        return None;
    };
    let mut result = vec![*SECTIONS.get(*section)?.1.get(*category)?];
    result.extend_from_slice(tail);
    Some(result)
}

pub(crate) fn points(path: &[usize]) -> &'static [rail_catalog::Point] {
    match path {
        [] => rail_catalog::points(&[]),
        [section] => {
            // Cache only the combined section previews, never rebuild pins per frame.
            static CACHE: [std::sync::OnceLock<Vec<rail_catalog::Point>>; INDEX] =
                [const { std::sync::OnceLock::new() }; INDEX];
            let Some((_, ids)) = SECTIONS.get(*section) else {
                return &[];
            };
            CACHE[*section].get_or_init(|| {
                ids.iter()
                    .flat_map(|&id| rail_catalog::points(&[id]).iter().copied())
                    .collect()
            })
        }
        _ => catalog_path(path).map_or(&[], |p| rail_catalog::points(&p)),
    }
}

pub const ALWAYS: u32 = 1;
pub const SHOW_COLLECTED: u32 = 2;
pub const FADE: u32 = 4;
pub const LOOT: u32 = 8;
pub const VEHICLES: u32 = 16;
pub const WEAPONS: u32 = 32;
pub const CARDS: u32 = 64;
pub const SNAP: u32 = 128;
pub const MINIMAP: u32 = 256;
const DEFAULTS: u32 = SHOW_COLLECTED | FADE | LOOT | VEHICLES | WEAPONS | CARDS | SNAP;

// Game atlas tiles, as used by the rest of the menu (data/atlas.tsv).
const LIST: [u16; 4] = [480, 768, 96, 96];
const OPTIONS: [(u32, &str, &str, [u16; 4]); 9] = [
    (ALWAYS, "always_visible", "Icons always on", LIST),
    (
        SHOW_COLLECTED,
        "show_collected",
        "Show collected",
        [480, 192, 96, 96],
    ),
    (FADE, "fade_collected", "Fade collected", [480, 192, 96, 96]),
    (LOOT, "standard_loot", "Standard loot", [1152, 768, 96, 96]),
    (
        VEHICLES,
        "standard_vehicles",
        "Standard vehicles",
        [864, 960, 96, 96],
    ),
    (
        WEAPONS,
        "standard_weapons",
        "Standard weapons",
        [384, 0, 96, 96],
    ),
    (CARDS, "hover_cards", "Hover cards", [96, 576, 96, 96]),
    (SNAP, "snap_to_icons", "Snap to icons", [0, 576, 96, 96]),
    (
        MINIMAP,
        "nearby_minimap",
        "Nearby on minimap",
        [1248, 768, 96, 96],
    ),
];

pub fn page(path: &[usize]) -> Page {
    if path == [INDEX] {
        let bits = flags();
        let rows = OPTIONS
            .iter()
            .map(|&(mask, _, name, icon)| {
                let state = if bits & mask != 0 { "ON" } else { "OFF" };
                Row {
                    icon,
                    label: format!("{state}   {name}"),
                    has_children: false,
                    world: None,
                }
            })
            .collect();
        return ("Settings".into(), rows);
    }
    if let Some(p) = catalog_path(path) {
        return (rail_catalog::title(&p), rail_catalog::rows(&p));
    }
    let categories = rail_catalog::rows(&[]);
    if path.is_empty() {
        let mut rows: Vec<_> = SECTIONS
            .iter()
            .map(|(name, ids)| Row {
                label: (*name).into(),
                icon: categories[ids[0]].icon,
                has_children: true,
                world: None,
            })
            .collect();
        rows.push(Row {
            icon: LIST,
            label: "Settings".into(),
            has_children: true,
            world: None,
        });
        return (rail_catalog::title(&[]), rows);
    }
    if let [section] = path
        && let Some((name, ids)) = SECTIONS.get(*section)
    {
        return (
            (*name).into(),
            ids.iter().map(|&id| categories[id].clone()).collect(),
        );
    }
    Page::default()
}

fn decode(text: &str) -> u32 {
    let mut bits = DEFAULTS;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let Some(&(mask, ..)) = OPTIONS.iter().find(|opt| opt.1 == key.trim()) else {
            continue;
        };
        match value.trim() {
            "1" => bits |= mask,
            "0" => bits &= !mask,
            _ => {}
        }
    }
    bits
}

fn encode(bits: u32) -> String {
    let mut text = String::new();
    for (mask, key, ..) in OPTIONS {
        text.push_str(key);
        text.push_str(if bits & mask == 0 { "=0\n" } else { "=1\n" });
    }
    text
}

#[cfg(not(test))]
mod store {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    };

    static STATE: OnceLock<AtomicU32> = OnceLock::new();

    fn dir() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("CollectorsMap"))
    }

    fn state() -> &'static AtomicU32 {
        STATE.get_or_init(|| {
            let bits = dir()
                .and_then(|dir| fs::read_to_string(dir.join("settings.ini")).ok())
                .map_or(DEFAULTS, |text| decode(&text));
            AtomicU32::new(bits)
        })
    }

    pub fn flags() -> u32 {
        state().load(Ordering::Relaxed)
    }

    // Called only on confirmation of a settings row, serialized by the session.
    pub fn flip(mask: u32) {
        let bits = state().fetch_xor(mask, Ordering::Relaxed) ^ mask;
        let Some(dir) = dir() else { return };
        let tmp = dir.join(format!("settings.{}.tmp", std::process::id()));
        if let Err(e) = fs::create_dir_all(&dir)
            .and_then(|_| fs::write(&tmp, encode(bits)))
            .and_then(|_| fs::rename(&tmp, dir.join("settings.ini")))
        {
            crate::log!("settings changed for this session only ({e})");
        }
    }
}

#[cfg(test)]
mod store {
    use std::cell::Cell;
    thread_local! { static STATE: Cell<u32> = const { Cell::new(super::DEFAULTS) }; }
    pub fn flags() -> u32 {
        STATE.get()
    }
    pub fn flip(mask: u32) {
        STATE.set(flags() ^ mask)
    }
}

pub use store::flags;

pub fn enabled(mask: u32) -> bool {
    flags() & mask != 0
}

pub fn toggle(index: usize) -> bool {
    let Some(&(mask, ..)) = OPTIONS.get(index) else {
        return false;
    };
    store::flip(mask);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rail_logic::{Change, Menu};
    #[test]
    fn groups_partition_the_original_catalog() {
        let mut categories = Vec::new();
        let mut ids = Vec::new();
        for (i, (_, group)) in SECTIONS.iter().enumerate() {
            categories.extend_from_slice(group);
            ids.extend(points(&[i]).iter().map(|p| p.id));
            let rows = page(&[i]).1;
            for (j, &category) in group.iter().enumerate() {
                assert_eq!(rows[j].label, rail_catalog::title(&[category]));
                assert!(
                    points(&[i, j])
                        .iter()
                        .map(|p| p.id)
                        .eq(rail_catalog::points(&[category]).iter().map(|p| p.id))
                );
            }
        }
        categories.sort_unstable();
        assert_eq!(
            categories,
            (0..rail_catalog::rows(&[]).len()).collect::<Vec<_>>()
        );
        ids.sort_unstable();
        let mut original: Vec<_> = rail_catalog::points(&[]).iter().map(|p| p.id).collect();
        original.sort_unstable();
        assert_eq!(ids, original);
    }

    #[test]
    fn toggles_stay_focused_and_reopen_from_last_row() {
        let mut menu = Menu::default();
        menu.open(page);
        assert_eq!(menu.current.1.len(), INDEX + 1);
        menu.in_list = true;
        assert!(menu.focus(INDEX as i32));
        assert_eq!(menu.activate(page), Change::Page);
        assert!(points(&menu.path).is_empty());
        assert_eq!(menu.current.1.len(), OPTIONS.len());
        assert!(
            menu.current
                .1
                .iter()
                .all(|row| row.world.is_none() && !row.has_children)
        );
        for (i, (mask, ..)) in OPTIONS.into_iter().enumerate() {
            assert!(menu.focus(i as i32));
            let before = flags();
            assert_eq!(menu.activate(page), Change::Page);
            assert_eq!(menu.index, i);
            assert_eq!(menu.path, [INDEX]);
            assert_eq!(flags(), before ^ mask);
            assert!(menu.current.1[i].label.starts_with(if enabled(mask) {
                "ON "
            } else {
                "OFF "
            }));
            assert_eq!(menu.activate(page), Change::Page);
            assert_eq!(flags(), before);
        }
        assert!(menu.back(page));
        assert_eq!(menu.index, INDEX);
        assert_eq!(menu.activate(page), Change::Page);
        assert_eq!(menu.current.0, "Settings");
    }
    #[test]
    fn preferences_round_trip_and_missing_keys_keep_defaults() {
        for bits in 0..512 {
            assert_eq!(decode(&encode(bits)), bits);
        }
        assert_eq!(
            decode("always_visible=1\r\nunknown=1\nsnap_to_icons=oops"),
            DEFAULTS | ALWAYS
        );
    }
}
