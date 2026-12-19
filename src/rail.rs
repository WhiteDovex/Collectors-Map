//! Native map filter toolbar and SP_ListItems adapter. The title still owns all
//! widgets, layout, animation, focus and scrolling. There is no drawing loop.
use crate::rail_logic::{Catalog, Page};
use crate::rail_logic::{Change, Destination, INSERT, Menu, STOCK, Toolbar};
use crate::{collector_model as model, host, rail_events as events, rail_header};
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::mem::{size_of, transmute};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use windows_sys::Win32::System::{
    Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess,
};

const MAP: u32 = 0x8646_b488;
const RAIL: (usize, u32) = (0x0631_ad00, 0xad38_d3cb);
const LIST: (usize, u32) = (0x0631_b060, 0xf7c2_5774);
const ITEM_VT: usize = 0x0631_00a0;
const BUILD_TABS: usize = 0x0100_c800;
const ADD_TAB: usize = 0x0199_8390;
const CTX: usize = 0x0631_8d70;
const CLEAR: usize = 0x0100_c610;
const BUILD_LIST: usize = 0x05a5_5040;
const ADD_ROW: usize = 0x022e_43e0;
const FINISH: usize = 0x05a5_50e0;
const NAVIGATE: usize = 0x2a3b3f0;
const POSITION: usize = 0x2a3b200;
static BASE: AtomicUsize = AtomicUsize::new(0);
static PANEL: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static DELTA: AtomicUsize = AtomicUsize::new(0);
static CALLBACKS: OnceLock<Callbacks> = OnceLock::new();
static SESSION: OnceLock<Mutex<Session>> = OnceLock::new();
struct Callbacks {
    catalog: Catalog,
    waypoint: fn(f64, f64),
}
pub fn configure(catalog: Catalog, waypoint: fn(f64, f64)) {
    let _ = CALLBACKS.set(Callbacks { catalog, waypoint });
}
pub(crate) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}
fn set_active(value: bool) {
    ACTIVE.store(value, Ordering::Release);
}
fn base() -> usize {
    BASE.load(Ordering::Acquire)
}
pub(crate) fn has_panel() -> bool {
    PANEL.load(Ordering::Acquire) != 0
}
#[derive(Default)]
struct Session {
    toolbar: Toolbar,
    suspended: bool,
    last_cursor: Option<std::time::Instant>,
    last_stock: Option<i32>,
    restore: bool,
    menu: Menu,
    list: Option<ListBinding>,
    pending: bool,
    // A window shift retains the same logical page. A branch transition
    // invalidates all native input referring to the previous page.
    refresh_only: bool,
    updating: bool,
    // These are the only marker coordinates visible to the script thread.
    revision: u64,
    markers: Vec<[f32; 3]>,
    ids: Vec<i32>,
    ids_pending: bool,
    first_visible: usize,
    pan_pending: bool,
    hover_pan: Option<(u32, std::time::Instant)>,
    terrain: Terrain,
    camera: Option<(Camera, std::time::Instant)>,
    projection: FrameProjection,
    right: RightPress,
}
#[derive(Default)]
struct RightPress {
    armed: Option<(u64, usize)>,
    waiting: Option<((u64, usize), std::time::Instant)>,
    recovered: Option<std::time::Instant>,
}
impl RightPress {
    fn sample(&mut self, down: i32, target: Option<(u64, usize)>, now: std::time::Instant) -> bool {
        if down < 0 {
            *self = Self::default();
            return false;
        }
        if down == 0 {
            self.armed = target;
            if self
                .recovered
                .is_some_and(|t| now.saturating_duration_since(t).as_millis() >= 60)
            {
                self.recovered = None;
            }
        } else if let Some(key) = self.armed.take() {
            if Some(key) == target && self.recovered.is_none() {
                self.waiting = Some((key, now));
            }
        }
        let Some((key, t)) = self.waiting else {
            return false;
        };
        let age = now.saturating_duration_since(t).as_millis();
        if Some(key) != target || age > 200 {
            self.waiting = None;
        } else if age >= 45 {
            self.waiting = None;
            self.armed = None;
            self.recovered = Some(now);
            return true;
        }
        false
    }
}
// The motel pan capture still led by one render frame with a single
// queued view. Advance only on Present, never on a worker wake.
#[derive(Default)]
struct FrameProjection {
    queued: [Option<Camera>; 2],
    shown: Option<(Camera, std::time::Instant)>,
    desktop: std::collections::VecDeque<(Camera, std::time::Instant)>,
    last_motion: Option<std::time::Instant>,
}
impl FrameProjection {
    // When the host never attaches to the swap chain the desktop worker
    // has no Present clock. The road/marker capture measured ~33 ms of
    // lead. Keep actual UI poses so coalesced worker wakes don't skip time.
    const DESKTOP_DELAY: std::time::Duration = std::time::Duration::from_micros(33_333);

    fn record(&mut self, live: Camera, now: std::time::Instant) -> bool {
        let reset = self.desktop.back().is_none_or(|(m, t)| {
            m.dimensions != live.dimensions || now.saturating_duration_since(*t).as_millis() >= 180
        });
        if reset {
            self.desktop.clear();
            self.shown = None;
        }
        let changed = self.desktop.back().is_none_or(|(m, _)| *m != live);
        if changed {
            self.last_motion = Some(now);
        }
        if self
            .desktop
            .back()
            .is_some_and(|(_, t)| now.saturating_duration_since(*t).as_millis() < 2)
        {
            let last = self.desktop.back_mut().unwrap();
            last.0 = live;
        } else {
            if self.desktop.len() == 24 {
                self.desktop.pop_front();
            }
            self.desktop.push_back((live, now));
        }
        // Flush the final zoom/stop even if the latest live view repeats.
        changed
            || (self
                .shown
                .is_none_or(|(_, t)| now.saturating_duration_since(t).as_millis() >= 180)
                && self.last_motion.is_some_and(|t| {
                    now.saturating_duration_since(t)
                        <= Self::DESKTOP_DELAY + std::time::Duration::from_millis(12)
                }))
    }

    fn sample(&mut self, live: Camera, present: bool, now: std::time::Instant) -> Camera {
        let fresh = self.shown.filter(|(m, t)| {
            m.dimensions == live.dimensions && now.saturating_duration_since(*t).as_millis() < 180
        });
        if !present {
            if let Some((m, _)) = fresh {
                return m;
            }
            return self
                .desktop
                .iter()
                .rev()
                .filter(|(m, t)| {
                    m.dimensions == live.dimensions
                        && now.saturating_duration_since(*t).as_millis() < 180
                })
                .min_by_key(|(_, t)| {
                    now.saturating_duration_since(*t)
                        .abs_diff(Self::DESKTOP_DELAY)
                })
                .map_or(live, |(m, _)| *m);
        }
        if fresh.is_none() {
            self.queued = [Some(live); 2];
        }
        let display = self.queued[0].unwrap_or(live);
        self.queued = [self.queued[1], Some(live)];
        self.shown = Some((display, now));
        display
    }
}
use crate::settings;
fn map_enabled() -> bool {
    active() || settings::enabled(settings::ALWAYS)
}
impl Session {
    fn refresh_rows(&mut self) {
        if !self.pending {
            self.refresh_only = true;
            self.pending = true;
        }
    }
    fn right_available(&self, index: usize) -> bool {
        self.menu
            .current
            .1
            .get(index)
            .is_some_and(|row| row.has_children || self.menu.path.as_slice() == [settings::INDEX])
    }
    fn refreshing_branch(&self) -> bool {
        self.pending
            && self.refresh_only
            && self.menu.in_list
            && self.right_available(self.menu.index)
    }
    fn preview(&self) -> (Vec<usize>, Option<usize>) {
        let mut path = self.menu.path.clone();
        if !self.menu.in_list {
            return (Vec::new(), None);
        }
        let index = self.menu.index;
        if settings::enabled(settings::ALWAYS) {
            let selected = if self.markers.is_empty() {
                None
            } else {
                settings::points(&path)
                    .get(index)
                    .and_then(|p| crate::rail_catalog::overview_index(p.id as usize))
            };
            return (Vec::new(), selected);
        }
        if self
            .menu
            .current
            .1
            .get(index)
            .is_some_and(|r| r.has_children)
        {
            path.push(index);
            (path, None)
        } else {
            (path, (!self.markers.is_empty()).then_some(index))
        }
    }
    fn page_changed(&mut self) {
        self.refresh_only = false;
        self.first_visible = window_start(0, self.menu.index, self.menu.current.1.len());
        self.pending = true;
        self.markers.clear();
        self.ids.clear();
        self.ids_pending = false;
        if self.menu.current.1.iter().all(|row| !row.has_children) {
            self.markers.extend(
                self.menu
                    .current
                    .1
                    .iter()
                    .filter_map(|row| row.world)
                    .filter(|p| p.iter().all(|x| x.is_finite())),
            );
        }
        self.pan_pending = !self.markers.is_empty();
        self.hover_pan = None;
        self.camera = None;
        self.projection = FrameProjection::default();
        self.revision = self.revision.wrapping_add(1).max(1);
    }
    fn close(&mut self) {
        self.right = RightPress::default();
        self.terrain = Terrain::default();
        self.camera = None;
        self.menu = Menu::default();
        self.page_changed();
        self.pending = false;
    }
}
fn session() -> MutexGuard<'static, Session> {
    SESSION
        .get_or_init(|| Mutex::new(Session::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
pub fn markers(known: u64, output: &mut [[f32; 3]]) -> (u64, usize) {
    let s = session();
    if s.revision == known {
        return (known, 0);
    }
    let count = s.markers.len().min(output.len());
    output[..count].copy_from_slice(&s.markers[..count]);
    (s.revision, count)
}
pub(crate) fn publish_ids(revision: u64, ids: &[i32]) {
    let mut s = session();
    if active()
        && revision == s.revision
        && ids.len() == s.markers.len()
        && ids.len() == s.menu.current.1.len()
    {
        s.ids = ids.to_vec();
        s.ids_pending = true;
    }
}
// Read cross-callback references defensively. A stale page, a different
// converter, or a panel recycled for another binding invalidates the snapshot.
pub(crate) fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    if !(0x10000..0x7fff_ffff_ffff).contains(&at) {
        return None;
    }
    let mut buf = [0; N];
    let mut n = 0;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            at as *const _,
            buf.as_mut_ptr().cast(),
            N,
            &mut n,
        )
    };
    (ok != 0 && n == N).then_some(buf)
}
fn ptr(at: usize) -> usize {
    read(at).map(usize::from_le_bytes).unwrap_or_default()
}
fn u32_at(at: usize) -> u32 {
    read(at).map(u32::from_le_bytes).unwrap_or_default()
}
fn matches_panel(panel: usize, (vt, sub): (usize, u32)) -> bool {
    ptr(panel) == base() + vt && u32_at(panel + 0x80) == MAP && u32_at(panel + 0x84) == sub
}
fn children<const N: usize>(panel: usize) -> Option<[usize; N]> {
    if u32_at(panel + 0x16c) as usize != N {
        return None;
    }
    let start = ptr(panel + 0x170);
    if !(0x10000..0x7fff_ffff_ffff).contains(&start) {
        return None;
    }
    let items = std::array::from_fn(|i| ptr(start + i * 8));
    items
        .iter()
        .all(|&p| ptr(p) == base() + ITEM_VT && u32_at(p + 0x80) == MAP)
        .then_some(items)
}

#[repr(C, align(8))]
struct Context {
    vt: usize,
    refs: u32,
    pad: u32,
    span: usize,
    len: usize,
    hashes: [u32; 48],
    count: i32,
    end: u32,
}
#[repr(C, align(8))]
struct Item {
    unused: [usize; 3],
    context: usize,
    template: u32,
    pad: u32,
    selected: u8,
    tail: [u8; 7],
}
const _: () = assert!(size_of::<Context>() == 0xe8 && size_of::<Item>() == 0x30);
fn item(path: [u32; 2], template: u32, selected: bool, consume: impl FnOnce(&Item)) {
    // Native CreateItem clones the path synchronously (same convention as the
    // title's dynamic phone tiles). Fix the span only in its final location.
    let mut ctx = Context {
        vt: base() + CTX,
        refs: 1,
        pad: 0,
        span: 0,
        len: 2,
        hashes: [0; 48],
        count: 2,
        end: 0,
    };
    ctx.hashes[..2].copy_from_slice(&path);
    ctx.span = ctx.hashes.as_ptr() as usize;
    consume(&Item {
        unused: [0; 3],
        context: std::ptr::addr_of!(ctx) as usize,
        template,
        pad: 0,
        selected: selected as u8,
        tail: [0; 7],
    });
}

// This call is made inside OnFullRefresh, *before* the page-host transition.
// The container is already queried and the stock collection is fully enumerated
// before adding our own private data context.
unsafe extern "system" fn build_toolbar(
    creator: usize,
    panel: usize,
    source: usize,
    start: u32,
    count: u32,
) {
    let b = base();
    let stock: unsafe extern "system" fn(usize, usize, usize, u32, u32) =
        unsafe { transmute(b + BUILD_TABS) };
    let target = start == 0 && matches_panel(panel, RAIL);
    if target {
        PANEL.store(0, Ordering::Release);
        let mut s = session();
        s.toolbar = Toolbar::default();
        s.suspended = false;
        s.last_stock = None;
        s.restore = false;
        s.list = None;
        s.close();
        set_active(false);
    }
    unsafe { stock(creator, panel, source, start, count) };
    if !target {
        return;
    }
    let Some(before) = children::<9>(panel) else {
        crate::log!("Collectors Map: unrecognized toolbar count or child type, left unchanged");
        return;
    };
    if before.map(|w| u32_at(w + 0x84)) != STOCK {
        crate::log!("Collectors Map: unrecognized toolbar layout, left unchanged");
        return;
    }
    if !unsafe { model::register(b) } {
        crate::log!("Collectors Map: private model unavailable during toolbar construction");
        return;
    }
    let add: unsafe extern "system" fn(usize, usize, *const Item, u32) =
        unsafe { transmute(b + ADD_TAB) };
    unsafe { rail_header::observe_index(b) };
    item(model::tab_path(), 0, false, |desc| unsafe {
        add(creator, panel, desc, INSERT as u32)
    });
    if let Some(toolbar) = children::<10>(panel).and_then(|after| Toolbar::extended(before, after))
    {
        session().toolbar = toolbar;
        PANEL.store(panel, Ordering::Release);
        crate::attach_markers();
        crate::log!("Collectors Map: native slot 5 installed, nine original widgets in order");
    } else {
        // Synchronous rollback using the title's own clear and enumerate routines.
        if children::<9>(panel) != Some(before) {
            let clear: unsafe extern "system" fn(usize, usize) = unsafe { transmute(b + CLEAR) };
            unsafe {
                clear(creator, panel);
                stock(creator, panel, source, start, count)
            };
        }
        crate::log!("Collectors Map: toolbar verification failed, kept stock layout");
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ListBinding {
    creator: usize,
    source: usize,
    panel: usize,
    creator_vt: usize,
    source_vt: usize,
    parent: usize,
}
impl ListBinding {
    fn capture(creator: usize, source: usize, panel: usize) -> Option<Self> {
        if !matches_panel(panel, LIST) {
            return None;
        }
        let creator_vt = ptr(creator);
        let source_vt = ptr(source);
        let parent = ptr(panel + 0x70);
        if creator_vt == 0 || source_vt == 0 || parent == 0 {
            return None;
        }
        Some(Self {
            creator,
            source,
            panel,
            creator_vt,
            source_vt,
            parent,
        })
    }
    fn valid(self) -> bool {
        Self::capture(self.creator, self.source, self.panel) == Some(self)
    }
    unsafe fn stock(self) {
        let run: unsafe extern "system" fn(usize, usize, usize) =
            unsafe { transmute(base() + BUILD_LIST) };
        unsafe { run(self.creator, self.source, self.panel) }
    }
    unsafe fn populate(self, page: &Page, selected: usize, in_list: bool) {
        let b = base();
        let title = if page.0 == "Collectors Map" {
            model::TITLE
        } else {
            label(&page.0)
        };
        let rows: Vec<_> = page
            .1
            .iter()
            .take(WINDOW)
            .map(|row| {
                (
                    label(&format!("\u{2002}\u{2002}{}", row.label)),
                    row.has_children,
                )
            })
            .collect();
        let clear: unsafe extern "system" fn(usize, usize) = unsafe { transmute(b + CLEAR) };
        let add: unsafe extern "system" fn(*const [usize; 2], *const Item, u32, u32) =
            unsafe { transmute(b + ADD_ROW) };
        let finish: unsafe extern "system" fn(usize) = unsafe { transmute(b + FINISH) };
        let closure = [self.panel, self.creator + 0x10];
        // This is the enumeration contract of 0x145A55040. Each page is
        // bounded, so the complete set of rows fits in one native panel.
        unsafe {
            clear(self.creator, self.panel);
            model::set_title(b, title);
            model::set_rows(b, &rows);
            model::set_marker_ids(b, &[]);
            model::set_selection(b, selected);
            rail_header::refresh(b, true);
            // The virtualizing panel adds this offset to every local focus
            // index (0x2a3765d and 0x2a37cc8). Our page starts at row zero.
            *((self.panel + 0x1e8) as *mut u32) = 0;
        }
        // A legend_script widget expects a live blip and reserves space for
        // its sprite. Use the same native text template on every page and
        // let the private row's _hasChildren distinguish actions from groups.
        let key = hash(b"subcategory");
        for i in 0..rows.len() {
            item(
                model::row_path(i),
                key,
                in_list && i == selected,
                |desc| unsafe { add(&closure, desc, i as u32, i as u32) },
            );
        }
        unsafe { finish(self.panel) };
    }
}
fn hash(bytes: &[u8]) -> u32 {
    let mut h = 0u32;
    for &c in bytes {
        h = h.wrapping_add(c as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}
// Intern once per distinct catalog string. The engine is allowed to cache the
// returned string pointer across page changes. Never reuse a mutable ring slot.
#[derive(Default)]
struct Labels {
    ids: HashMap<String, u32>,
    text: Vec<&'static CStr>,
}
static LABELS: OnceLock<Mutex<Labels>> = OnceLock::new();
const LABEL_START: u32 = 0xbebf0000;
fn label(text: &str) -> u32 {
    let mut all = LABELS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(&v) = all.ids.get(text) {
        return v;
    }
    if all.text.len() >= 65536 {
        return model::TITLE;
    }
    let key = LABEL_START + all.text.len() as u32;
    let value = CString::new(text.replace('\0', ""))
        .unwrap_or_default()
        .into_boxed_c_str();
    all.text.push(Box::leak(value));
    all.ids.insert(text.to_string(), key);
    key
}
pub(crate) fn lookup(key: u32) -> Option<&'static CStr> {
    if key == model::TITLE {
        return Some(c"Collectors Map");
    }
    if key >> 16 != LABEL_START >> 16 {
        return None;
    }
    LABELS
        .get()?
        .lock()
        .ok()?
        .text
        .get((key - LABEL_START) as usize)
        .copied()
}
unsafe extern "system" fn build_list(creator: usize, source: usize, panel: usize) {
    if let Some(binding) = ListBinding::capture(creator, source, panel) {
        static BOUND: std::sync::Once = std::sync::Once::new();
        BOUND.call_once(|| crate::log!("Collectors Map: native map list binding available"));
        {
            let mut s = session();
            s.list = Some(binding);
            if active() {
                if s.updating {
                    return;
                }
                s.refresh_rows();
            }
        }
        if active() {
            flush();
            return;
        }
    }
    let stock: unsafe extern "system" fn(usize, usize, usize) =
        unsafe { transmute(base() + BUILD_LIST) };
    unsafe { stock(creator, source, panel) }
}
pub(crate) fn flush() {
    if !active() {
        let binding = {
            let mut s = session();
            if !std::mem::take(&mut s.restore) {
                return;
            }
            s.list
        };
        unsafe { rail_header::refresh(base(), false) };
        if let Some(binding) = binding.filter(|b| b.valid()) {
            unsafe { binding.stock() }
        }
        return;
    }
    let (binding, page, index, in_list) = {
        let mut s = session();
        if !s.pending || s.updating {
            return;
        }
        let Some(binding) = s.list else { return };
        if !binding.valid() {
            s.list = None;
            return;
        }
        s.updating = true;
        s.pending = false;
        s.refresh_only = false;
        (
            binding,
            (
                s.menu.current.0.clone(),
                s.menu
                    .current
                    .1
                    .iter()
                    .skip(s.first_visible)
                    .take(WINDOW)
                    .cloned()
                    .collect(),
            ),
            s.menu.index - s.first_visible,
            s.menu.in_list,
        )
    };
    // Never hold a Rust lock across a game call. Focus events can be synchronous.
    let started = std::time::Instant::now();
    unsafe { binding.populate(&page, index, in_list) };
    static LOGGED: AtomicUsize = AtomicUsize::new(0);
    if LOGGED.fetch_add(1, Ordering::Relaxed) < 80 {
        crate::log!(
            "Collectors Map: {} submitted {} rows, {} widgets in {} us",
            page.0,
            page.1.len(),
            u32_at(binding.panel + 0x16c),
            started.elapsed().as_micros()
        );
    }
    let mut s = session();
    s.updating = false;
    s.ids_pending = !s.ids.is_empty();
    drop(s);
    start_icons();
}

const ATLAS: &[u8] = include_bytes!("../data/atlas.png");
#[cfg(not(test))]
fn start_icons() {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    if std::thread::Builder::new()
        .name("Collectors icons".into())
        .spawn(|| {
            unsafe extern "C" {
                fn collectors_icons(png: *const u8, len: u32) -> i32;
            }
            let ok = unsafe { collectors_icons(ATLAS.as_ptr(), ATLAS.len() as u32) };
            BUSY.store(false, Ordering::Release);
            // A rapid re-entry can coincide with the previous worker's exit.
            if ok != 0 && active() && !session().menu.current.1.is_empty() {
                start_icons();
            }
        })
        .is_err()
    {
        BUSY.store(false, Ordering::Release);
    }
}
#[cfg(test)]
fn start_icons() {}

// The panel can allocate 13 widgets while displaying only 10 labels.
// Page the native rows, focus, marker IDs and atlas strip together.
const WINDOW: usize = 10;
fn window_start(first: usize, index: usize, len: usize) -> usize {
    if (first..first + WINDOW).contains(&index) {
        first
    } else {
        (index / WINDOW * WINDOW).min(len.saturating_sub(WINDOW))
    }
}
fn step_index(first: usize, len: usize, current: i32, dy: i32, local: i32) -> i32 {
    if dy == 0 || current < 0 || len <= WINDOW {
        return first as i32 + local;
    }
    (first as i32 + current + dy).rem_euclid(len as i32)
}

fn tab_visible(s: &Session) -> bool {
    // The toolbar is a native, persistent part of the open map. Tying its
    // chest glyph to cursor activity made it disappear between map frames.
    s.toolbar.extra != 0 && !s.suspended
}

#[unsafe(no_mangle)]
unsafe extern "C" fn collectors_tab_tile(out: *mut [u16; 4]) -> i32 {
    if out.is_null() || !tab_visible(&session()) {
        return 0;
    }
    static CHEST: OnceLock<[u16; 4]> = OnceLock::new();
    let tile = CHEST.get_or_init(|| {
        crate::rail_catalog::rows(&[])
            .into_iter()
            .find(|r| r.label == "Kenton's Treasures")
            .map_or([672, 192, 96, 96], |row| row.icon)
    });
    unsafe { out.write(*tile) };
    1
}

#[unsafe(no_mangle)]
unsafe extern "C" fn collectors_icon_snapshot(
    output: *mut [u16; 4],
    capacity: u32,
    phase: *mut u32,
) -> u32 {
    if output.is_null() || phase.is_null() || capacity != 15 {
        return 0;
    }
    if !active() {
        let live_map = map_enabled()
            && session()
                .camera
                .is_some_and(|(_, t)| t.elapsed().as_millis() <= 250);
        return if live_map || settings::enabled(settings::MINIMAP) || tab_visible(&session()) {
            u32::MAX
        } else {
            0
        };
    }
    let s = session();
    if !cfg!(test) && !rail_header::sidebar(s.menu.in_list) {
        return u32::MAX;
    }
    let rows = &s.menu.current.1;
    let first = s.first_visible;
    unsafe { phase.write(0) };
    let actual = s
        .list
        .filter(|b| b.valid())
        .map_or(WINDOW, |b| u32_at(b.panel + 0x16c) as usize);
    let n = rows.len().saturating_sub(first).min(WINDOW).min(actual);
    // Keep the 1-based visible prompt row and strip offset in one snapshot.
    if s.menu.in_list
        && !s.suspended
        && s.right_available(s.menu.index)
        && let Some(local) = s.menu.index.checked_sub(first).filter(|&i| i < n)
    {
        unsafe { phase.write((local as u32 + 1) << 8) };
    }
    if n == 0 {
        return u32::MAX;
    }
    for (i, row) in rows[first..first + n].iter().enumerate() {
        unsafe { output.add(i).write(row.icon) };
    }
    n as u32
}
// Recheck the live panel and every child identity. A page host can be
// dismissed after creating the next toolbar. Keep the inert identities
// through that transition, but never keep a usable list reference on exit.
fn verified_layout(toolbar: Toolbar) -> bool {
    let panel = PANEL.load(Ordering::Acquire);
    if panel == 0 || toolbar.extra == 0 {
        return false;
    }
    let Some(header) = read::<0x178>(panel) else {
        return false;
    };
    let word = |i| usize::from_le_bytes(header[i..i + 8].try_into().unwrap());
    if word(0) != base() + RAIL.0
        || word(0x80) != MAP as usize | ((RAIL.1 as usize) << 32)
        || word(0x168) >> 32 != 10
    {
        return false;
    }
    let Some(array) = read::<80>(word(0x170)) else {
        return false;
    };
    let after =
        std::array::from_fn(|i| usize::from_le_bytes(array[8 * i..8 * i + 8].try_into().unwrap()));
    Toolbar::extended(toolbar.stock, after).is_some_and(|v| v.extra == toolbar.extra)
}

// 0x23304f3 is on the recorded navigation stack. The selector keeps both
// the actual child and its physical position. Always pass both unchanged.
unsafe extern "system" fn move_focus(
    owner: usize,
    ctx: usize,
    child: usize,
    index: i32,
    flags: i32,
) {
    let original: unsafe extern "system" fn(usize, usize, usize, i32, i32) =
        unsafe { transmute(base() + 0x230b6e0) };
    if child != 0 && PANEL.load(Ordering::Acquire) != 0 {
        let toolbar = session().toolbar;
        let dest = toolbar.resolve(child, index);
        if dest != Destination::Other && verified_layout(toolbar) {
            static FIRST: std::sync::Once = std::sync::Once::new();
            FIRST.call_once(|| {
                crate::log!("Collectors Map: selector matched live toolbar child at {index}")
            });
            {
                let mut s = session();
                s.suspended = false;
                if dest == Destination::Collector
                    && s.menu.path.is_empty()
                    && !s.updating
                    && !s.pending
                {
                    s.menu.in_list = false;
                }
            }
            route_tab(dest, index, true);
        }
    }
    if active()
        && child != 0
        && let Some(i) = row_index(child)
    {
        // This is the actual focus handoff, unlike preselection during creation.
        let mut s = session();
        if !s.updating && !s.pending {
            s.menu.in_list = true;
            drop(s);
            list_event(events::FOCUSED, i);
        }
    }
    unsafe { original(owner, ctx, child, index, flags) }
}

// The selector has already saved its raw navigation coordinates before
// this call. Only this return value flows to its +0x1a4 binding. No change
// to the shared panel vtable or to the physical index used for scrolling.
unsafe extern "system" fn publish_index(panel: usize, raw: i32, vtable: usize) -> i32 {
    let get: unsafe extern "system" fn(usize, i32) -> i32 =
        unsafe { transmute(*((vtable + 0x280) as *const usize)) };
    let linear = unsafe { get(panel, raw) };
    if panel != 0 && panel == PANEL.load(Ordering::Acquire) && linear == raw {
        let toolbar = session().toolbar;
        let dest = toolbar.physical(raw);
        if dest != Destination::Other && verified_layout(toolbar) {
            session().suspended = false;
            let logical = route_tab(dest, raw, true)
                .unwrap_or_else(|| session().last_stock.unwrap_or(INSERT as i32 - 1));
            if raw >= INSERT as i32 {
                static FIRST: std::sync::Once = std::sync::Once::new();
                FIRST.call_once(|| {
                    crate::log!("Collectors Map: focus binding slot {raw}, stock value {logical}")
                });
            }
            return logical;
        }
    }
    linear
}

// A focus behavior can belong to a nested control in a native tab. Walk
// the same parent link used by the title's item-index accessor.
pub(crate) fn event_target(mut widget: usize, index: i32, named_tab: bool) -> Destination {
    let (toolbar, list, suspended) = {
        let s = session();
        (s.toolbar, s.list, s.suspended)
    };
    if toolbar.extra == 0 || suspended {
        return Destination::Other;
    }
    for _ in 0..5 {
        if widget == 0 {
            break;
        }
        if toolbar.extra == widget || toolbar.stock.contains(&widget) {
            if !verified_layout(toolbar) {
                return Destination::Other;
            }
            return toolbar.resolve(widget, index);
        }
        if list.is_some_and(|binding| binding.panel == widget) {
            return Destination::Other;
        }
        widget = ptr(widget.saturating_add(0x70));
    }
    if named_tab && verified_layout(toolbar) {
        toolbar.physical(index)
    } else {
        Destination::Other
    }
}
#[cfg(test)]
fn toolbar_event(widget: usize, index: i32, focused: bool) -> Option<i32> {
    route_tab(event_target(widget, index, false), index, focused)
}
pub(crate) fn route_tab(destination: Destination, index: i32, focused: bool) -> Option<i32> {
    let Some(cb) = CALLBACKS.get() else {
        return Some(index);
    };
    match destination {
        Destination::Collector => {
            if focused {
                {
                    let mut s = session();
                    if !active() {
                        s.restore = false;
                        s.menu.open(cb.catalog);
                        s.page_changed();
                        s.menu.in_list = false;
                    }
                    set_active(true);
                }
                // Rebuild after input dispatch, once any previous row's
                // focus handler has released the widget.
                static OPEN: std::sync::Once = std::sync::Once::new();
                OPEN.call_once(|| crate::log!("Collectors Map: private tab received focus"));
            }
            // Unfocus can also mean entering this tab's list, so wait for a
            // positively identified stock focus or a page exit to deactivate.
            None
        }
        Destination::Stock(logical) => {
            if focused && logical != index {
                static MAPPED: std::sync::Once = std::sync::Once::new();
                MAPPED.call_once(|| {
                    crate::log!(
                        "Collectors Map: native slot {index} routed to stock category {logical}"
                    )
                });
            }
            if focused {
                let mut s = session();
                s.last_stock = Some(logical);
                if active() {
                    set_active(false);
                    s.close();
                    s.suspended = true;
                    // Finish any synchronous focus callbacks before rebuilding
                    // the list. Re-entering the same stock category may not
                    // generate a fresh property notification.
                    s.restore = true;
                }
            }
            Some(logical)
        }
        Destination::Other => Some(index),
    }
}
// The private page is fully materialized. The virtualizer's backing source
// still belongs to the previous stock filter, so it cannot supply our bounds.
#[repr(C)]
#[derive(Debug, PartialEq)]
struct FocusResult {
    child: usize,
    index: i32,
    logical: i32,
    column: i32,
    row: i32,
}
const _: () = assert!(size_of::<FocusResult>() == 24);
type Position = unsafe extern "system" fn(usize, usize, *mut i32, *mut i32, *mut i32, *mut i32);

fn row_array(panel: usize, n: usize) -> Option<usize> {
    if !(1..=model::MAX_ROWS).contains(&n) || u32_at(panel + 0x16c) as usize != n {
        return None;
    }
    let rows = ptr(panel + 0x170);
    (0x10000..0x7fff_ffff_f000).contains(&rows).then_some(rows)
}

unsafe fn adjacent(
    panel: usize,
    n: usize,
    req: usize,
    position: Position,
    resume: usize,
) -> Option<FocusResult> {
    let rows = row_array(panel, n)?;
    let state = ptr(req);
    let dx = i32::from_le_bytes(read(req.checked_add(0xc)?)?);
    let dy = i32::from_le_bytes(read(req.checked_add(0x10)?)?);
    let horizontal = dx == 1 && dy == 0;
    if state == 0 || (!horizontal && (dx != 0 || !matches!(dy, -1 | 1))) {
        return None;
    }
    let current = i32::from_le_bytes(read(state.checked_add(0xd8)?)?);
    let next = match current {
        // After Back the selector can still carry a valid child index
        // from the previous page. Right follows the restored highlight.
        _ if horizontal && resume < n => resume as i32,
        _ if horizontal => return None,
        -1 if dy > 0 => 0,
        -1 => n as i32 - 1,
        i if (0..n as i32).contains(&i) => (i + dy).rem_euclid(n as i32),
        _ => return None,
    };
    let child = ptr(rows + next as usize * 8);
    if ptr(child) == 0 {
        return None;
    }
    let mut result = FocusResult {
        child,
        index: next,
        logical: 0,
        column: -1,
        row: -1,
    };
    // Same position resolver as the game's list navigation. The title
    // computes the logical index and grid coordinates for the actual child.
    unsafe {
        position(
            panel,
            child,
            &mut result.index,
            &mut result.logical,
            &mut result.column,
            &mut result.row,
        )
    };
    (result.index == next).then_some(result)
}

unsafe extern "system" fn navigate(
    panel: usize,
    out: *mut FocusResult,
    req: usize,
) -> *mut FocusResult {
    let original: unsafe extern "system" fn(usize, *mut FocusResult, usize) -> *mut FocusResult =
        unsafe { transmute(base() + NAVIGATE) };
    if active() && !out.is_null() && req != 0 {
        let (count, resume, first, total) = {
            let s = session();
            let right = u32_at(req + 0xc) == 1 && u32_at(req + 0x10) == 0;
            if !s.updating
                && (!s.pending || (right && s.refreshing_branch()))
                && s.list.is_some_and(|b| b.panel == panel && b.valid())
            {
                (
                    s.menu.current.1.len().min(WINDOW),
                    s.menu.index - s.first_visible,
                    s.first_visible,
                    s.menu.current.1.len(),
                )
            } else {
                (0, 0, 0, 0)
            }
        };
        if count != 0
            && let Some(result) = unsafe {
                adjacent(
                    panel,
                    count,
                    req,
                    transmute::<usize, Position>(base() + POSITION),
                    resume,
                )
            }
        {
            let index = step_index(
                first,
                total,
                u32_at(ptr(req) + 0xd8) as i32,
                u32_at(req + 0x10) as i32,
                result.index,
            );
            if u32_at(req + 0xc) == 1 {
                // A horizontal request within a branch opens it on this
                // input dispatch. Never turn Right on a leaf into a route.
                let can_enter = {
                    let s = session();
                    s.right_available(index as usize)
                };
                if !can_enter {
                    return unsafe { original(panel, out, req) };
                }
                unsafe { out.write(result) };
                horizontal_focus(index);
                return out;
            }
            unsafe { out.write(result) };
            session().menu.in_list = true;
            list_event(events::FOCUSED, index);
            static FIRST: std::sync::Once = std::sync::Once::new();
            FIRST.call_once(|| {
                crate::log!("Collectors Map: native list navigation row {index}, count {count}")
            });
            return out;
        }
    }
    unsafe { original(panel, out, req) }
}

fn horizontal_focus(index: i32) {
    let entering = {
        let mut s = session();
        let entering = !s.menu.in_list;
        s.menu.in_list = true;
        entering
    };
    list_event(
        if entering {
            events::FOCUSED
        } else {
            events::SELECTED
        },
        index,
    );
}

// Resolve by widget identity even where a template uses a different event
// parameter. Keep private focus events out of the stock map script.
pub(crate) fn row_index(mut widget: usize) -> Option<i32> {
    if !active() || widget == 0 {
        return None;
    }
    let s = session();
    let binding = s.list?;
    if !binding.valid() {
        return None;
    }
    let n = s.menu.current.1.len().min(WINDOW);
    let rows = row_array(binding.panel, n)?;
    for _ in 0..6 {
        let parent = ptr(widget.checked_add(0x70)?);
        if parent == binding.panel {
            return (0..n)
                .find(|i| ptr(rows + i * 8) == widget)
                .map(|i| (i + s.first_visible) as i32);
        }
        if parent == 0 {
            break;
        }
        widget = parent;
    }
    None
}

pub(crate) fn local_event(kind: u32, index: i32) -> bool {
    let logical = if (0..WINDOW as i32).contains(&index) {
        index + session().first_visible as i32
    } else if index == -1 {
        -1
    } else {
        return active();
    };
    list_event(kind, logical)
}
pub(crate) fn list_event(kind: u32, index: i32) -> bool {
    if !active() {
        return false;
    }
    let mut s = session();
    if !s.updating
        && kind == events::SELECTED
        && s.refreshing_branch()
        && (index == -1 || index == s.menu.index as i32)
    {
        drop(s);
        return action(events::DRILL_IN);
    }
    if s.updating || s.pending {
        return true;
    }
    // The title can confirm a focused row without supplying a new index.
    // Implicit confirmation can open a branch or toggle a preference, never route.
    let index = if kind == events::SELECTED
        && index == -1
        && s.menu.in_list
        && s.right_available(s.menu.index)
    {
        s.menu.index as i32
    } else {
        index
    };
    if kind == events::SELECTED && (index as usize) < s.menu.current.1.len() {
        s.menu.in_list = true;
    }
    let previous = s.menu.index;
    if matches!(kind, events::FOCUSED | events::SELECTED) && s.menu.focus(index) {
        if previous != index as usize && !s.markers.is_empty() {
            s.pan_pending = true;
        }
        let i = index as usize;
        let first = window_start(s.first_visible, i, s.menu.current.1.len());
        let shift = first != s.first_visible;
        s.first_visible = first;
        // Rebuild only after input dispatch releases its old child.
        if shift && s.list.is_some() && kind == events::FOCUSED {
            s.refresh_rows();
        }
        drop(s);
        if !shift {
            unsafe { model::set_selection(base(), i - first) }
        };
        if kind == events::SELECTED {
            return action(events::DRILL_IN);
        }
    }
    true
}
pub(crate) fn action(kind: u32) -> bool {
    if !active() {
        return false;
    }
    let Some(cb) = CALLBACKS.get() else {
        return false;
    };
    let mut s = session();
    if kind == events::DRILL_IN
        && s.right
            .recovered
            .is_some_and(|t| t.elapsed().as_millis() < 60)
    {
        return true;
    }
    if s.updating {
        return true;
    }
    // Let the title hand focus to the list even when the first row
    // submission is waiting for its native panel. Never drill twice
    // from a duplicate notification belonging to the previous page.
    if kind == events::DRILL_IN && !s.menu.in_list {
        s.menu.in_list = true;
        return false;
    }
    if s.pending && !s.refreshing_branch() {
        return kind == events::DRILL_IN;
    }
    match kind {
        events::DRILL_IN => {
            match s.menu.activate(cb.catalog) {
                Change::Page => s.page_changed(),
                Change::Waypoint(x, y) => {
                    drop(s);
                    (cb.waypoint)(x as f64, y as f64);
                }
                Change::Ignore => {}
            }
            true
        }
        events::BACK => {
            if s.menu.back(cb.catalog) {
                s.page_changed();
                true
            } else {
                // Back at the collector root closes the native map. The
                // title can leave without dispatching MENU_EXIT, so release
                // our list, tab and overlay state before passing it through.
                drop(s);
                exit();
                false
            }
        }
        events::MENU_EXIT => {
            // Exiting the pause map is not a request to pop one custom menu
            // level. Release our overlay state before the game's native exit
            // handler runs, including when a submenu is currently open.
            drop(s);
            exit();
            false
        }
        _ => false,
    }
}
pub(crate) fn exit() {
    set_active(false);
    {
        let mut s = session();
        s.close();
        s.list = None;
        s.restore = false;
        s.last_stock = None;
        s.suspended = true;
    }
    rail_header::exit();
}

// The list has a two-way virtualizing binding. While our page owns the list,
// ignore stock deltas for this exact converter and panel. The latest stock
// source is enumerated in full as soon as the player returns to a stock tab.
unsafe extern "system" fn list_delta(
    creator: usize,
    source: usize,
    target: usize,
    event: usize,
) -> u32 {
    let original: unsafe extern "system" fn(usize, usize, usize, usize) -> u32 =
        unsafe { transmute(DELTA.load(Ordering::Acquire)) };
    if active() && target != 0 {
        let binding = { session().list };
        if let Some(binding) = binding
            && binding.creator == creator
        {
            let mut interface = 0u32;
            let get_id: unsafe extern "system" fn(*mut u32) =
                unsafe { transmute(base() + 0x8e8520) };
            unsafe { get_id(&mut interface) };
            let query: unsafe extern "system" fn(usize, *const u32) -> usize =
                unsafe { transmute(*((*(target as *const usize) + 8) as *const usize)) };
            if unsafe { query(target, &interface) } == binding.panel && binding.valid() {
                return 2;
            }
        }
    }
    unsafe { original(creator, source, target, event) }
}

// The map cursor resolves owner->map->view at +30/+10/+1c0.
// Match the forward projection at 0x2a7d600 -> 0x20b5230 -> 0x4f1d350.
// The final matrix emits pixels in map-view units, not normalized coordinates.
#[derive(Clone, Copy, PartialEq)]
struct Camera {
    center: [f32; 3],
    transforms: [[f32; 16]; 4],
    dimensions: [f32; 2],
    elevation: f32,
}
fn camera(cursor: usize) -> Option<Camera> {
    let owner = ptr(cursor.checked_add(0x30)?);
    let map = ptr(owner.checked_add(0x10)?);
    let view = ptr(map.checked_add(0x1c0)?);
    if view < 0x10000 {
        return None;
    }
    let elevation = f32::from_le_bytes(read(cursor.checked_add(0x88)?)?);
    let raw = read::<12>(map.checked_add(0x300)?)?;
    let center =
        std::array::from_fn(|i| f32::from_le_bytes(raw[i * 4..i * 4 + 4].try_into().unwrap()));
    if !center.iter().all(|v| v.is_finite() && v.abs() < 100000.) {
        return None;
    }
    if !elevation.is_finite() {
        return None;
    }
    let extent = read::<8>(view.checked_add(0x19a44)?)?;
    let bytes = read::<0x240>(view.checked_add(0x1a4e0)?)?;
    let number = |b: &[u8], i: usize| f32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    let dimensions = [number(&extent, 0), number(&extent, 4)];
    let transforms =
        [0, 0x40, 0x80, 0x200].map(|off| std::array::from_fn(|i| number(&bytes, off + i * 4)));
    (dimensions.iter().all(|d| d.is_finite() && *d > 0.)
        && transforms.iter().flatten().all(|v| v.is_finite()))
    .then_some(Camera {
        center,
        transforms,
        dimensions,
        elevation,
    })
}
// The native pan resolves terrain at XY before moving the camera. Use the
// same height source on the UI thread, never the icon worker. Known Z,
// including explicit zero and underwater points, stays untouched.
#[derive(Default, Clone)]
struct Terrain {
    key: (usize, u8, u8),
    next: usize,
    heights: std::sync::Arc<Vec<f32>>,
}
fn terrain_ids() -> &'static (Vec<usize>, Vec<bool>) {
    static IDS: std::sync::OnceLock<(Vec<usize>, Vec<bool>)> = std::sync::OnceLock::new();
    IDS.get_or_init(|| {
        let ids: Vec<usize> = include_str!("../data/terrain.txt")
            .lines()
            .filter_map(|l| crate::rail_catalog::overview_index(l.parse().unwrap()))
            .collect();
        let mut flags = vec![false; crate::rail_catalog::details().len()];
        for &i in &ids {
            flags[crate::rail_catalog::points(&[])[i].id as usize] = true;
        }
        (ids, flags)
    })
}
impl Terrain {
    fn location(&self, p: &crate::rail_catalog::Point, m: &Camera) -> [f32; 3] {
        let mut xyz = p.xyz;
        if terrain_ids().1[p.id as usize] {
            xyz[2] = self
                .heights
                .get(p.id as usize)
                .copied()
                .filter(|z| z.is_finite())
                .unwrap_or(m.center[2]);
        }
        xyz
    }
}
unsafe fn sample_terrain(cursor: usize) -> Option<()> {
    let map = ptr(ptr(cursor.checked_add(0x30)?).checked_add(0x10)?);
    if map < 0x10000 {
        return None;
    }
    let key = (map, read::<1>(map + 0x3cc)?[0], read::<1>(map + 0x48a)?[0]);
    let ids = &terrain_ids().0;
    let first = {
        let mut s = session();
        if s.terrain.key != key {
            s.terrain = Terrain {
                key,
                ..Default::default()
            };
        }
        s.terrain.next
    };
    if first >= ids.len() || key.1 != 0 || key.2 != 0 {
        return None;
    }
    let addr = base() + 0x22c8290;
    if read::<7>(addr)? != [0x80, 0xb9, 0xcc, 0x03, 0, 0, 1] {
        return None;
    }
    let height: unsafe extern "system" fn(usize, f32, f32) -> f32 = unsafe { transmute(addr) };
    let all = crate::rail_catalog::points(&[]);
    let batch = &ids[first..(first + 128).min(ids.len())];
    let mut values = [f32::NAN; 128];
    for (v, &i) in values.iter_mut().zip(batch) {
        let [x, y, _] = all[i].xyz;
        let z = unsafe { height(map, x, y) };
        if z.is_finite() && z.abs() < 5000. {
            *v = z;
        }
    }
    let mut s = session();
    if s.terrain.key != key || s.terrain.next != first {
        return None;
    }
    let buf = std::sync::Arc::make_mut(&mut s.terrain.heights);
    buf.resize(crate::rail_catalog::details().len(), f32::NAN);
    for (&i, z) in batch.iter().zip(values) {
        buf[all[i].id as usize] = z;
    }
    s.terrain.next += batch.len();
    if s.terrain.next == ids.len() {
        static DONE: std::sync::Once = std::sync::Once::new();
        DONE.call_once(|| crate::log!("Collectors Map: terrain sweep complete"));
    }
    Some(())
}
fn project(m: &Camera, [x, y, z]: [f32; 3]) -> Option<[f32; 2]> {
    let mut v = [x, y, z * m.elevation, 1.];
    for a in &m.transforms {
        v = std::array::from_fn(|i| {
            v[0] * a[i] + v[1] * a[i + 4] + v[2] * a[i + 8] + v[3] * a[i + 12]
        });
    }
    let [x, y, _, w] = v;
    if !w.is_finite() || w <= 0.00001 {
        return None;
    }
    let uv = [x / w / m.dimensions[0], y / w / m.dimensions[1]];
    uv.iter().all(|u| (0.0..=1.0).contains(u)).then_some(uv)
}
#[repr(C)]
struct MapPin {
    uv: [f32; 2],
    tile: [u16; 4],
    selected: u32,
    id: u32,
    status: i32,
}
const _: () = assert!(size_of::<MapPin>() == 28);

fn pin_status(id: u32, progress: &[i8], flags: u32) -> Option<i32> {
    static FILTERS: OnceLock<Vec<u32>> = OnceLock::new();
    let masks = FILTERS.get_or_init(|| {
        let mut masks = vec![0; crate::rail_catalog::details().len()];
        for (i, row) in crate::rail_catalog::rows(&[]).iter().enumerate() {
            let mask = match row.label.as_str() {
                "Standard Vehicles" => settings::VEHICLES,
                "Standard Weapons" => settings::WEAPONS,
                "Standard Loot" => settings::LOOT,
                _ => continue,
            };
            for p in crate::rail_catalog::points(&[i]) {
                masks[p.id as usize] = mask;
            }
        }
        masks
    });
    if masks.get(id as usize)? & !flags != 0 {
        return None;
    }
    match progress.get(id as usize).copied().unwrap_or(-1) {
        1 if flags & settings::SHOW_COLLECTED == 0 => None,
        1 if flags & settings::FADE == 0 => Some(2),
        status => Some(status as i32),
    }
}

#[unsafe(no_mangle)]
extern "C" fn collectors_options() -> u32 {
    settings::flags()
}

#[unsafe(no_mangle)]
extern "C" fn collectors_minimap_enabled() -> i32 {
    // The radar pose itself is gated by gameplay camera rendering and the
    // live screen state. Pause-map cursor callbacks may keep firing after the
    // map closes, so their timestamp cannot reliably distinguish gameplay.
    i32::from(settings::enabled(settings::MINIMAP) && !active())
}
#[unsafe(no_mangle)]
extern "C" fn collectors_minimap_wake() {
    if collectors_minimap_enabled() != 0 {
        start_icons();
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn collectors_nearby(
    x: f32,
    y: f32,
    radius: f32,
    out: *mut MapPin,
    capacity: u32,
) -> u32 {
    if out.is_null()
        || !(1..=16384).contains(&capacity)
        || !x.is_finite()
        || !y.is_finite()
        || !(0.0..=5000.0).contains(&radius)
        || collectors_minimap_enabled() == 0
    {
        return 0;
    }
    let progress = crate::progress::snapshot();
    let flags = settings::flags();
    let mut nearby = Vec::new();
    for row in crate::rail_catalog::points(&[]) {
        let [a, b, _] = row.xyz;
        let dist = (a - x) * (a - x) + (b - y) * (b - y);
        if dist <= radius * radius
            && let Some(status) = pin_status(row.id, &progress, flags)
        {
            nearby.push((
                dist,
                MapPin {
                    uv: [a, b],
                    tile: row.icon,
                    selected: 0,
                    id: row.id,
                    status,
                },
            ));
        }
    }
    nearby.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    let count = nearby.len().min(capacity as usize);
    for (i, (_, pin)) in nearby.into_iter().take(count).enumerate() {
        unsafe { out.add(i).write(pin) }
    }
    count as u32
}

// The icon worker reports only a settled, actually painted point. Never
// call native map methods off-thread or set a destination on hover.
#[unsafe(no_mangle)]
unsafe extern "C" fn collectors_hover(
    id: u32,
    labels: *mut *const std::ffi::c_char,
    snap: i32,
) -> i32 {
    if !map_enabled() || labels.is_null() {
        return 0;
    }
    let Some(info) = crate::rail_catalog::details().get(id as usize) else {
        return 0;
    };
    let mut s = session();
    if !map_enabled() || s.pending || s.updating || s.suspended {
        return 0;
    }
    if snap != 0 && active() && settings::enabled(settings::SNAP) && !s.pan_pending {
        s.hover_pan = Some((id, std::time::Instant::now()));
    }
    unsafe {
        labels.write(info.title.as_ptr());
        labels.add(1).write(info.category.as_ptr());
        labels.add(2).write(info.hint.as_ptr());
    }
    1
}
fn hover_target(s: &mut Session, m: &Camera) -> Option<[f32; 3]> {
    let (id, when) = s.hover_pan.take()?;
    if !settings::enabled(settings::SNAP)
        || when.elapsed().as_millis() > 150
        || s.updating
        || s.pending
        || s.pan_pending
    {
        return None;
    }
    // Panning can put any visible sibling under the reticle. Leave list focus
    // alone so Back and explicit waypoint confirmation keep their semantics.
    let (path, _) = s.preview();
    let points = settings::points(&path);
    let row = points.iter().find(|r| r.id == id)?;
    let target = s.terrain.location(row, m);
    let [u, v] = project(m, target)?;
    let dx = (u - 0.5) * 1080. * m.dimensions[0] / m.dimensions[1];
    let dy = (v - 0.5) * 1080.;
    if !(0.25..=24. * 24.).contains(&(dx * dx + dy * dy)) {
        return None;
    }
    // A pin can be under the cursor yet far away in XY on a tilted map.
    // Bound the actual horizontal pan independently of the rendered height.
    let [cx, cy, cz] = m.center;
    let [a, b] = project(m, [cx, cy, cz])?;
    let [tx, ty] = project(m, [target[0], target[1], cz])?;
    let movement = ((tx - a) * 1080. * m.dimensions[0] / m.dimensions[1]).hypot((ty - b) * 1080.);
    if !movement.is_finite() || movement > 24. {
        return None;
    }
    static SNAP: std::sync::Once = std::sync::Once::new();
    SNAP.call_once(|| crate::log!("Collectors Map: reticle snap target validated"));
    Some(target)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn collectors_map_icons(out: *mut MapPin, capacity: u32) -> u32 {
    unsafe { project_icons(out, capacity, true) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn collectors_present_icons(out: *mut MapPin, capacity: u32) -> u32 {
    unsafe { project_icons(out, capacity, false) }
}
#[unsafe(no_mangle)]
extern "C" fn collectors_render_status(direct: i32) {
    static PREVIOUS: AtomicUsize = AtomicUsize::new(2);
    if PREVIOUS.swap(direct as usize, Ordering::Relaxed) != direct as usize {
        crate::log!(
            "Collectors Map: pause pins via {}",
            if direct != 0 {
                "D3D12 Present"
            } else {
                "desktop fallback"
            }
        );
    }
}
unsafe fn project_icons(out: *mut MapPin, capacity: u32, diagnostics: bool) -> u32 {
    // Present also draws the sidebar. Distinguish an invalid map frame
    // from a valid menu with zero visible pins (e.g. Settings).
    let inactive = if diagnostics { 0 } else { u32::MAX };
    if !map_enabled() || out.is_null() || !(1..=16384).contains(&capacity) {
        return inactive;
    }
    let mut s = session();
    let Some((live, time)) = s.camera else {
        return inactive;
    };
    if s.suspended || time.elapsed().as_millis() > 250 || s.pending || s.updating {
        return inactive;
    }
    let m = s
        .projection
        .sample(live, !diagnostics, std::time::Instant::now());
    let (path, selected) = s.preview();
    let revision = s.revision;
    let terrain = s.terrain.clone();
    drop(s);
    let points = settings::points(&path);
    // Sample the filter that actually reached the icon worker. Avoid
    // per-frame writes or logging every location during long scrolls.
    static FILTER_LOGS: AtomicUsize = AtomicUsize::new(0);
    thread_local! {
        static LAST_FILTER: std::cell::RefCell<Option<Vec<usize>>> = const { std::cell::RefCell::new(None) };
    }
    if diagnostics && !cfg!(test) && FILTER_LOGS.load(Ordering::Relaxed) < 64 {
        LAST_FILTER.with(|last| {
            if last.borrow().as_ref() != Some(&path) {
                last.replace(Some(path.clone()));
                FILTER_LOGS.fetch_add(1, Ordering::Relaxed);
                crate::log!(
                    "Collectors Map: preview {:?} {} ({} locations)",
                    path,
                    crate::page(&path).0,
                    points.len()
                );
            }
        });
    }
    let mut n = 0;
    let progress = crate::progress::snapshot();
    let flags = settings::flags();
    for (i, row) in points.iter().enumerate() {
        let Some(status) = pin_status(row.id, &progress, flags) else {
            continue;
        };
        if let Some(uv) = project(&m, terrain.location(row, &m)) {
            if n == capacity as usize {
                break;
            }
            unsafe {
                out.add(n).write(MapPin {
                    uv,
                    tile: row.icon,
                    selected: u32::from(Some(i) == selected),
                    id: row.id,
                    status,
                })
            };
            n += 1;
        }
    }
    {
        let s = session();
        if !map_enabled() || s.revision != revision || s.preview() != (path, selected) {
            return inactive;
        }
    }
    if diagnostics && n != 0 {
        static FIRST_VISIBLE: std::sync::Once = std::sync::Once::new();
        FIRST_VISIBLE
            .call_once(|| crate::log!("Collectors Map: {n} projected atlas markers in view"));
    }
    n as u32
}

// Use the title's own relative pan operation. It clamps the center,
// resolves terrain height and keeps the selected zoom. Never create a blip.
#[repr(C, align(16))]
struct PanDelta([f32; 4]);
fn delta(current: [f32; 2], target: [f32; 3]) -> Option<PanDelta> {
    if !current
        .iter()
        .chain(target.iter())
        .all(|x| x.is_finite() && x.abs() < 100000.)
    {
        return None;
    }
    Some(PanDelta([
        target[0] - current[0],
        target[1] - current[1],
        0.,
        0.,
    ]))
}
unsafe fn pan_to(cursor: usize, target: [f32; 3]) -> Option<()> {
    let b = base();
    if read::<12>(b + 0x22daac0)?
        != [
            0x56, 0x48, 0x83, 0xec, 0x60, 0xc5, 0x78, 0x29, 0x44, 0x24, 0x50, 0xc5,
        ]
        || read::<12>(b + 0x2324020)?
            != [
                0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0xe8, 0x45, 0x9c, 0xfe, 0x02, 0x48,
            ]
    {
        return None;
    }
    let owner = ptr(cursor.checked_add(0x30)?);
    let map = ptr(owner.checked_add(0x10)?);
    if map < 0x10000 || ptr(map.checked_add(0x1c0)?) < 0x10000 {
        return None;
    }
    let resolve: unsafe extern "system" fn(usize) -> usize = unsafe { transmute(b + 0x2324020) };
    if unsafe { resolve(owner) } != map {
        return None;
    }
    let center = read::<8>(map + 0x300)?;
    let offset = delta(
        [
            f32::from_le_bytes(center[..4].try_into().ok()?),
            f32::from_le_bytes(center[4..].try_into().ok()?),
        ],
        target,
    )?;
    let pan: unsafe extern "system" fn(usize, *const PanDelta) -> u8 =
        unsafe { transmute(b + 0x22daac0) };
    unsafe { pan(map, &offset) };
    Some(())
}

fn recover_right(down: i32, now: std::time::Instant) {
    let Some(cb) = CALLBACKS.get() else { return };
    let mut s = session();
    let branch = active()
        && !s.suspended
        && (!s.pending || s.refreshing_branch())
        && !s.updating
        && s.menu.in_list
        && s.right_available(s.menu.index);
    let key = branch.then_some((s.revision, s.menu.index));
    if s.right.sample(down, key, now) && s.menu.activate(cb.catalog) == Change::Page {
        s.page_changed();
        crate::log!(
            "Collectors Map: recovered missed Right into {}",
            s.menu.current.0
        );
    }
}
fn poll_right() {
    if active() {
        // Input dispatch can run several times in one frame. Limit device
        // reads while still catching taps between cursor updates.
        thread_local! { static LAST:std::cell::Cell<Option<std::time::Instant>>=const{std::cell::Cell::new(None)}; }
        let now = std::time::Instant::now();
        if LAST
            .get()
            .is_some_and(|t| now.duration_since(t).as_millis() < 4)
        {
            return;
        }
        LAST.set(Some(now));
        unsafe extern "C" {
            fn collectors_right_down() -> i32;
        }
        recover_right(unsafe { collectors_right_down() }, now);
    }
}
// The title's paused map cursor executes on the UI thread, separate from the
// script fiber. Apply newly returned marker IDs here, never from ScriptHook.
unsafe extern "system" fn map_cursor(this: usize) {
    let run: unsafe extern "system" fn(usize) = unsafe { transmute(base() + 0x2322ea0) };
    unsafe { run(this) };
    poll_right();
    flush();
    {
        let mut s = session();
        s.last_cursor = Some(std::time::Instant::now());
        if s.toolbar.extra != 0 && !s.suspended {
            drop(s);
            start_icons();
        }
    }
    if !map_enabled() || session().suspended {
        return;
    }
    {
        let sample = camera(this);
        if let Some(view) = sample {
            let _ = unsafe { sample_terrain(this) };
            let focus = {
                let mut s = session();
                if !active() {
                    None
                } else if !s.pending && !s.updating && std::mem::take(&mut s.pan_pending) {
                    s.hover_pan = None;
                    s.markers.get(s.menu.index).copied()
                } else {
                    hover_target(&mut s, &view)
                }
            };
            if let Some(target) = focus {
                let success = unsafe { pan_to(this, target) }.is_some();
                static PAN: std::sync::Once = std::sync::Once::new();
                PAN.call_once(|| crate::log!("Collectors Map: native pan dispatched={success}"));
            }
            static FIRST: std::sync::Once = std::sync::Once::new();
            FIRST.call_once(|| crate::log!("Collectors Map: sampled native map camera"));
        }
        let mut s = session();
        if let Some(m) = sample {
            if let Some(row) = s.markers.get(s.menu.index)
                && let Some([x, y]) = project(&m, *row)
                && (x - 0.5).abs() < 0.03
                && (y - 0.5).abs() < 0.03
            {
                static CENTER: std::sync::Once = std::sync::Once::new();
                CENTER.call_once(|| {
                    crate::log!(
                        "Collectors Map: selected point within 3 percent of viewport center"
                    )
                });
            }
            let now = std::time::Instant::now();
            let changed = s.projection.record(m, now);
            s.camera = Some((m, now));
            drop(s);
            start_icons();
            if changed {
                unsafe extern "C" {
                    fn collectors_camera_changed();
                }
                unsafe { collectors_camera_changed() };
            }
        }
    }
    if !active() {
        return;
    }
    let ids = {
        let mut s = session();
        if s.pending || s.updating || !s.ids_pending {
            return;
        }
        s.ids_pending = false;
        s.ids
            .iter()
            .skip(s.first_visible)
            .take(WINDOW)
            .copied()
            .collect::<Vec<_>>()
    };
    unsafe { model::set_marker_ids(base(), &ids) };
}

// Called at the end of one UI input dispatch. A selected item can safely
// be replaced here, after the game's focus handler has released the widget.
unsafe extern "system" fn after_input(manager: usize, event: usize) -> usize {
    let original: unsafe extern "system" fn(usize, usize) -> usize =
        unsafe { transmute(base() + 0x022b_eda0) };
    let result = unsafe { original(manager, event) };
    poll_right();
    flush();
    result
}

/// Called only during title mapping. The toolbar redirect is committed last;
/// any earlier failure therefore leaves navigation and the stock list intact.
pub(crate) unsafe fn install(b: usize) -> Result<(), String> {
    if CALLBACKS.get().is_none() {
        return Err("no catalog supplied".to_owned());
    }
    for &(rva, expected) in &[
        (0x232e535, &[0x39u8, 0x87, 0xa4, 1, 0, 0, 0x75, 7] as &[u8]),
        (
            0x232e544,
            &[0x89, 0x87, 0xa4, 1, 0, 0, 0x48, 0x8d, 0x97, 0xa4, 1, 0, 0],
        ),
        (0x57cee42, &[0xe8, 0xa9, 0xf6, 0xb5, 0xfc]),
        (
            0x230b6e0,
            &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x20],
        ),
        (
            0x8e8520,
            &[0x8bu8, 0x05, 0x22, 0xce, 0x08, 0x06, 0x89, 0x01, 0xc3] as &[u8],
        ),
        (
            0x22beda0,
            &[0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x8b, 0x41, 0x5c],
        ),
        (
            BUILD_TABS,
            &[
                0x48u8, 0x81, 0xec, 0xa8, 0, 0, 0, 0x44, 0x8b, 0x94, 0x24, 0xd0,
            ] as &[u8],
        ),
        (
            ADD_TAB,
            &[
                0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x41, 0x8a, 0x58, 0x28,
            ],
        ),
        (
            CLEAR,
            &[
                0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x50, 0x48, 0x8d, 0x5c, 0x24, 0x28,
            ],
        ),
        (
            BUILD_LIST,
            &[
                0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x58, 0x48, 0x89, 0xd7,
            ],
        ),
        (
            ADD_ROW,
            &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x40],
        ),
    ] {
        if (unsafe { std::slice::from_raw_parts((b + rva) as *const u8, expected.len()) })
            != expected
        {
            return Err(format!("unsupported native map function at {rva:#x}"));
        }
    }
    if ptr(b + LIST.0 + 0x358) != b + FINISH
        || ptr(b + LIST.0 + 0x2d0) != b + POSITION
        || ptr(b + LIST.0 + 0x308) != b + NAVIGATE
        || ptr(b + CTX) != b + 0x278f80
        || ptr(b + RAIL.0 + 0x280) != b + 0x2a2d040
    {
        return Err("unknown UI class layout".into());
    }
    BASE.store(b, Ordering::Release);
    host::slot(
        b + LIST.0 + 0x308,
        b + NAVIGATE,
        navigate as *const () as usize,
    )?;
    host::call_site(
        b + 0x23304f3,
        &[0xe8, 0xe8, 0xb1, 0xfd, 0xff],
        move_focus as *const () as usize,
    )?;
    host::linear_index_call(b + 0x232e52e, publish_index as *const () as usize)?;
    host::slot(
        b + 0x061bae88,
        b + 0x02322ea0,
        map_cursor as *const () as usize,
    )?;
    host::detour(
        b + 0x022e4180,
        &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xec, 0x88, 0, 0, 0,
        ],
        list_delta as *const () as usize,
        &DELTA,
    )?;
    unsafe {
        events::install(b)?;
        rail_header::install(b)?;
    }
    host::call_site(
        b + 0x05a5_4e5d,
        &[0xe8, 0xde, 1, 0, 0],
        build_list as *const () as usize,
    )?;
    host::call_site(
        b + 0x022e_4380,
        &[0xe8, 0xbb, 0x0c, 0x77, 3],
        build_list as *const () as usize,
    )?;
    host::call_site(
        b + 0x0583_fcb3,
        &[0xe8, 0xe8, 0xf0, 0xa7, 0xfc],
        after_input as *const () as usize,
    )?;
    host::call_site(
        b + 0x0100_c5e9,
        &[0xe8, 0x12, 2, 0, 0],
        build_toolbar as *const () as usize,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    static SERIAL: Mutex<()> = Mutex::new(());
    fn test_view() -> Camera {
        let mut identity = [0.; 16];
        for i in [0, 5, 10, 15] {
            identity[i] = 1.;
        }
        let mut m = Camera {
            center: [0.; 3],
            transforms: [identity; 4],
            dimensions: [2560., 1080.],
            elevation: 1.,
        };
        m.transforms[3][0] = 1280.;
        m.transforms[3][5] = -540.;
        m.transforms[3][12] = 1280.;
        m.transforms[3][13] = 540.;
        m
    }
    #[test]
    fn frame_projection_tracks_present_without_worker_advancing_it() {
        use std::time::{Duration, Instant};
        let mut frames = FrameProjection::default();
        let start = Instant::now();
        let mut m = test_view();
        // Approximate horizontal camera motion from the house in the recording.
        let positions = [
            659., 641., 619., 595., 568., 537., 502., 464., 426., 391., 355., 329., 315., 306.,
            315., 339., 372., 403., 440., 479., 515., 549., 549.,
        ];
        for (i, &x) in positions.iter().enumerate() {
            let now = start + Duration::from_millis(i as u64 * 17);
            m.transforms[3][12] = x;
            let expected = positions[i.saturating_sub(2)];
            for present in [true, false, false, false] {
                let shown = frames.sample(m, present, now);
                let px = project(&shown, [0.; 3]).unwrap()[0] * shown.dimensions[0];
                assert!((px - expected).abs() < 0.01);
            }
        }
        m.dimensions[0] = 1920.;
        m.transforms[3][12] = 900.;
        let resize = start + Duration::from_millis(391);
        assert!(frames.sample(m, true, resize) == m);
        assert!(frames.sample(m, true, resize + Duration::from_millis(16)) == m);
        m.transforms[3][12] = 950.;
        assert!(frames.sample(m, false, start + Duration::from_secs(2)) == m);
        assert!(frames.sample(m, true, start + Duration::from_secs(2)) == m);
        assert!(frames.sample(m, true, start + Duration::from_millis(2017)) == m);
    }
    #[test]
    fn desktop_uses_timed_zoom_history_without_present() {
        use std::time::{Duration, Instant};
        let mut frames = FrameProjection::default();
        let start = Instant::now();
        let mut m = test_view();
        let mut poses = Vec::new();
        for (i, x) in [0., 12., 32., 53., 45., 25., 25., 25., 25., 25.]
            .into_iter()
            .enumerate()
        {
            let t = start + Duration::from_millis([0, 17, 33, 50, 67, 84, 100, 117, 134, 150][i]);
            m.transforms[0][12] = x;
            m.transforms[2][0] = 1. + x / 60.;
            m.elevation = x / 60.;
            poses.push(m);
            let wake = frames.record(m, t);
            assert_eq!(wake, i <= 7);
            if i != 3 {
                assert!(frames.sample(m, false, t) == poses[i.saturating_sub(2)]);
            }
        }
        let t = start + Duration::from_millis(167);
        m.dimensions[0] *= 2.;
        frames.record(m, t);
        assert!(frames.sample(m, false, t) == m);
        let t = t + Duration::from_millis(17);
        m.transforms[0][12] = -50.;
        frames.record(m, t);
        assert!(frames.sample(m, true, t) == m);
        assert!(frames.sample(m, false, t) == m);
        let t = t + Duration::from_millis(200);
        m.transforms[0][12] = 80.;
        frames.record(m, t);
        assert!(frames.sample(m, false, t) == m);
    }
    #[test]
    fn projection_keeps_repeated_poses_and_complete_zoom_on_reversal() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let mut frames = FrameProjection::default();
        let a = test_view();
        let mut b = a;
        b.transforms[2][0] = 0.7;
        b.transforms[3][12] += 19.;
        b.elevation = 0.5;
        for (i, (live, expected)) in [(a, a), (b, a), (b, a), (a, b), (a, b), (a, a)]
            .into_iter()
            .enumerate()
        {
            let now = start + Duration::from_millis([0, 16, 34, 49, 66, 87][i]);
            assert!(frames.sample(live, true, now) == expected);
            assert!(frames.sample(b, false, now) == expected);
        }
    }
    #[test]
    fn native_pan_and_projection_preserve_elevation_and_zoom() {
        assert_eq!(
            delta([20., -100.], [-117., 6790., -92.]).unwrap().0,
            [-137., 6890., 0., 0.]
        );
        assert!(delta([f32::NAN, 0.], [1., 2., 3.]).is_none());
        let mut m = test_view();
        m.transforms[1][9] = 0.5;
        m.elevation = 0.;
        assert_eq!(project(&m, [0., 0., 1.]), Some([0.5, 0.5]));
        m.elevation = 1.;
        assert_eq!(project(&m, [0., 0., 1.]), Some([0.5, 0.25]));
    }
    #[test]
    fn map_projection_uses_camera_then_projection_and_clips() {
        let mut m = test_view();
        m.transforms[0][12] = -20.;
        m.transforms[1][12] = -80.;
        m.transforms[1][13] = 200.;
        m.transforms[2][0] = 0.5;
        assert_eq!(project(&m, [100., -200., 0.]), Some([0.5, 0.5]));
        assert_eq!(project(&m, [101., -199.5, 0.]), Some([0.75, 0.25]));
        assert_eq!(project(&m, [103., -200., 0.]), None);
        m.transforms[2][15] = -1.;
        assert_eq!(project(&m, [100., -200., 0.]), None);
        assert_eq!(
            crate::rail_catalog::map_tile([768, 192, 96, 96]),
            [480, 1332, 60, 60]
        );
    }
    #[test]
    fn portal_route_page_labels_and_icons_together() {
        with_toolbar(|_, _| {
            toolbar_event(22, 5, true);
            session().pending = false;
            assert!(!action(events::DRILL_IN));
            for name in [
                "Activities",
                "Missions",
                "Easter eggs",
                "Quest Lines",
                "Vice City Portals",
            ] {
                let i = session()
                    .menu
                    .current
                    .1
                    .iter()
                    .position(|r| r.label == name)
                    .unwrap();
                assert!(list_event(events::SELECTED, i as i32));
                session().pending = false;
            }
            let rows = session().menu.current.1.clone();
            assert_eq!(rows.len(), 14);
            assert_eq!(rows[0].label, "01. Badger R&D Tower");
            assert_eq!(rows[10].label, "11. Raceway (W)");
            for i in (0..14).chain((0..14).rev()) {
                assert!(list_event(events::FOCUSED, i));
                let first = session().first_visible;
                let mut strip = [[0u16; 4]; 15];
                let count =
                    unsafe { collectors_icon_snapshot(strip.as_mut_ptr(), 15, &mut 0) } as usize;
                assert_eq!(count, 10);
                assert!(strip[count..].iter().all(|tile| *tile == [0; 4]));
                let local = i as usize - first;
                assert!(local < count);
                assert_eq!(strip[local], rows[i as usize].icon);
                assert!(local_event(events::FOCUSED, local as i32));
                assert_eq!(session().menu.index, i as usize);
            }
        });
    }

    #[test]
    fn bounded_widgets_wrap_and_resolve_all_logical_rows() {
        for n in 1..=model::MAX_ROWS {
            for dy in [-1, 1] {
                let (mut index, mut first) = (0, 0);
                for _ in 0..n * 2 {
                    let local = (index - first) as i32;
                    let next = (local + dy).rem_euclid(n.min(WINDOW) as i32);
                    let logical = step_index(first, n, local, dy, next);
                    assert_eq!(logical, (index as i32 + dy).rem_euclid(n as i32));
                    index = logical as usize;
                    first = window_start(first, index, n);
                    assert!(index >= first && index - first < n.min(WINDOW));
                    assert!(first + n.min(WINDOW) <= n);
                }
                assert_eq!(index, 0);
            }
        }
        with_toolbar(|_, _| {
            toolbar_event(22, 5, true);
            session().pending = false;
            assert!(!action(events::DRILL_IN));
            list_event(events::FOCUSED, settings::INDEX as i32);
            assert!(local_event(events::SELECTED, settings::INDEX as i32));
            assert_eq!(session().menu.path, [settings::INDEX]);
            session().pending = false;
            assert!(action(events::BACK));
            assert_eq!(session().menu.index, settings::INDEX);
            assert_eq!(session().first_visible, 0);
        });
    }
    #[test]
    fn every_submenu_previews_reopens_and_clears_on_each_stock_tab() {
        use crate::settings::points;
        fn rows(path: &[usize]) -> Vec<crate::rail_logic::Row> {
            crate::page(path).1
        }
        fn title(path: &[usize]) -> String {
            crate::page(path).0
        }
        fn enumerate(path: &mut Vec<usize>, paths: &mut Vec<Vec<usize>>) {
            for (i, row) in rows(path).iter().enumerate() {
                if row.has_children {
                    path.push(i);
                    paths.push(path.clone());
                    enumerate(path, paths);
                    path.pop();
                }
            }
        }
        // Stand in for a completed native render and a camera covering the whole world.
        fn ready(camera: Camera) {
            let mut s = session();
            s.pending = false;
            s.camera = Some((camera, std::time::Instant::now()));
        }
        fn check(buf: &mut [MapPin], camera: Camera, path: &[usize], selected: Option<usize>) {
            ready(camera);
            let expected = points(path);
            let n = unsafe { collectors_map_icons(buf.as_mut_ptr(), buf.len() as u32) } as usize;
            assert_eq!(n, expected.len(), "preview {path:?}");
            for (i, p) in expected.iter().enumerate() {
                assert_eq!(
                    buf[i].uv,
                    project(&camera, p.xyz).unwrap(),
                    "{path:?} row {i}"
                );
                assert_eq!(buf[i].tile, p.icon);
                assert_eq!(buf[i].selected, u32::from(selected == Some(i)));
            }
        }
        with_toolbar(|_, children| {
            let mut paths = Vec::new();
            enumerate(&mut vec![], &mut paths);
            let mut camera = test_view();
            camera.transforms[2][0] = 0.00004;
            camera.transforms[2][5] = 0.00004;
            let mut buf: Vec<_> = (0..16384)
                .map(|_| MapPin {
                    uv: [0.; 2],
                    tile: [0; 4],
                    selected: 0,
                    id: 0,
                    status: -1,
                })
                .collect();
            let mut leaves = 0;
            let mut exits = 0;
            for path in &paths {
                let (&last, parent) = path.split_last().unwrap();
                for (slot, &widget) in children.iter().enumerate() {
                    if slot == INSERT {
                        continue;
                    }
                    assert_eq!(toolbar_event(22, 5, true), None);
                    ready(camera);
                    if slot == 0 {
                        check(&mut buf, camera, &[], None);
                    }
                    assert!(!action(events::DRILL_IN));
                    for &index in parent {
                        assert!(list_event(events::SELECTED, index as i32));
                        ready(camera);
                    }
                    assert!(list_event(events::FOCUSED, last as i32));
                    if slot == 0 {
                        check(&mut buf, camera, path, None);
                    }
                    horizontal_focus(last as i32);
                    ready(camera);
                    assert_eq!(session().menu.current.0, title(path));
                    assert!(action(events::BACK));
                    ready(camera);
                    assert_eq!(session().menu.path, parent);
                    assert_eq!(session().menu.index, last);
                    if slot == 0 {
                        check(&mut buf, camera, path, None);
                    }
                    assert!(list_event(events::SELECTED, last as i32));
                    ready(camera);
                    assert_eq!(&session().menu.path, path);
                    if slot == 0 && rows(path)[0].world.is_some() {
                        for i in 0..rows(path).len() {
                            assert!(list_event(events::FOCUSED, i as i32));
                            check(&mut buf, camera, path, Some(i));
                            leaves += 1;
                        }
                    }
                    assert_eq!(
                        toolbar_event(widget, slot as i32, true),
                        Some((slot - usize::from(slot > INSERT)) as i32)
                    );
                    assert!(!active());
                    assert_eq!(unsafe { collectors_map_icons(buf.as_mut_ptr(), 16384) }, 0);
                    exits += 1;
                }
            }
            assert_eq!(leaves, points(&[]).len() - 3);
            assert_eq!(exits, paths.len() * 9);
            println!(
                "{} branches, {leaves} focused locations, {exits} reopen and stock-tab exits",
                paths.len()
            );
        });
    }

    #[test]
    fn tilted_weapon_pin_uses_terrain_and_rejects_vertical_jump() {
        let all = crate::rail_catalog::points(&[]);
        let p = all.iter().find(|p| p.xyz == [-5707., 3412., 0.]).unwrap();
        let id = p.id as usize;
        assert!(terrain_ids().1[id]);
        let mut m = test_view();
        m.center = [-5707., 3411., 72.];
        m.transforms[0][12] = 5707.;
        m.transforms[0][13] = -3411.;
        m.transforms[0][14] = -72.;
        m.transforms[1][9] = 1.;
        m.transforms[2][0] = 0.002;
        m.transforms[2][5] = 0.006;
        let mut s = Session::default();
        assert!((project(&m, p.xyz).unwrap()[1] - 0.5) * 1080. > 220.);
        let actual = s.terrain.location(p, &m);
        assert_eq!(actual[2], 72.);
        s.hover_pan = Some((p.id, std::time::Instant::now()));
        assert_eq!(hover_target(&mut s, &m), Some(actual));
        let mut rotated = m;
        rotated.transforms[0][0] = 0.;
        rotated.transforms[0][1] = 1.;
        rotated.transforms[0][4] = -1.;
        rotated.transforms[0][5] = 0.;
        rotated.transforms[0][12] = m.center[1];
        rotated.transforms[0][13] = -m.center[0];
        let uv = project(&rotated, s.terrain.location(p, &rotated)).unwrap();
        assert!((uv[0] - 0.499).abs() < 0.0001 && (uv[1] - 0.5).abs() < 0.0001);
        s.hover_pan = Some((p.id, std::time::Instant::now()));
        assert_eq!(hover_target(&mut s, &rotated), Some(actual));
        // Simulate an old cached height that puts a distant pin inside the ring.
        let mut heights = vec![f32::NAN; crate::rail_catalog::details().len()];
        heights[id] = 0.;
        s.terrain.heights = std::sync::Arc::new(heights);
        m.center[1] -= 72.;
        m.transforms[0][13] += 72.;
        s.hover_pan = Some((p.id, std::time::Instant::now()));
        assert_eq!(hover_target(&mut s, &m), None);
        let sea = all
            .iter()
            .find(|r| r.xyz[2] == 0. && !terrain_ids().1[r.id as usize])
            .unwrap();
        assert_eq!(s.terrain.location(sea, &m), sea.xyz);
    }

    #[test]
    fn hover_snap_card_and_completed_tint() {
        unsafe extern "C" {
            fn collectors_hover_test(
                png: *const u8,
                bytes: u32,
                pin: MapPin,
                labels: *const *const std::ffi::c_char,
                pixels: *mut u32,
                w: i32,
                h: i32,
            ) -> i32;
        }
        with_toolbar(|_, _| {
            toolbar_event(22, 5, true);
            session().pending = false;
            let id = 729;
            let row = crate::rail_catalog::points(&[])
                .iter()
                .find(|p| p.id == id)
                .unwrap();
            let info = &crate::rail_catalog::details()[id as usize];
            assert_eq!(
                info.title.to_str().unwrap(),
                "Western Dirt Rocket Zombie Bobber"
            );
            assert_eq!(info.category.to_str().unwrap(), "All-Terrain");
            assert!(info.hint.to_str().unwrap().contains("Forest Mill Rd"));
            let mut labels = [std::ptr::null(); 3];
            assert_eq!(unsafe { collectors_hover(id, labels.as_mut_ptr(), 1) }, 1);
            let mut m = test_view();
            m.transforms[0][12] = -row.xyz[0] + 0.01;
            m.transforms[0][13] = -row.xyz[1];
            m.center = [row.xyz[0] - 0.01, row.xyz[1], row.xyz[2]];
            assert_eq!(hover_target(&mut session(), &m), Some(row.xyz));
            assert_eq!(hover_target(&mut session(), &m), None);
            unsafe { collectors_hover(id, labels.as_mut_ptr(), 1) };
            assert_eq!(hover_target(&mut session(), &test_view()), None);
            unsafe { collectors_hover(id, labels.as_mut_ptr(), 1) };
            assert!(!action(events::DRILL_IN));
            assert_eq!(hover_target(&mut session(), &m), None);
            // Exercise a tracked card for the completed state, including
            // the actual map sprite rather than a synthetic color swatch.
            let card = &crate::rail_catalog::points(&[0])[0];
            assert_eq!(
                unsafe { collectors_hover(card.id, labels.as_mut_ptr(), 0) },
                1
            );
            for h in [720, 1080, 1440] {
                let w = h * 16 / 9;
                let mut pixels = vec![0u32; (w * h) as usize];
                for status in [-1, 0, 1] {
                    let pin = MapPin {
                        uv: [0.5; 2],
                        tile: card.icon,
                        selected: 0,
                        id: card.id,
                        status,
                    };
                    assert_eq!(
                        unsafe {
                            collectors_hover_test(
                                ATLAS.as_ptr(),
                                ATLAS.len() as u32,
                                pin,
                                labels.as_ptr(),
                                pixels.as_mut_ptr(),
                                w,
                                h,
                            )
                        },
                        1
                    );
                    assert!(
                        pixels.iter().filter(|&&c| c >> 24 > 220).count() > (h * h / 50) as usize
                    );
                    let mut colored = false;
                    let mut gold = 0;
                    let mut muted = 0;
                    let mut opaque = 0;
                    for y in h / 2 - 20..h / 2 + 20 {
                        for x in w / 2 - 20..w / 2 + 20 {
                            let c = pixels[(y * w + x) as usize];
                            colored |= c & 255 != (c >> 16) & 255;
                            let (r, g, b) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
                            assert!(r.max(g).max(b) <= c >> 24);
                            if r > 100 && r > g && g > b + 30 {
                                gold += 1;
                            }
                            if (r, g, b, c >> 24) == (135, 116, 65, 135) {
                                muted += 1;
                            }
                            opaque = opaque.max(c >> 24);
                        }
                    }
                    assert!(colored);
                    assert_eq!(opaque, if status == 1 { 135 } else { 255 });
                    assert!(gold > 10);
                    if status == 1 {
                        assert!(muted > 10);
                    }
                    if h == 1080 && std::env::var_os("COLLECTORS_PREVIEW").is_some() {
                        let bytes = unsafe {
                            std::slice::from_raw_parts(
                                pixels.as_ptr().cast::<u8>(),
                                pixels.len() * 4,
                            )
                        };
                        std::fs::write(format!("target/preview-{status}.bgra"), bytes).unwrap();
                    }
                }
            }
        });
    }

    #[test]
    fn hud_masks_only_overlapping_pixels_at_screen_edges() {
        unsafe extern "C" {
            fn collectors_hud_test(w: i32, h: i32) -> i32;
            fn collectors_canvas_test(
                png: *const u8,
                bytes: u32,
                pins: *const MapPin,
                n: u32,
                w: i32,
                h: i32,
            ) -> i32;
        }
        let tile = crate::rail_catalog::points(&[0])[0].icon;
        for (w, h) in [
            (1280, 720),
            (1917, 1078),
            (1920, 1080),
            (2560, 1440),
            (3440, 1440),
            (3840, 2160),
        ] {
            // Right and bottom offsets from the user's 1080p HUD. Include
            // centres just outside the protected area where the sprite overlaps.
            let pin = |right: f32, y: f32| MapPin {
                uv: [1. - right * h as f32 / (1080. * w as f32), y / 1080.],
                tile,
                selected: 1,
                id: 0,
                status: -1,
            };
            let paint = |pins: &[MapPin]| unsafe {
                collectors_canvas_test(
                    ATLAS.as_ptr(),
                    ATLAS.len() as u32,
                    pins.as_ptr(),
                    pins.len() as u32,
                    w,
                    h,
                )
            };
            let covered = [
                pin(148., 145.),
                pin(75., 180.),
                pin(240., 141.),
                pin(89., 221.),
                pin(172., 830.),
                pin(112., 882.),
                pin(98., 935.),
                pin(225., 985.),
                pin(141., 1035.),
                pin(262., 999.),
                pin(130., 795.),
            ];
            assert_eq!(paint(&covered), covered.len() as i32, "lost pin at {w}x{h}");
            assert_eq!(
                unsafe { collectors_hud_test(w, h) },
                1,
                "pixel mask at {w}x{h}"
            );
            let clear = [
                pin(280., 145.),
                pin(125., 260.),
                pin(310., 1000.),
                pin(105., 730.),
            ];
            assert_eq!(paint(&clear), 4, "over-clipped at {w}x{h}");
        }
    }

    #[test]
    #[cfg(debug_assertions)]
    fn d3d12_pins_on_software_device() {
        unsafe extern "C" {
            fn collectors_warp_test() -> i32;
        }
        assert_eq!(unsafe { collectors_warp_test() }, 0);
    }
    #[test]
    #[cfg(debug_assertions)]
    fn pins_survive_hud_contention_and_fractional_panning() {
        unsafe extern "C" {
            fn collectors_flicker_test() -> i32;
        }
        assert_eq!(unsafe { collectors_flicker_test() }, 0);
    }
    #[test]
    fn camera_wake_coalesces_unpainted_frames() {
        unsafe extern "C" {
            fn collectors_wake_test() -> i32;
        }
        assert_eq!(unsafe { collectors_wake_test() }, 1);
    }
    #[test]
    fn minimap_projection_and_visibility() {
        unsafe extern "C" {
            fn collectors_minimap_test() -> i32;
        }
        assert_eq!(unsafe { collectors_minimap_test() }, 1);
        with_toolbar(|_, _| {
            let p = &crate::rail_catalog::points(&[])[0];
            let mut slot = std::mem::MaybeUninit::<MapPin>::uninit();
            let get =
                |buf: *mut MapPin| unsafe { collectors_nearby(p.xyz[0], p.xyz[1], 100., buf, 1) };
            assert_eq!(get(slot.as_mut_ptr()), 0);
            assert_eq!(toolbar_event(22, 5, true), None);
            session().pending = false;
            assert!(!action(events::DRILL_IN));
            assert!(list_event(events::SELECTED, settings::INDEX as i32));
            session().pending = false;
            assert!(list_event(events::FOCUSED, 8));
            assert!(list_event(events::SELECTED, -1));
            assert!(settings::enabled(settings::MINIMAP));
            assert_eq!(get(slot.as_mut_ptr()), 0);
            assert!(session().markers.is_empty());
            exit();
            assert_eq!(get(slot.as_mut_ptr()), 1);
            assert_eq!(unsafe { slot.assume_init_ref() }.id, 0);
            session().last_cursor = Some(std::time::Instant::now());
            assert_eq!(get(slot.as_mut_ptr()), 0);
            settings::toggle(8);
        });
    }

    #[test]
    fn settings_filter_known_and_unknown_progress() {
        let flags = settings::flags();
        assert_eq!(pin_status(0, &[1], flags), Some(1));
        assert_eq!(pin_status(0, &[1], flags & !settings::FADE), Some(2));
        assert_eq!(pin_status(0, &[1], flags & !settings::SHOW_COLLECTED), None);
        assert_eq!(pin_status(0, &[], 0), Some(-1));
        for (i, mask) in [
            (18, settings::VEHICLES),
            (19, settings::WEAPONS),
            (20, settings::LOOT),
        ] {
            let p = &crate::rail_catalog::points(&[i])[0];
            assert_eq!(pin_status(p.id, &[], mask), Some(-1));
            assert_eq!(pin_status(p.id, &[], flags & !mask), None);
        }
    }
    #[test]
    fn overview_visible_on_hover_and_hidden_on_stock_tabs() {
        with_toolbar(|_, _| {
            assert_eq!(toolbar_event(22, 5, true), None);
            let mut m = test_view();
            m.transforms[2][0] = 0.00004;
            m.transforms[2][5] = 0.00004;
            let mut buf = Vec::<MapPin>::with_capacity(16384);
            let get =
                |buf: &mut Vec<MapPin>| unsafe { collectors_map_icons(buf.as_mut_ptr(), 16384) };
            session().pending = false;
            session().camera = Some((m, std::time::Instant::now()));
            let overview_len = crate::rail_catalog::points(&[]).len();
            assert_eq!(get(&mut buf) as usize, overview_len);
            unsafe extern "C" {
                fn collectors_canvas_test(
                    png: *const u8,
                    bytes: u32,
                    pins: *const MapPin,
                    n: u32,
                    w: i32,
                    h: i32,
                ) -> i32;
            }
            let paint = |pins: *const MapPin, n, w, h| unsafe {
                collectors_canvas_test(ATLAS.as_ptr(), ATLAS.len() as u32, pins, n, w, h)
            };
            let shown = paint(buf.as_ptr(), overview_len as u32, 1920, 1080);
            assert!((50..5000).contains(&shown), "{shown}");
            let tile = unsafe { (*buf.as_ptr()).tile };
            let pins = [[0.5, 0.5], [0.501, 0.501], [0.05, 0.5], [0.75, 0.6]].map(|uv| MapPin {
                uv,
                tile,
                selected: u32::from(uv[0] == 0.501),
                id: 0,
                status: -1,
            });
            for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440)] {
                assert_eq!(paint(pins.as_ptr(), 4, w, h), 2);
                let hud = [[0.96, 0.15], [0.94, 0.9], [0.96, 0.5], [0.82, 0.9]].map(|uv| MapPin {
                    uv,
                    tile,
                    selected: 0,
                    id: 0,
                    status: -1,
                });
                assert_eq!(paint(hud.as_ptr(), 4, w, h), 4);
            }
            assert!(!action(events::DRILL_IN));
            session().camera = Some((m, std::time::Instant::now()));
            assert_eq!(get(&mut buf) as usize, settings::points(&[0]).len());
            assert!(action(events::DRILL_IN));
            session().pending = false;
            session().camera = Some((m, std::time::Instant::now()));
            assert_eq!(get(&mut buf), 480);
            list_event(events::FOCUSED, 1);
            assert_eq!(
                get(&mut buf) as usize,
                crate::rail_catalog::points(&[1]).len()
            );
            assert!(action(events::DRILL_IN));
            session().pending = false;
            session().camera = Some((m, std::time::Instant::now()));
            assert_eq!(
                get(&mut buf) as usize,
                crate::rail_catalog::points(&[1, 0]).len()
            );
            assert!(action(events::BACK));
            session().pending = false;
            session().camera = Some((m, std::time::Instant::now()));
            assert_eq!(
                get(&mut buf) as usize,
                crate::rail_catalog::points(&[1]).len()
            );
            assert!(action(events::BACK));
            session().pending = false;
            session().camera = Some((m, std::time::Instant::now()));
            assert_eq!(get(&mut buf) as usize, settings::points(&[0]).len());
            assert!(!action(events::BACK));
            assert_eq!(get(&mut buf) as usize, overview_len);
            assert_eq!(toolbar_event(17, 7, true), Some(6));
            assert_eq!(get(&mut buf), 0);
            settings::toggle(0);
            session().camera = Some((m, std::time::Instant::now()));
            assert_eq!(get(&mut buf) as usize, overview_len);
            assert!(!active());
            settings::toggle(0);
            exit();
        });
    }
    #[test]
    fn tab_reuses_treasure_tile_on_stock_and_collectors_pages() {
        with_toolbar(|_, _| {
            let mut tile = [0u16; 4];
            for (widget, index) in [(15, 4), (22, 5), (16, 6)] {
                toolbar_event(widget, index, true);
                session().last_cursor = Some(std::time::Instant::now());
                assert_eq!(unsafe { collectors_tab_tile(&mut tile) }, 1);
                assert_eq!(tile, crate::page(&[0]).1[1].icon);
                assert_eq!(tile, [672, 192, 96, 96]);
            }
            exit();
            assert_eq!(unsafe { collectors_tab_tile(&mut tile) }, 0);
        });
    }

    #[test]
    fn gutter_follows_focus_and_clears_on_tab_exit() {
        with_toolbar(|_, _| {
            assert_eq!(toolbar_event(22, 5, true), None);
            session().pending = false;
            assert!(!action(events::DRILL_IN));
            let root = crate::page(&[]).1;
            let mut strip = [[0u16; 4]; 15];
            for i in (0..4).chain((0..4).rev()).chain([3, 0]) {
                assert!(list_event(events::FOCUSED, i));
                assert_eq!(
                    unsafe { collectors_icon_snapshot(strip.as_mut_ptr(), 15, &mut 0) },
                    root.len() as u32
                );
                let first = session().first_visible;
                assert_eq!(strip[i as usize - first], root[i as usize].icon);
            }
            assert!(action(events::DRILL_IN));
            session().pending = false;
            assert!(list_event(events::FOCUSED, 1));
            assert!(action(events::DRILL_IN));
            session().pending = false;
            assert_eq!(
                unsafe { collectors_icon_snapshot(strip.as_mut_ptr(), 15, &mut 0) },
                3
            );
            assert_eq!(strip[0], [768, 192, 96, 96]);
            assert!(list_event(events::SELECTED, 0));
            assert_eq!(session().menu.current.0, "Gold Doubloon");
            session().pending = false;
            assert!(list_event(events::SELECTED, 0));
            let mut xyz = [[0.; 3]; 48];
            assert_eq!(markers(0, &mut xyz).1, 48);
            assert_eq!(xyz[0], [-117., 6790., -92.]);
            assert_eq!(toolbar_event(16, 6, true), Some(5));
            assert_eq!(
                unsafe { collectors_icon_snapshot(strip.as_mut_ptr(), 15, &mut 0) },
                0
            );
            exit();
        });
    }
    #[test]
    fn ordinary_pickups_render_white_and_unique_weapons_stay_gold() {
        use crate::rail_catalog::{points, rows};
        unsafe extern "C" {
            fn collectors_paint_test(
                png: *const u8,
                bytes: u32,
                rows: *const [u16; 4],
                n: u32,
                h: i32,
                dst: *mut u32,
                w: i32,
                bh: i32,
                phase: u32,
            ) -> i32;
        }
        for (category, group, ordinary) in [
            ("Standard Weapons", "Weapon Pickups", true),
            ("Unique Weapons", "Unique Weapon Variant", false),
        ] {
            let c = rows(&[]).iter().position(|r| r.label == category).unwrap();
            let g = rows(&[c]).iter().position(|r| r.label == group).unwrap();
            let all = points(&[c, g]);
            if ordinary {
                assert_eq!(all.len(), 234);
            }
            assert!(all.iter().all(|p| p.icon == all[0].icon));
            for tile in [rows(&[c])[g].icon, all[0].icon] {
                let mut pixels = [0u32; 1024];
                assert_eq!(
                    unsafe {
                        collectors_paint_test(
                            ATLAS.as_ptr(),
                            ATLAS.len() as u32,
                            &tile,
                            1,
                            1080,
                            pixels.as_mut_ptr(),
                            32,
                            32,
                            0,
                        )
                    },
                    1
                );
                let bright: Vec<_> = pixels
                    .into_iter()
                    .filter(|v| v >> 24 > 230 && (v >> 16 & 255) > 210)
                    .collect();
                assert!(bright.len() > 12);
                assert_eq!(bright.iter().any(|v| v & 255 < 160), !ordinary);
            }
        }
    }

    #[test]
    fn kenton_atlas_gutter_is_transparent_between_three_distinct_icons() {
        unsafe extern "C" {
            fn collectors_paint_test(
                png: *const u8,
                bytes: u32,
                rows: *const [u16; 4],
                n: u32,
                h: i32,
                dst: *mut u32,
                w: i32,
                bh: i32,
                phase: u32,
            ) -> i32;
        }
        let rows: Vec<_> = crate::rail_catalog::rows(&[1])
            .into_iter()
            .map(|r| r.icon)
            .collect();
        assert_eq!(
            rows,
            [[768, 192, 96, 96], [864, 480, 96, 96], [672, 192, 96, 96]]
        );
        for h in [720, 1080, 1440, 2160] {
            let scale = |v: usize| (v * h + 540) / 1080;
            let w = scale(32);
            let bh = scale(850);
            let mut pixels = vec![0u32; w * bh];
            assert_eq!(
                unsafe {
                    collectors_paint_test(
                        ATLAS.as_ptr(),
                        ATLAS.len() as u32,
                        rows.as_ptr(),
                        3,
                        h as i32,
                        pixels.as_mut_ptr(),
                        w as i32,
                        bh as i32,
                        0,
                    )
                },
                1
            );
            for y in [32, 96, 160] {
                assert!(
                    pixels[scale(y) * w..(scale(y) + 1) * w]
                        .iter()
                        .any(|p| p >> 24 > 200)
                );
            }
            for y in [64, 128] {
                assert!(
                    pixels[scale(y) * w..(scale(y) + 1) * w]
                        .iter()
                        .all(|p| *p == 0)
                );
            }
        }
    }
    #[test]
    fn private_list_visits_all_six_children_and_wraps() {
        unsafe extern "system" fn resolve(
            _: usize,
            child: usize,
            index: *mut i32,
            logical: *mut i32,
            column: *mut i32,
            row: *mut i32,
        ) {
            unsafe {
                let i = *(child as *const usize) as i32 - 1;
                *index = i;
                *logical = i;
                *column = -1;
                *row = i;
            }
        }
        let widgets = [1usize, 2, 3, 4, 5, 6];
        let rows = widgets.each_ref().map(|w| w as *const usize as usize);
        let mut panel = [0usize; 48];
        panel[0x168 / 8] = 6usize << 32;
        panel[0x170 / 8] = rows.as_ptr() as usize;
        let mut state = [0i32; 56];
        let mut req = [0i32; 8];
        req[..2].copy_from_slice(&unsafe { transmute::<usize, [i32; 2]>(state.as_ptr() as usize) });
        let step = |n| unsafe {
            adjacent(
                panel.as_ptr() as usize,
                n,
                req.as_ptr() as usize,
                resolve,
                3,
            )
        };
        assert_eq!(step(6), None);
        assert_eq!(step(5), None);
        for (dy, expected) in [(1, [1, 2, 3, 4, 5, 0]), (-1, [5, 4, 3, 2, 1, 0])] {
            req[4] = dy;
            for i in expected {
                let result = unsafe {
                    adjacent(
                        panel.as_ptr() as usize,
                        6,
                        req.as_ptr() as usize,
                        resolve,
                        3,
                    )
                }
                .unwrap();
                assert_eq!(
                    result,
                    FocusResult {
                        child: rows[i as usize],
                        index: i,
                        logical: i,
                        column: -1,
                        row: i
                    }
                );
                state[0xd8 / 4] = result.index;
                std::hint::black_box(&state);
            }
        }
        req[3] = 1;
        req[4] = 0;
        // The native child is still 0 but the restored highlight is 3.
        assert_eq!(
            unsafe {
                adjacent(
                    panel.as_ptr() as usize,
                    6,
                    req.as_ptr() as usize,
                    resolve,
                    3,
                )
            }
            .unwrap()
            .index,
            3
        );
        assert_eq!(step_index(11, 24, 0, 0, 3), 14);
        assert_eq!(step_index(11, 24, 99, 0, 3), 14);
        state[0xd8 / 4] = -1;
        std::hint::black_box(&state);
        assert_eq!(
            unsafe {
                adjacent(
                    panel.as_ptr() as usize,
                    6,
                    req.as_ptr() as usize,
                    resolve,
                    3,
                )
            }
            .unwrap()
            .child,
            rows[3]
        );
        req[4] = -1;
        assert_eq!(
            unsafe {
                adjacent(
                    panel.as_ptr() as usize,
                    6,
                    req.as_ptr() as usize,
                    resolve,
                    3,
                )
            },
            None
        );
    }
    const CHILDREN: [usize; 10] = [11, 12, 13, 14, 15, 22, 16, 17, 18, 19];
    fn with_toolbar(run: impl FnOnce(usize, &mut [usize; 10])) {
        let _guard = SERIAL.lock().unwrap();
        configure(crate::page, |_, _| {});
        let mut children = CHILDREN;
        let mut panel = [0usize; 0x178 / 8];
        panel[0] = base() + RAIL.0;
        panel[0x80 / 8] = MAP as usize | ((RAIL.1 as usize) << 32);
        panel[0x168 / 8] = (10usize << 32) | 12;
        panel[0x170 / 8] = children.as_mut_ptr() as usize;
        let p = panel.as_ptr() as usize;
        *session() = Session {
            toolbar: Toolbar::extended([11, 12, 13, 14, 15, 16, 17, 18, 19], children).unwrap(),
            ..Default::default()
        };
        PANEL.store(p, Ordering::Release);
        run(p, &mut children);
        exit();
        PANEL.store(0, Ordering::Release);
        std::hint::black_box(panel);
    }

    #[test]
    fn settings_right_toggles_once_and_tracks_prompt() {
        with_toolbar(|_, _| {
            toolbar_event(22, 5, true);
            session().pending = false;
            assert!(list_event(events::SELECTED, settings::INDEX as i32));
            session().pending = false;
            let initial = settings::flags();
            for i in 0..9 {
                assert!(list_event(events::FOCUSED, i));
                let mut strip = [[0u16; 4]; 15];
                let mut phase = 0;
                assert_eq!(
                    unsafe { collectors_icon_snapshot(strip.as_mut_ptr(), 15, &mut phase) },
                    9
                );
                assert_eq!(phase >> 8, i as u32 + 1);
                horizontal_focus(i);
                session().pending = false;
                assert_eq!(settings::flags(), initial ^ (1 << i));
                let t = std::time::Instant::now() - std::time::Duration::from_secs(2);
                for (ms, down) in [(0, 0), (10, 1), (80, 1), (200, 1), (220, 0)] {
                    recover_right(down, t + std::time::Duration::from_millis(ms));
                    session().pending = false;
                }
                assert_eq!(settings::flags(), initial);
                assert_eq!(session().menu.index, i as usize);
                assert_eq!(session().menu.path, [settings::INDEX]);
            }
        });
    }
    #[test]
    fn right_tap_during_root_refresh_opens_once() {
        with_toolbar(|_, _| {
            toolbar_event(22, 5, true);
            session().pending = false;
            assert!(!action(events::DRILL_IN));
            let t = std::time::Instant::now();
            recover_right(0, t);
            session().refresh_rows();
            for (ms, down) in [(8, 1), (24, 0), (60, 0), (90, 0)] {
                recover_right(down, t + std::time::Duration::from_millis(ms));
            }
            assert_eq!(session().menu.path, [0]);
            assert_eq!(session().menu.current.0, "Collections");
        });
    }

    #[test]
    fn right_recovers_only_a_missed_branch_press() {
        with_toolbar(|_, _| {
            use std::time::{Duration, Instant};
            let t = Instant::now() - Duration::from_secs(2);
            let poll = |down, ms| recover_right(down, t + Duration::from_millis(ms));
            toolbar_event(22, 5, true);
            session().pending = false;
            poll(0, 0);
            assert!(!action(events::DRILL_IN));
            poll(1, 16);
            poll(1, 80);
            assert!(session().menu.path.is_empty());
            poll(0, 96);
            poll(1, 112);
            poll(1, 162);
            assert_eq!(session().menu.path, [0]);
            session().pending = false;
            poll(1, 240);
            assert_eq!(session().menu.path, [0]);
            poll(0, 256);
            poll(1, 272);
            assert!(action(events::DRILL_IN));
            session().pending = false;
            poll(1, 330);
            assert_eq!(session().menu.path, [0, 0]);
            assert!(action(events::DRILL_IN));
            session().pending = false;
            poll(0, 350);
            poll(1, 370);
            poll(1, 440);
            assert_eq!(session().menu.path, [0, 0, 0]);
            assert!(action(events::BACK));
            session().pending = false;
            poll(0, 460);
            poll(1, 480);
            list_event(events::FOCUSED, 1);
            poll(1, 540);
            assert_eq!(session().menu.path, [0, 0]);
            poll(0, 560);
            poll(1, 580);
            poll(-1, 600);
            poll(1, 660);
            assert_eq!(session().menu.path, [0, 0]);
        });
    }

    #[test]
    fn right_during_first_bind_and_scroll_refresh() {
        with_toolbar(|_, _| {
            toolbar_event(22, 5, true);
            assert!(session().pending);
            assert!(!action(events::DRILL_IN));
            assert!(session().menu.in_list);
            session().pending = false;
            for i in [0, 3, 2, 1] {
                assert!(list_event(events::FOCUSED, i));
                session().refresh_rows();
                if i == 3 {
                    assert!(action(events::DRILL_IN));
                } else {
                    horizontal_focus(i);
                }
                assert_eq!(session().menu.path, [i as usize]);
                // A duplicate action while the child is pending stays consumed.
                assert!(action(events::DRILL_IN));
                assert_eq!(session().menu.path, [i as usize]);
                session().pending = false;
                assert!(action(events::BACK));
                session().pending = false;
                assert_eq!(session().menu.index, i as usize);
            }
        });
    }

    #[test]
    fn reopen_highlighted_category_after_back() {
        with_toolbar(|_, _| {
            toolbar_event(22, 5, true);
            session().pending = false;
            horizontal_focus(0);
            horizontal_focus(0);
            session().pending = false;
            list_event(events::FOCUSED, 1);
            for i in 0..12 {
                match i % 3 {
                    0 => horizontal_focus(1),
                    1 => assert!(list_event(events::SELECTED, -1)),
                    _ => assert!(list_event(events::SELECTED, 1)),
                }
                assert_eq!(session().menu.current.0, "Kenton's Treasures");
                session().pending = false;
                assert!(action(events::BACK));
                session().pending = false;
                assert_eq!(session().preview(), (vec![0, 1], None));
            }
        });
    }

    #[test]
    fn native_focus_without_script_events() {
        unsafe extern "system" fn linear(_: usize, index: i32) -> i32 {
            index
        }
        unsafe extern "system" fn offset(_: usize, index: i32) -> i32 {
            index + 3
        }
        with_toolbar(|panel, children| {
            let mut vt = [0usize; 0x288 / 8];
            vt[0x280 / 8] = linear as *const () as usize;
            let publish = |i| unsafe { publish_index(panel, i, vt.as_ptr() as usize) };
            for (slot, model) in [
                (0, 0),
                (1, 1),
                (2, 2),
                (3, 3),
                (4, 4),
                (5, 4),
                (6, 5),
                (7, 6),
                (8, 7),
                (9, 8),
                (8, 7),
                (7, 6),
                (6, 5),
                (5, 5),
                (4, 4),
            ] {
                assert_eq!(publish(slot), model);
                assert_eq!(active(), slot == 5);
                if slot == 5 {
                    let s = session();
                    assert_eq!(s.menu.current.0, "Collectors Map");
                    assert_eq!(s.menu.current.1.len(), 4);
                    assert!(s.pending);
                }
                assert_eq!(*children, CHILDREN);
            }
            exit();
            assert_eq!(publish(6), 5);
            assert_eq!(publish(5), 5);
            assert!(active());
            assert_eq!(publish(6), 5);
            assert!(!active());
            assert!(session().restore);
            flush();
            assert!(!session().restore);
            for invalid in [-1, 10, i32::MAX] {
                assert_eq!(publish(invalid), invalid);
            }
            assert_eq!(
                unsafe { publish_index(panel + 8, 6, vt.as_ptr() as usize) },
                6
            );
            children.swap(5, 6);
            assert_eq!(publish(6), 6);
            assert_eq!(publish(5), 5);
            assert!(!active());
            children.swap(5, 6);
            vt[0x280 / 8] = offset as *const () as usize;
            assert_eq!(unsafe { publish_index(panel, 6, vt.as_ptr() as usize) }, 9);
            events::check_native_dispatch();
        });
    }
    #[test]
    fn collector_activation_keeps_stock_selection_and_rejects_late_marker_ids() {
        with_toolbar(|_, _| {
            assert_eq!(toolbar_event(15, 4, true), Some(4));
            assert_eq!(toolbar_event(22, 5, true), None);
            assert!(active());
            // Stand in for the renderer completing each pending page. The real
            // title owns the panel, so this test never dereferences a UI pointer.
            session().pending = false;
            assert!(list_event(events::FOCUSED, 1));
            assert!(!session().menu.in_list);
            assert!(!action(events::DRILL_IN));
            assert!(list_event(events::FOCUSED, 0));
            assert!(action(events::DRILL_IN));
            assert_eq!(session().menu.current.0, "Collections");
            session().pending = false;
            assert!(action(events::DRILL_IN));
            assert_eq!(session().menu.current.0, "Collectible Cards");
            session().pending = false;
            assert!(list_event(events::FOCUSED, 0));
            assert!(action(events::DRILL_IN));
            assert_eq!(session().menu.current.0, "Los Santos Corkers");
            session().pending = false;
            let mut points = [[0.; 3]; 48];
            let (revision, count) = markers(0, &mut points);
            assert!(std::mem::take(&mut session().pan_pending));
            list_event(events::FOCUSED, 1);
            assert!(std::mem::take(&mut session().pan_pending));
            list_event(events::FOCUSED, 1);
            assert!(!session().pan_pending);
            list_event(events::FOCUSED, 0);
            let mut view = test_view();
            view.transforms[2][0] = 0.00005;
            view.transforms[2][5] = 0.00005;
            let mut pins: [MapPin; 48] = std::array::from_fn(|_| MapPin {
                uv: [0.; 2],
                tile: [0; 4],
                selected: 0,
                id: 0,
                status: -1,
            });
            session().camera = Some((view, std::time::Instant::now()));
            assert_eq!(unsafe { collectors_map_icons(pins.as_mut_ptr(), 48) }, 24);
            assert_eq!(pins[0].tile, [1080, 1272, 60, 60]);
            assert_eq!(pins[0].selected, 1);
            assert_eq!(pins[1].selected, 0);
            session().camera = Some((
                view,
                std::time::Instant::now() - std::time::Duration::from_secs(1),
            ));
            assert_eq!(unsafe { collectors_map_icons(pins.as_mut_ptr(), 48) }, 0);
            assert_eq!(count, 24);
            publish_ids(revision, &[34; 24]);
            assert!(session().ids_pending);
            assert!(action(events::BACK));
            session().pending = false;
            assert!(list_event(events::FOCUSED, 1));
            assert!(action(events::DRILL_IN));
            assert_eq!(session().menu.current.0, "Vice City Flamingos");
            publish_ids(revision, &[34; 24]);
            assert!(!session().ids_pending);
            assert_eq!(toolbar_event(16, 6, true), Some(5));
            assert!(!active());
            assert_eq!(markers(revision, &mut points).1, 0);
            assert_eq!(toolbar_event(17, 7, true), Some(6));
            assert_eq!(toolbar_event(18, 8, true), Some(7));
            assert_eq!(toolbar_event(19, 9, true), Some(8));
            events::check_dispatch([11, 12, 13, 14, 15, 22, 16, 17, 18, 19]);
            exit();
            assert_eq!(toolbar_event(16, 6, true), Some(6));
        });
    }
}
