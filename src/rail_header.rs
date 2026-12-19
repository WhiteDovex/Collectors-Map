//! Native map heading and footer bindings. Match only the two exact
//! UiMapDataProvider keys. Nested rows have longer source paths.
use crate::{collector_model, host};
use std::mem::{offset_of, size_of, transmute};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

const PUSH_PROPERTY: usize = 0x0100_AE30;
const ENTRY: &[u8] = &[
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x60, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x50,
];
const PAR_PROPERTY_VTABLE: usize = 0x061A_B1B0;
const FIRST_VIRTUAL: usize = 0x0183_C310;

// Native CopyFrom reads the PAR descriptor and the value. Both point
// to process-lifetime storage in the private Collectors model.
#[repr(C, align(8))]
struct Property {
    vtable: usize,
    _pad: [u8; 0xF0],
    member: usize,
    value: usize,
    _tail: [u8; 0x20],
}
const _: () = {
    assert!(size_of::<Property>() == 0x128);
    assert!(offset_of!(Property, member) == 0xF8);
    assert!(offset_of!(Property, value) == 0x100);
};

struct Binding {
    source: [u32; 2],
    property: Property,
    destination: AtomicU64,
}

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static BINDINGS: OnceLock<(usize, [Binding; 2])> = OnceLock::new();
static INDEX_KEY: OnceLock<[u32; 2]> = OnceLock::new();
static INDEX_BASE: AtomicUsize = AtomicUsize::new(0);
static SEEN: AtomicBool = AtomicBool::new(false);
pub(crate) unsafe fn observe_index(base: usize) {
    INDEX_BASE.store(base, Ordering::Release);
    INDEX_KEY.get_or_init(|| unsafe { collector_model::index_binding(base) });
}
static INDEX_OPEN: AtomicBool = AtomicBool::new(false);
pub(crate) fn sidebar(in_list: bool) -> bool {
    if !SEEN.load(Ordering::Acquire) {
        return in_list;
    }
    INDEX_OPEN.load(Ordering::Acquire)
}
static ENABLED: AtomicBool = AtomicBool::new(false);
type Push = unsafe extern "win64" fn(u32, usize, usize, *const [u32; 2], u32, u32);

unsafe extern "win64" fn push(
    count: u32,
    groups: usize,
    source: usize,
    pair: *const [u32; 2],
    target0: u32,
    target1: u32,
) {
    let original: Push = unsafe { transmute(ORIGINAL.load(Ordering::Acquire)) };
    let mut prop = source;
    let base = INDEX_BASE.load(Ordering::Acquire);
    if !pair.is_null()
        && INDEX_KEY
            .get()
            .is_some_and(|k| *k == unsafe { pair.read_unaligned() })
        && base != 0
        && collector_model::pointer(source) == Some(base + PAR_PROPERTY_VTABLE)
        && let Some(at) = collector_model::pointer(source + offset_of!(Property, value))
        && let Some([v @ 0..=1]) = crate::rail::read::<1>(at)
    {
        INDEX_OPEN.store(v != 0, Ordering::Release);
        if !SEEN.swap(true, Ordering::AcqRel) {
            crate::log!("Collectors Map: native map index visibility available, open={v}");
        }
    }
    if ENABLED.load(Ordering::Acquire)
        && !pair.is_null()
        && let Some((_, bindings)) = BINDINGS.get()
        && let Some(binding) = bindings
            .iter()
            .find(|b| b.source == unsafe { pair.read_unaligned() })
        && crate::rail::active()
    {
        // Pin a separate target for each source. Never cache widget pointers.
        let target = u64::from(target0) | (u64::from(target1) << 32);
        if target != 0 {
            let current = binding.destination.load(Ordering::Acquire);
            if current == target
                || (current == 0
                    && binding
                        .destination
                        .compare_exchange(0, target, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok())
            {
                prop = std::ptr::addr_of!(binding.property) as usize;
            }
        }
    }
    // Preserve the full engine pointer and original binding route.
    unsafe { original(count, groups, prop, pair, target0, target1) }
}

pub(crate) unsafe fn install(base: usize) -> Result<(), String> {
    if ORIGINAL.load(Ordering::Acquire) != 0 {
        return Ok(());
    }
    if collector_model::pointer(base + PAR_PROPERTY_VTABLE) != Some(base + FIRST_VIRTUAL) {
        return Err("unsupported PAR title property vtable".into());
    }
    host::detour(
        base + PUSH_PROPERTY,
        ENTRY,
        push as *const () as usize,
        &ORIGINAL,
    )
}

/// Run after setting rail focus and page title. When leaving Collectors the
/// same notification retrieves the current native title and count.
pub(crate) unsafe fn refresh(base: usize, active: bool) {
    if ORIGINAL.load(Ordering::Acquire) == 0 {
        return;
    }
    if active && BINDINGS.get().is_none() {
        let Some(info) = (unsafe { collector_model::header_bindings(base) }) else {
            return;
        };
        let bindings = info.map(|info| Binding {
            source: info.source,
            property: Property {
                vtable: base + PAR_PROPERTY_VTABLE,
                _pad: [0; 0xF0],
                member: info.member,
                value: info.value,
                _tail: [0; 0x20],
            },
            destination: AtomicU64::new(0),
        });
        let _ = BINDINGS.set((base, bindings));
    }
    if !BINDINGS.get().is_some_and(|(image, _)| *image == base) {
        return;
    }
    let was_active = ENABLED.swap(active, Ordering::AcqRel);
    if was_active || active {
        unsafe { collector_model::refresh_header(base) }
    }
}

pub(crate) fn exit() {
    SEEN.store(false, Ordering::Release);
    INDEX_OPEN.store(false, Ordering::Release);
    ENABLED.store(false, Ordering::Release);
    if let Some((_, bindings)) = BINDINGS.get() {
        for binding in bindings {
            binding.destination.store(0, Ordering::Release)
        }
    }
}
