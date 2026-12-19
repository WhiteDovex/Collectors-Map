//! Single-player native Map extension for the Victory title-mapping ABI.
mod collector_model;
mod host;
mod progress;
mod rail;
mod rail_catalog;
mod rail_events;
mod rail_header;
mod rail_logic;
mod settings;
use std::ffi::c_char;
use std::io::Write;
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::core::w;
static TITLE: AtomicUsize = AtomicUsize::new(0);
static WAYPOINT: AtomicU64 = AtomicU64::new(0);
static ORIG_EXIT: AtomicUsize = AtomicUsize::new(0);
static ORIG_TEXT: AtomicUsize = AtomicUsize::new(0);
static INSTALL: OnceLock<i32> = OnceLock::new();
fn status(message: std::fmt::Arguments<'_>) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    let logs = dir
        .parent()
        .map(|p| p.join("logs"))
        .filter(|p| p.is_dir() && dir.ends_with("bin"))
        .or_else(|| Some(dir.join("logs")).filter(|p| p.is_dir()))
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("collectors-rail.log"))
    {
        let _ = writeln!(f, "[{}] {}", std::process::id(), message);
    }
}
#[macro_export]
macro_rules! log {($($arg:tt)*)=>{$crate::status(format_args!($($arg)*))}}
fn page(path: &[usize]) -> rail_logic::Page {
    settings::page(path)
}
fn queue_waypoint(x: f64, y: f64) {
    if x.is_finite() && y.is_finite() {
        let xy = (x as f32).to_bits() as u64 | (((y as f32).to_bits() as u64) << 32);
        WAYPOINT.store(xy, Ordering::Release);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn collectors_map_title_image_base() -> usize {
    TITLE.load(Ordering::Acquire)
}
/// # Safety
/// The script bridge passes one valid native ID or -1 per point.
/// The receiving thread never calls game UI methods.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn collectors_map_publish_marker_ids(
    revision: u64,
    ids: *const i32,
    count: u32,
) {
    if ids.is_null() || count == 0 || count > 48 {
        return;
    }
    rail::publish_ids(revision, unsafe {
        std::slice::from_raw_parts(ids, count as usize)
    });
}
#[unsafe(no_mangle)]
pub extern "C" fn collectors_map_is_active() -> u8 {
    // Do not request legacy player samples. Wake the old bridge only to
    // service a queued waypoint if the game paused its script fiber.
    u8::from(WAYPOINT.load(Ordering::Acquire) != 0)
}
#[unsafe(no_mangle)]
pub extern "C" fn collectors_map_publish_player_position(_: f32, _: f32, _: f32, _: f32) {}
/// # Safety
/// Caller supplies two writable floats on the ScriptHook VI fiber.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn collectors_map_take_waypoint(x: *mut f32, y: *mut f32) -> i32 {
    if x.is_null() || y.is_null() {
        return 0;
    }
    let xy = WAYPOINT.swap(0, Ordering::AcqRel);
    if xy == 0 {
        return 0;
    }
    unsafe {
        *x = f32::from_bits(xy as u32);
        *y = f32::from_bits((xy >> 32) as u32)
    }
    1
}
/// # Safety
/// Pass a writable count and capacity XYZ triples. If the returned revision
/// equals known, both buffers are untouched.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn collectors_map_marker_page(
    known: u64,
    xyz: *mut f32,
    capacity: u32,
    count: *mut u32,
) -> u64 {
    if xyz.is_null() || count.is_null() || capacity == 0 {
        return 0;
    }
    let mut buffer = [[0f32; 3]; 48];
    let (version, written) = rail::markers(known, &mut buffer[..capacity.min(48) as usize]);
    if version != known {
        unsafe {
            std::ptr::copy_nonoverlapping(buffer.as_ptr().cast::<f32>(), xyz, 3 * written);
            *count = written as u32;
        }
    }
    version
}
unsafe extern "system" fn text(ctx: usize, id: u32, flag: u32) -> *const c_char {
    if id == collector_model::TITLE {
        return c"Collectors Map".as_ptr();
    }
    if let Some(label) = rail::lookup(id) {
        return label.as_ptr();
    }
    let original: unsafe extern "system" fn(usize, u32, u32) -> *const c_char =
        unsafe { std::mem::transmute(ORIG_TEXT.load(Ordering::Acquire)) };
    unsafe { original(ctx, id, flag) }
}
unsafe extern "system" fn leave(host: usize, a: usize, b: usize, c: usize) -> usize {
    if host != 0 && unsafe { *((host + 0x188) as *const u32) } == 0x8424acfb {
        rail::exit()
    }
    let original: unsafe extern "system" fn(usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(ORIG_EXIT.load(Ordering::Acquire)) };
    unsafe { original(host, a, b, c) }
}

unsafe extern "C" {
    fn collectors_attach_markers() -> i32;
}
// By the first map refresh ScriptHook can finish its own startup. Retry
// on a later toolbar build if the host loads the scripting API late.
pub(crate) fn attach_markers() {
    static RESULT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(i32::MIN);
    if RESULT.load(Ordering::Acquire) == 0 {
        return;
    }
    let status = unsafe { collectors_attach_markers() };
    if RESULT.swap(status, Ordering::AcqRel) != status {
        match status {
            0 => log!("Collectors Map: manual waypoint bridge registered"),
            1 => log!("Collectors Map: ScriptHook VI unavailable, native menu only"),
            2 => log!("Collectors Map: existing marker plugin detected"),
            _ => log!("Collectors Map: marker bridge inactive ({status})"),
        }
    }
}
fn multiplayer_requested() -> bool {
    if std::env::var_os("CNF_SIXM").is_some_and(|v| v != "0") {
        return true;
    }
    if std::env::var_os("LARP_LOAD_DLLS").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|p| {
            p.file_name().and_then(|f| f.to_str()).is_some_and(|f| {
                f.eq_ignore_ascii_case("sixm_host.dll") || f.eq_ignore_ascii_case("sixm.dll")
            })
        })
    }) {
        return true;
    }
    unsafe {
        !GetModuleHandleW(w!("sixm_host.dll")).is_null()
            || !GetModuleHandleW(w!("sixm.dll")).is_null()
    }
}
fn prepare(base: usize) -> Result<(), String> {
    // Require the supported Xbox Series master build. Check the original
    // instructions and pointers in the mapped image, not just its name.
    if !collector_model::abi_matches(base) {
        return Err("unsupported PAR model ABI".into());
    }
    host::detour(
        base + 0x375d280,
        &[
            0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40, 0x45, 0x31, 0xc9, 0x31, 0xf6,
        ],
        text as *const () as usize,
        &ORIG_TEXT,
    )?;
    ORIG_EXIT.store(base + 0x57e5970, Ordering::Release);
    host::slot(
        base + 0x62f6db0,
        base + 0x57e5970,
        leave as *const () as usize,
    )?;
    rail::configure(page, queue_waypoint);
    unsafe { rail::install(base) }
}
#[repr(C)]
pub struct TitleInfo {
    size: u32,
    version: u32,
    image_base: usize,
}
/// # Safety
/// Called once by the runner after mapping its title and before execution.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn victory_on_title_mapped(ptr: *const TitleInfo) -> i32 {
    let Some(info) = (unsafe { ptr.as_ref() }) else {
        return -1;
    };
    if info.version != 1 || info.size < 32 || info.image_base == 0 {
        return -2;
    }
    if multiplayer_requested() {
        return 0;
    }
    *INSTALL.get_or_init(|| {
        let b = info.image_base;
        if let Err(e) = prepare(b).and_then(|_| host::commit()) {
            log!("Stock map retained. {e}");
            return 0;
        }
        TITLE.store(b, Ordering::Release);
        let _ = std::thread::Builder::new()
            .name("collectors-catalog".into())
            .spawn(|| {
                settings::flags();
                rail_catalog::preload();
            });
        log!("Collectors Map 0.8.25: native selector, category events and icon catalog ready");
        0
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn waypoint_handoff() {
        queue_waypoint(-114.25, 551.5);
        let (mut x, mut y) = (0., 0.);
        unsafe {
            assert_eq!(collectors_map_take_waypoint(&mut x, &mut y), 1);
            assert_eq!((x, y), (-114.25, 551.5));
            assert_eq!(collectors_map_take_waypoint(&mut x, &mut y), 0);
        }
    }
}
