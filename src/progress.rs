//! ScriptHook owns the native calls. The icon worker reads immutable snapshots.
//! Unmapped, failed and unavailable observations are different from a zero count.
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

const UNKNOWN: i8 = -1;
const BATCH: usize = 16;
struct Progress {
    keys: Vec<(usize, u32)>,
    inventory_keys: Vec<(usize, u32)>,
    values: RwLock<Arc<[i8]>>,
    revision: AtomicU64,
}
static STATE: OnceLock<Progress> = OnceLock::new();
thread_local! {
    static NEXT: Cell<usize>=const {Cell::new(0)};
    static INVENTORY_NEXT: Cell<usize>=const {Cell::new(0)};
    static INVENTORY_LAST_POSITIVE: Cell<i32>=const {Cell::new(-1)};
    static CACHE:RefCell<(u64,Arc<[i8]>)>=RefCell::new((0,Arc::from([])));
}

fn load() -> Progress {
    let rows: Vec<_> = include_str!("../data/expanded.tsv").lines().collect();
    let keys = include_str!("../data/progress.tsv")
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let i = fields.next()?.parse::<usize>().ok()?;
            let hash = u32::from_str_radix(fields.next()?, 16).ok()?;
            let label = fields.next()?;
            // A catalog rebuild can reorder entries. Fail closed on stale mappings.
            rows.get(i)?
                .strip_prefix(label)?
                .starts_with('\t')
                .then_some((i, hash))
        })
        .collect();
    let inventory_keys = include_str!("../data/inventory-progress.tsv")
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let i = fields.next()?.parse::<usize>().ok()?;
            let hash = u32::from_str_radix(fields.next()?, 16).ok()?;
            let label = fields.next()?;
            rows.get(i)?
                .strip_prefix(label)?
                .starts_with('\t')
                .then_some((i, hash))
        })
        .collect();
    Progress {
        keys,
        inventory_keys,
        values: RwLock::new(vec![UNKNOWN; rows.len()].into()),
        revision: AtomicU64::new(1),
    }
}
pub(crate) fn start() {
    STATE.get_or_init(load);
}

pub(crate) fn snapshot() -> Arc<[i8]> {
    let p = STATE.get_or_init(load);
    CACHE.with_borrow_mut(|(seen, data)| {
        let v = p.revision.load(Ordering::Acquire);
        if *seen != v {
            *data = p.values.read().unwrap_or_else(|e| e.into_inner()).clone();
            *seen = v;
        }
        data.clone()
    })
}

impl Progress {
    fn scan(&self, first: usize, mut query: impl FnMut(u32) -> i32) -> usize {
        let mut values = [UNKNOWN; BATCH];
        let end = (first + BATCH).min(self.keys.len());
        let batch = &self.keys[first..end];
        // No locks are held while control is in the game. Read the current
        // value every sweep so loading an earlier save can undo a pickup.
        for (dst, &(_, h)) in values.iter_mut().zip(batch) {
            *dst = match query(h) {
                0 => 0,
                1.. => 1,
                _ => UNKNOWN,
            };
        }
        let mut data = self.values.write().unwrap_or_else(|e| e.into_inner());
        if batch.iter().zip(values).any(|(&(i, _), v)| data[i] != v) {
            let buf = Arc::make_mut(&mut data);
            for (&(i, _), v) in batch.iter().zip(values) {
                buf[i] = v;
            }
            self.revision.fetch_add(1, Ordering::Release);
        }
        if end == self.keys.len() { 0 } else { end }
    }

    fn scan_inventory(&self, first: usize, mut query: impl FnMut(u32) -> i32) -> usize {
        let mut values = [UNKNOWN; BATCH];
        let end = (first + BATCH).min(self.inventory_keys.len());
        let batch = &self.inventory_keys[first..end];
        for (dst, &(_, h)) in values.iter_mut().zip(batch) {
            *dst = match query(h) {
                0 => 0,
                1.. => 1,
                _ => UNKNOWN,
            };
        }
        let mut data = self.values.write().unwrap_or_else(|e| e.into_inner());
        if batch.iter().zip(values).any(|(&(i, _), v)| data[i] != v) {
            let buf = Arc::make_mut(&mut data);
            for (&(i, _), v) in batch.iter().zip(values) {
                buf[i] = v;
            }
            self.revision.fetch_add(1, Ordering::Release);
        }
        if end == self.inventory_keys.len() { 0 } else { end }
    }
}

#[unsafe(no_mangle)]
extern "C" fn collectors_progress_tick(read_found: Option<extern "C" fn(u32) -> i32>) {
    let Some(p) = STATE.get() else { return };
    let Some(read) = read_found else { return };
    NEXT.with(|cursor| {
        let next = p.scan(cursor.get(), |hash| read(hash));
        cursor.set(next);
        if next == 0 {
            static FIRST: std::sync::Once = std::sync::Once::new();
            FIRST.call_once(|| {
                let ready = snapshot().iter().filter(|&&v| v != UNKNOWN).count();
                crate::log!("Collectors Map: first progress sweep returned {ready} valid counts");
            });
            let data = snapshot();
            let book_rows: Vec<_> = include_str!("../data/expanded.tsv")
                .lines()
                .enumerate()
                .filter_map(|(i, row)| row.starts_with("Exploration\tBook Swap\t").then_some(i))
                .collect();
            let found = book_rows.iter().filter(|&&i| data.get(i) == Some(&1)).count();
            static BOOK_SWAP_LAST: std::sync::atomic::AtomicUsize =
                std::sync::atomic::AtomicUsize::new(usize::MAX);
            if BOOK_SWAP_LAST.swap(found, Ordering::Relaxed) != found {
                crate::log!("Collectors Map: Book Swap progress {found}/{}", book_rows.len());
            }
        }
    });
}

#[unsafe(no_mangle)]
extern "C" fn collectors_inventory_progress_tick(read_count: Option<extern "C" fn(u32) -> i32>) {
    let Some(p) = STATE.get() else { return };
    let Some(read) = read_count else { return };
    INVENTORY_NEXT.with(|cursor| {
        let next = p.scan_inventory(cursor.get(), |hash| read(hash));
        cursor.set(next);
        if next == 0 {
            let data = p.values.read().unwrap_or_else(|e| e.into_inner());
            let resolved = p.inventory_keys.iter().filter(|&&(i, _)| data[i] != UNKNOWN).count();
            let positive = p.inventory_keys.iter().filter(|&&(i, _)| data[i] == 1).count();
            INVENTORY_LAST_POSITIVE.with(|last| {
                if last.get() != positive as i32 {
                    last.set(positive as i32);
                    crate::log!("Collectors Map: weapon inventory scan {positive}/{} positive, {resolved}/{} valid", p.inventory_keys.len(), p.inventory_keys.len());
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unique_verified_progress_ids_and_reversible_updates() {
        let p = load();
        let mut hashes = std::collections::HashSet::new();
        assert_eq!(p.keys.len(), 630);
        assert!(p.keys.iter().all(|&(_, h)| h != 0 && hashes.insert(h)));
        assert_eq!(p.keys[480], (480, 0x7bdb3000));
        let mut n = 0;
        let mut cursor = 0;
        let initial = p.values.read().unwrap().clone();
        for _ in 0..p.keys.len().div_ceil(BATCH) {
            cursor = p.scan(cursor, |hash| {
                n += 1;
                if hash == 0x7bdb3000 { 2 } else { 0 }
            });
        }
        assert_eq!(cursor, 0);
        assert_eq!(n, p.keys.len());
        let old = p.values.read().unwrap().clone();
        assert_eq!(initial[480], UNKNOWN);
        assert_eq!(old[480], 1);
        assert_eq!(old[481], 0);
        assert_eq!(old[579], UNKNOWN);
        p.scan(480, |_| 0);
        assert_eq!(p.values.read().unwrap()[480], 0);
        p.scan(480, |_| -1);
        assert_eq!(p.values.read().unwrap()[480], UNKNOWN);
        assert_eq!(old[480], 1);
    }
}
