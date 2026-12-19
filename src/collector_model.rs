//! Native PAR model for the private Collectors tab. All mutations run on
//! the map UI thread. The game's own tab array and records stay intact.
use std::mem::{offset_of, size_of, transmute};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

pub(crate) const MAX_ROWS: usize = 64;
pub(crate) const TITLE: u32 = 0xBEBE_7A01;
// No stock texture. The toolbar renderer supplies the Kenton atlas tile.
const ICON: u64 = 0;
const PAR_REGISTER: usize = 0x00C8_84B0;
const CREATE_NODE: usize = 0x014E_7310;
const BIND_NODE: usize = 0x01B1_8240;
const REGISTER_ROOT: usize = 0x01B1_8260;
const BUILD_PATH: usize = 0x0038_77D0;
const NOTIFY: usize = 0x0078_7A70;
const UI_MANAGER: usize = 0x09E2_4DA8;
const PAR_MANAGER: usize = 0x0ABC_D240;
const BINDING_RW: usize = 0x0686_4BD0;
const BINDING_RW_VTABLE: usize = 0x061B_5A60;

const fn name(s: &[u8]) -> u32 {
    let mut h = 0u32;
    let mut i = 0;
    while i < s.len() {
        h = h.wrapping_add(s[i] as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}
const ROOT: u32 = name(b"CollectorsMapNativeRoot");
const TAB: u32 = name(b"_tab");
const HEADER: u32 = name(b"_headerText");
const CHILDREN: u32 = name(b"_hasChildren");
const COUNT: u32 = name(b"_focusableItemCount");
const SELECTION: u32 = name(b"FocusLinearIndex");
const PROVIDER: u32 = name(b"UiMapDataProvider");

pub(crate) fn tab_path() -> [u32; 2] {
    [ROOT, TAB]
}
pub(crate) fn title_path() -> [u32; 3] {
    [ROOT, TAB, HEADER]
}
pub(crate) fn row_path(index: usize) -> [u32; 2] {
    if index >= MAX_ROWS {
        return [0, 0];
    }
    let mut key = *b"_row00";
    key[4] += (index / 10) as u8;
    key[5] += (index % 10) as u8;
    [ROOT, name(&key)]
}

#[repr(C)]
struct Tab {
    icon: u64,
    alt_text: u32,
    header: u32,
    mission_type: i32,
    count: i32,
    is_new: u8,
    selected: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Row {
    header: u32,
    blip_id: i32,
    blip_to_focus: i32,
    talking: u8,
    is_new: u8,
    center_blip: u8,
    children: u8,
    raw_text: usize,
}
// No handle from a stock row is ever carried across to our own row.
const EMPTY: Row = Row {
    header: 0,
    blip_id: -1,
    blip_to_focus: -1,
    talking: 0,
    is_new: 0,
    center_blip: 0,
    children: 0,
    raw_text: 0,
};
#[repr(C)]
struct Data {
    tab: Tab,
    rows: [Row; MAX_ROWS],
}
#[repr(C)]
#[derive(Default)]
struct SharedPtr {
    ptr: usize,
    ctrl: usize,
}
struct Model {
    base: usize,
    manager: usize,
    data: usize,
    header_member: usize,
    count_member: usize,
    _owner: SharedPtr,
}
static MODEL: OnceLock<Model> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);

fn valid(p: usize) -> bool {
    (0x10000..0x7FFF_FFFF_FFFF).contains(&p)
}
fn bytes<const N: usize>(address: usize) -> Option<[u8; N]> {
    let mut buf = [0u8; N];
    let mut read = 0;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const _,
            buf.as_mut_ptr().cast(),
            N,
            &mut read,
        )
    };
    (ok != 0 && read == N).then_some(buf)
}
pub(crate) fn pointer(address: usize) -> Option<usize> {
    let p = usize::from_le_bytes(bytes(address)?);
    valid(p).then_some(p)
}
fn ui_manager(base: usize) -> Option<usize> {
    let manager = pointer(base.checked_add(UI_MANAGER)?)?;
    (bytes(manager + 0x82B10) == Some([1])).then_some(manager)
}
pub(crate) fn abi_matches(base: usize) -> bool {
    let entries: &[(usize, &[u8])] = &[
        (
            PAR_REGISTER,
            &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCB],
        ),
        (
            CREATE_NODE,
            &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28],
        ),
        (
            BIND_NODE,
            &[
                0x48, 0x89, 0x91, 0xB8, 0x04, 0, 0, 0x4C, 0x89, 0x81, 0xC0, 0x04, 0, 0,
            ],
        ),
        (
            REGISTER_ROOT,
            &[
                0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x50, 0x48, 0x83, 0x3A, 0,
            ],
        ),
        (
            BUILD_PATH,
            &[
                0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xD7, 0x48, 0x89, 0xCE,
            ],
        ),
        (
            NOTIFY,
            &[
                0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x80, 0xB9, 0x10, 0x2B, 8, 0, 1,
            ],
        ),
    ];
    for &(rva, prefix) in entries {
        if !bytes::<16>(base + rva).is_some_and(|code| code.starts_with(prefix)) {
            crate::log!("Collectors Map: unexpected model entry at RVA {rva:#x}");
            return false;
        }
    }
    pointer(base + BINDING_RW) == Some(base + BINDING_RW_VTABLE)
}
#[repr(C, packed)]
struct StaticData<const N: usize> {
    par_struct: usize,
    blob_ptr: usize,
    name: u32,
    size: u32,
    flags: u16,
    offsets: [u32; N],
}
#[derive(Clone, Copy)]
enum Kind {
    Bool,
    I32,
    Hash32,
    Hash64,
    RawText,
    Embedded(usize),
}

// PAR static metadata consists of a packed structure and a blob. Each
// relative offset points to a 36-byte prefix and type-specific tail.
unsafe fn schema<T, const N: usize>(
    base: usize,
    key: u32,
    fields: [(u32, usize, Kind); N],
) -> Option<usize> {
    let mut blob = vec![0u8; 3 + N * 2];
    blob[1..3].copy_from_slice(&(N as u16).to_le_bytes());
    for (i, &(field, _, kind)) in fields.iter().enumerate() {
        let rel = u16::try_from(blob.len()).ok()?;
        blob[3 + i * 2..5 + i * 2].copy_from_slice(&rel.to_le_bytes());
        let (ty, sub, flags): (u8, u8, u16) = match kind {
            Kind::Bool => (0, 0, 0),
            Kind::I32 => (5, 0, 0),
            Kind::RawText => (0x0B, 1, 0),
            Kind::Hash32 => (0x0B, 7, 0),
            Kind::Hash64 => (0x0B, 0x0E, 2),
            Kind::Embedded(_) => (0x0C, 0, 0),
        };
        blob.extend_from_slice(&((base + BINDING_RW) as u64).to_le_bytes());
        blob.extend_from_slice(&[0; 16]);
        blob.extend_from_slice(&field.to_le_bytes());
        blob.extend_from_slice(&[ty, sub, 1, 0, 0xff, 0xff]);
        blob.extend_from_slice(&flags.to_le_bytes());
        match kind {
            Kind::Embedded(ps) => {
                blob.extend_from_slice(&(ps as u64).to_le_bytes());
                blob.extend_from_slice(&[0; 20]);
            }
            Kind::Bool | Kind::I32 => blob.extend_from_slice(&[0; 8]),
            _ => blob.extend_from_slice(&[0; 4]),
        }
    }
    // The title retains these addresses through teardown, including on
    // partial failure. Register once and keep them stable for its lifetime.
    let meta = Box::into_raw(Box::new(StaticData {
        par_struct: 0,
        blob_ptr: Box::leak(blob.into_boxed_slice()).as_mut_ptr() as usize,
        name: key,
        size: size_of::<T>() as u32,
        flags: 0x0180,
        offsets: fields.map(|(_, offset, _)| offset as u32),
    }));
    let register_static: unsafe extern "win64" fn(usize, usize) -> usize =
        unsafe { transmute(base + PAR_REGISTER) };
    let ps = unsafe { register_static(meta as usize, 0) };
    if !valid(ps)
        || pointer(ps + 0x20).is_none()
        || bytes(ps + 0x28) != Some((N as u16).to_le_bytes())
    {
        crate::log!("Collectors Map: could not validate PAR schema {key:#x} ({N} fields)");
        return None;
    }
    Some(ps)
}
unsafe fn install(base: usize, manager: usize) -> Option<Model> {
    use Kind::*;
    let tab = unsafe {
        schema::<Tab, 7>(
            base,
            name(b"CollectorsMapNativeTab"),
            [
                (name(b"_iconTiledTextureId"), offset_of!(Tab, icon), Hash64),
                (name(b"_iconAltText"), offset_of!(Tab, alt_text), Hash32),
                (HEADER, offset_of!(Tab, header), Hash32),
                (name(b"_missionType"), offset_of!(Tab, mission_type), I32),
                (COUNT, offset_of!(Tab, count), I32),
                (name(b"_isNewItem"), offset_of!(Tab, is_new), Bool),
                (SELECTION, offset_of!(Tab, selected), I32),
            ],
        )?
    };
    let members = pointer(tab + 0x20)?;
    let header_member = pointer(members + 2 * size_of::<usize>())?;
    let count_member = pointer(members + 4 * size_of::<usize>())?;
    let row = unsafe {
        schema::<Row, 8>(
            base,
            name(b"CollectorsMapNativeRow"),
            [
                (HEADER, offset_of!(Row, header), Hash32),
                (name(b"BlipId"), offset_of!(Row, blip_id), I32),
                (name(b"BlipIdToFocus"), offset_of!(Row, blip_to_focus), I32),
                (name(b"Talking"), offset_of!(Row, talking), Bool),
                (name(b"_isNewItem"), offset_of!(Row, is_new), Bool),
                (
                    name(b"DefaultToCenterBlip"),
                    offset_of!(Row, center_blip),
                    Bool,
                ),
                (CHILDREN, offset_of!(Row, children), Bool),
                (name(b"_headerRawText"), offset_of!(Row, raw_text), RawText),
            ],
        )?
    };
    let fields = std::array::from_fn(|i| {
        if i == 0 {
            (TAB, offset_of!(Data, tab), Embedded(tab))
        } else {
            let index = i - 1;
            (
                row_path(index)[1],
                offset_of!(Data, rows) + index * size_of::<Row>(),
                Embedded(row),
            )
        }
    });
    let root = unsafe { schema::<Data, { MAX_ROWS + 1 }>(base, ROOT, fields)? };
    let create: unsafe extern "win64" fn(*mut SharedPtr, *const u32) =
        unsafe { transmute(base + CREATE_NODE) };
    let bind: unsafe extern "win64" fn(usize, usize, usize, u32) =
        unsafe { transmute(base + BIND_NODE) };
    let register_root: unsafe extern "win64" fn(usize, *mut SharedPtr) =
        unsafe { transmute(base + REGISTER_ROOT) };
    let mut sp = SharedPtr::default();
    unsafe { create(&mut sp, &ROOT) };
    if !valid(sp.ptr) || !valid(sp.ctrl) || sp.ctrl % 4 != 0 {
        return None;
    }
    let data = Box::into_raw(Box::new(Data {
        tab: Tab {
            icon: ICON,
            alt_text: TITLE,
            header: TITLE,
            mission_type: 0,
            count: 0,
            is_new: 0,
            selected: 0,
        },
        rows: [EMPTY; MAX_ROWS],
    })) as usize;
    unsafe {
        bind(sp.ptr, data, root, 0);
        // Keep one reference. Give the data manager its own shared reference
        // to the node's +8 interface.
        (*((sp.ctrl + 8) as *const AtomicI32)).fetch_add(1, Ordering::AcqRel);
        let mut iface = SharedPtr {
            ptr: sp.ptr + 8,
            ctrl: sp.ctrl,
        };
        register_root(manager, &mut iface);
    }
    Some(Model {
        base,
        manager,
        data,
        header_member,
        count_member,
        _owner: sp,
    })
}

fn active(base: usize) -> Option<&'static Model> {
    MODEL
        .get()
        .filter(|m| m.base == base && ui_manager(base) == Some(m.manager))
}

pub(crate) unsafe fn register(base: usize) -> bool {
    if MODEL.get().is_some() {
        return active(base).is_some();
    }
    if !valid(base) || STARTED.load(Ordering::Acquire) {
        return false;
    }
    let Some(manager) = ui_manager(base) else {
        return false;
    };
    if pointer(base + PAR_MANAGER).is_none() || STARTED.swap(true, Ordering::AcqRel) {
        return false;
    }
    if !abi_matches(base) {
        crate::log!("Collectors Map: model ABI check failed, skipping native root");
        return false;
    }
    let Some(model) = (unsafe { install(base, manager) }) else {
        crate::log!("Collectors Map: native root registration failed");
        return false;
    };
    MODEL.set(model).is_ok()
}

unsafe fn path_key(base: usize, path: &[u32]) -> [u32; 2] {
    let build: unsafe extern "win64" fn(*mut [u32; 2], *const u32, usize) =
        unsafe { transmute(base + BUILD_PATH) };
    let mut pair = [0; 2];
    unsafe { build(&mut pair, path.as_ptr(), path.len()) };
    pair
}
unsafe fn notify(model: &Model, path: &[u32]) {
    let pair = unsafe { path_key(model.base, path) };
    let changed: unsafe extern "win64" fn(usize, *const [u32; 2]) =
        unsafe { transmute(model.base + NOTIFY) };
    unsafe { changed(model.manager, &pair) }
}
pub(crate) struct HeaderBinding {
    pub(crate) source: [u32; 2],
    pub(crate) member: usize,
    pub(crate) value: usize,
}

pub(crate) unsafe fn index_binding(base: usize) -> [u32; 2] {
    unsafe { path_key(base, &[PROVIDER, name(b"_isMapIndexOpen")]) }
}
pub(crate) unsafe fn header_bindings(base: usize) -> Option<[HeaderBinding; 2]> {
    let m = active(base)?;
    let data = m.data + offset_of!(Data, tab);
    let info = [
        HeaderBinding {
            source: unsafe { path_key(base, &[PROVIDER, HEADER]) },
            member: m.header_member,
            value: data + offset_of!(Tab, header),
        },
        HeaderBinding {
            source: unsafe { path_key(base, &[PROVIDER, COUNT]) },
            member: m.count_member,
            value: data + offset_of!(Tab, count),
        },
    ];
    info.iter()
        .all(|b| b.source[0] == PROVIDER && b.source[1] != 0)
        .then_some(info)
}
pub(crate) unsafe fn refresh_header(base: usize) {
    if let Some(m) = active(base) {
        unsafe {
            notify(m, &[PROVIDER, HEADER]);
            notify(m, &[PROVIDER, COUNT]);
        }
    }
}
pub(crate) unsafe fn set_title(base: usize, title: u32) {
    let Some(m) = active(base) else { return };
    let data = m.data as *mut Data;
    unsafe {
        if (*data).tab.header != title {
            (*data).tab.header = title;
            notify(m, &title_path())
        }
    }
}
/// Mirror the native list selection. The onscreen numerator uses the local
/// scroll viewer's own FocusLinearIndex and fwuiIndexValueConversion.
pub(crate) unsafe fn set_selection(base: usize, index: usize) {
    let Some(m) = active(base) else { return };
    let data = m.data as *mut Data;
    unsafe {
        let selected = index.min((*data).tab.count.saturating_sub(1).max(0) as usize) as i32;
        if (*data).tab.selected != selected {
            (*data).tab.selected = selected;
            notify(m, &[ROOT, TAB, SELECTION]);
        }
    }
}

/// Run on the UI thread after confirming that the script snapshot matches
/// the currently visible page revision. Reset absent, invalid and branch IDs.
pub(crate) unsafe fn set_marker_ids(base: usize, ids: &[i32]) {
    let Some(m) = active(base) else { return };
    let data = m.data as *mut Data;
    let mut dirty = [false; MAX_ROWS];
    unsafe {
        let visible = (*data).tab.count.max(0) as usize;
        for (i, flag) in dirty.iter_mut().enumerate() {
            let row = &mut (*data).rows[i];
            let id = ids
                .get(i)
                .copied()
                .filter(|&v| i < visible && row.children == 0 && v != 0)
                .unwrap_or(-1);
            if row.blip_id != id || row.blip_to_focus != id {
                row.blip_id = id;
                row.blip_to_focus = id;
                *flag = true;
            }
        }
    }
    for (i, changed) in dirty.into_iter().enumerate() {
        if changed {
            unsafe {
                notify(m, &[ROOT, row_path(i)[1], name(b"BlipId")]);
                notify(m, &[ROOT, row_path(i)[1], name(b"BlipIdToFocus")]);
            }
        }
    }
}

pub(crate) unsafe fn set_rows(base: usize, rows: &[(u32, bool)]) {
    let Some(m) = active(base) else { return };
    let data = m.data as *mut Data;
    let count = rows.len().min(MAX_ROWS);
    let mut dirty = [0u8; MAX_ROWS];
    let count_changed = unsafe {
        let old_count = (*data).tab.count;
        for (i, flags) in dirty.iter_mut().enumerate() {
            let (header, children) = rows.get(i).copied().unwrap_or_default();
            let row = &mut (*data).rows[i];
            if row.header != header {
                row.header = header;
                *flags |= 1
            }
            if row.children != children as u8 {
                row.children = children as u8;
                *flags |= 2
            }
        }
        (*data).tab.count = count as i32;
        old_count != count as i32
    };
    // Finish copying the whole page before emitting notifications.
    for (i, flags) in dirty.into_iter().enumerate() {
        if flags & 1 != 0 {
            unsafe { notify(m, &[ROOT, row_path(i)[1], HEADER]) }
        }
        if flags & 2 != 0 {
            unsafe { notify(m, &[ROOT, row_path(i)[1], CHILDREN]) }
        }
    }
    if count_changed {
        unsafe { notify(m, &[ROOT, TAB, COUNT]) }
    }
}
