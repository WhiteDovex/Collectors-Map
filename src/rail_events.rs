//! Translate physical positions only at the toolbar's script-event boundary.
//! Never change where the game's navigation or focus behaviors think they are.
use crate::rail_logic::Destination;
use crate::{host, rail};
use std::cell::Cell;
use std::mem::{MaybeUninit, transmute};
use std::sync::atomic::{AtomicUsize, Ordering};
static ORIGINAL_FOCUS: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_ACTION: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_PUSH: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_NATIVE: AtomicUsize = AtomicUsize::new(0);
static ITEM_INDEX: AtomicUsize = AtomicUsize::new(0);
pub(crate) const FOCUSED: u32 = 0x984750e7;
pub(crate) const UNFOCUSED: u32 = 0xda4d50f6;
pub(crate) const SELECTED: u32 = 0xb841988c;
const HOTKEY: u32 = 0x4a865ede;
pub(crate) const DRILL_IN: u32 = 0x79b7a4bc;
pub(crate) const BACK: u32 = 0x37418674;
pub(crate) const MENU_EXIT: u32 = 0x48da7a6d;

fn map_menu(id: u32) -> bool {
    matches!(id, 0x7ee5dfb9 | 0xe673d836)
}
fn toolbar(id: u32) -> bool {
    matches!(id, 0x2992cae8 | 0xc568731d)
}
fn action(id: u32) -> Option<u32> {
    match id {
        DRILL_IN | 0x3dc24220 => Some(DRILL_IN),
        BACK | 0x2ec1aa1b => Some(BACK),
        MENU_EXIT | 0xd00f9f01 => Some(MENU_EXIT),
        _ => None,
    }
}
#[derive(Clone, Copy)]
#[repr(C)]
struct Event {
    kind: u32,
    index: i32,
    param: u32,
    tail: [MaybeUninit<u8>; 12],
}
#[repr(align(16))]
struct Aligned(Event);
const _: () = assert!(size_of::<Event>() == 24);
// Both widget paths call the same dispatcher synchronously. Restrict a
// source to its own channel and parameter so nested events cannot inherit it.
thread_local! {static SOURCE:Cell<Option<(usize,u32,u32)>>=const{Cell::new(None)};}
type Focus = unsafe extern "system" fn(usize, u32, u8);
type Action = unsafe extern "system" fn(usize, usize, usize, u32, i32) -> usize;
type Push = unsafe extern "system" fn(usize, u32, *const Event) -> u32;
type Native = unsafe extern "system" fn(usize, usize, u32, usize) -> u8;
type GetIndex = unsafe extern "system" fn(usize) -> i32;

// The UI action bus uses its own event objects, independent of the script
// queue. Limit the override to its one index read for the exact sender.
thread_local! {static CAPTURE:Cell<Option<(usize,i32)>>=const{Cell::new(None)};}
unsafe extern "system" fn native_index(widget: usize) -> i32 {
    if let Some((source, index)) = CAPTURE.get()
        && source == widget
    {
        return index;
    }
    let get: GetIndex = unsafe { transmute(ITEM_INDEX.load(Ordering::Acquire)) };
    unsafe { get(widget) }
}
unsafe extern "system" fn native_action(
    sender: usize,
    widget: usize,
    flags: u32,
    context: usize,
) -> u8 {
    let original: Native = unsafe { transmute(ORIGINAL_NATIVE.load(Ordering::Acquire)) };
    let mut mapped = None;
    if widget != 0
        && flags & 9 != 0
        && rail::has_panel()
        && sender != 0
        && unsafe { *((sender + 0x10) as *const u32) } != u32::MAX
    {
        if let Some(i) = rail::row_index(widget) {
            let kind = if flags & 8 != 0 {
                SELECTED
            } else if flags & 2 != 0 {
                FOCUSED
            } else {
                UNFOCUSED
            };
            if rail::list_event(kind, i) {
                return 1;
            }
        }
        let get: GetIndex = unsafe { transmute(ITEM_INDEX.load(Ordering::Acquire)) };
        let raw = unsafe { get(widget) };
        let dest = rail::event_target(widget, raw, false);
        if dest != Destination::Other {
            let focused = if flags & 1 != 0 { flags & 2 != 0 } else { true };
            let Some(index) = rail::route_tab(dest, raw, focused) else {
                return 1;
            };
            mapped = Some((widget, index));
        }
    }
    let prev = CAPTURE.replace(mapped);
    let result = unsafe { original(sender, widget, flags, context) };
    CAPTURE.set(prev);
    result
}

unsafe extern "system" fn focus(behavior: usize, kind: u32, flag: u8) {
    let original: Focus = unsafe { transmute(ORIGINAL_FOCUS.load(Ordering::Acquire)) };
    if matches!(kind, FOCUSED | UNFOCUSED) && behavior != 0 {
        let owner = unsafe { *((behavior + 0x30) as *const usize) };
        if owner != 0 {
            let widget = unsafe { *((owner + 0x10) as *const usize) };
            let channel = unsafe { *((behavior + 0x40) as *const u32) };
            let param = unsafe { *((behavior + 0x44) as *const u32) };
            let prev = SOURCE.replace(Some((widget, channel, param)));
            unsafe { original(behavior, kind, flag) };
            SOURCE.set(prev);
            return;
        }
    }
    unsafe { original(behavior, kind, flag) }
}
// Generic action behavior. The item comes from R8 and the optional index
// override is the fifth argument. Let the original apply it and construct
// the complete event before we translate anything.
unsafe extern "system" fn item_action(
    behavior: usize,
    ctx: usize,
    widget: usize,
    flags: u32,
    index: i32,
) -> usize {
    let original: Action = unsafe { transmute(ORIGINAL_ACTION.load(Ordering::Acquire)) };
    if behavior == 0 || widget == 0 || flags & 9 == 0 {
        return unsafe { original(behavior, ctx, widget, flags, index) };
    }
    if flags & 8 != 0
        && let Some(i) = rail::row_index(widget)
        && rail::list_event(SELECTED, i)
    {
        return 2;
    }
    let channel = unsafe { *((behavior + 8) as *const u32) };
    let param = unsafe { *((behavior + 0x10) as *const u32) };
    let prev = SOURCE.replace(Some((widget, channel, param)));
    let result = unsafe { original(behavior, ctx, widget, flags, index) };
    SOURCE.set(prev);
    result
}
unsafe extern "system" fn push(mgr: usize, channel: u32, ptr: *const Event) -> u32 {
    let original: Push = unsafe { transmute(ORIGINAL_PUSH.load(Ordering::Acquire)) };
    if ptr.is_null() || (!map_menu(channel) && SOURCE.get().is_none()) {
        return unsafe { original(mgr, channel, ptr) };
    }
    let event = unsafe { ptr.read() };
    if matches!(event.kind, FOCUSED | UNFOCUSED | SELECTED) {
        let widget = SOURCE
            .get()
            .filter(|&(_, c, p)| channel == c && event.param == p)
            .map_or(0, |(w, _, _)| w);
        let named_tab = map_menu(channel) && toolbar(event.param);
        if map_menu(channel)
            && let Some(i) = rail::row_index(widget)
        {
            SOURCE.set(None);
            if rail::list_event(event.kind, i) {
                return 2;
            }
        }
        if widget != 0 || named_tab {
            let dest = rail::event_target(widget, event.index, named_tab);
            if widget != 0 {
                SOURCE.set(None);
            }
            if dest != Destination::Other {
                let Some(index) = rail::route_tab(dest, event.index, event.kind != UNFOCUSED)
                else {
                    return 2;
                };
                if index != event.index {
                    let copy = Aligned(Event { index, ..event });
                    return unsafe { original(mgr, channel, &copy.0) };
                }
                return unsafe { original(mgr, channel, ptr) };
            }
        }
    }
    if !map_menu(channel) {
        return unsafe { original(mgr, channel, ptr) };
    }
    if matches!(event.param, 0x612ec968 | 0xd96f0070)
        && matches!(event.kind, FOCUSED | UNFOCUSED | SELECTED)
        && rail::local_event(event.kind, event.index)
    {
        return 2;
    } else if matches!(event.kind, HOTKEY | SELECTED)
        && let Some(code) = action(event.param)
        && rail::action(code)
    {
        return 2;
    }
    unsafe { original(mgr, channel, ptr) }
}
pub(crate) unsafe fn install(b: usize) -> Result<(), String> {
    ITEM_INDEX.store(b + 0x22f8fb0, Ordering::Release);
    host::detour(
        b + 0x2329450,
        &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x60,
        ],
        native_action as *const () as usize,
        &ORIGINAL_NATIVE,
    )?;
    host::call_site(
        b + 0x232949d,
        &[0xe8, 0x0e, 0xfb, 0xfc, 0xff],
        native_index as *const () as usize,
    )?;
    let dispatch = &[
        0x8b, 0x56, 0x40, 0xe8, 0x9c, 0xbf, 0x85, 0xff, 0x89, 0x7e, 0x4c,
    ];
    if unsafe { std::slice::from_raw_parts((b + 0x233a7bc) as *const u8, dispatch.len()) }
        != dispatch
    {
        return Err("unsupported toolbar dispatcher".into());
    }
    host::detour(
        b + 0x22f8eb0,
        &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x50,
        ],
        item_action as *const () as usize,
        &ORIGINAL_ACTION,
    )?;
    host::detour(
        b + 0x233a700,
        &[
            0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x58,
        ],
        focus as *const () as usize,
        &ORIGINAL_FOCUS,
    )?;
    host::detour(
        b + 0x1b96760,
        &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xec, 0x78, 1, 0, 0,
        ],
        push as *const () as usize,
        &ORIGINAL_PUSH,
    )
}

#[cfg(test)]
pub(crate) fn check_native_dispatch() {
    use std::sync::atomic::AtomicI32;
    static RECEIVED: AtomicI32 = AtomicI32::new(-1);
    unsafe extern "system" fn get(widget: usize) -> i32 {
        match widget {
            22 => 5,
            16 => 6,
            17 => 7,
            18 => 8,
            19 => 9,
            _ => 6,
        }
    }
    unsafe extern "system" fn receive(_: usize, w: usize, _: u32, _: usize) -> u8 {
        RECEIVED.store(unsafe { native_index(w) }, Ordering::Relaxed);
        1
    }
    ITEM_INDEX.store(get as *const () as usize, Ordering::Release);
    ORIGINAL_NATIVE.store(receive as *const () as usize, Ordering::Release);
    let sender = [0u32; 6];
    for (widget, flags, want) in [
        (22, 3, -1),
        (22, 1, -1),
        (16, 3, 5),
        (17, 8, 6),
        (18, 3, 7),
        (19, 3, 8),
        (16, 16, 6),
        (44, 3, 6),
    ] {
        RECEIVED.store(-1, Ordering::Relaxed);
        assert_eq!(
            unsafe { native_action(sender.as_ptr() as usize, widget, flags, 0) },
            1
        );
        assert_eq!(RECEIVED.load(Ordering::Relaxed), want);
        assert_eq!(CAPTURE.get(), None);
    }
    ITEM_INDEX.store(0, Ordering::Release);
    ORIGINAL_NATIVE.store(0, Ordering::Release);
}
// Exercise the actual focus -> script-event boundary without a running game.
// The fake callbacks reproduce the observed behavior layout and event fields.
#[cfg(test)]
pub(crate) fn check_dispatch(widgets: [usize; 10]) {
    use std::sync::atomic::AtomicI32;
    static OBSERVED: AtomicI32 = AtomicI32::new(-1);
    unsafe extern "system" fn receive(_: usize, _: u32, event: *const Event) -> u32 {
        OBSERVED.store(unsafe { (*event).index }, Ordering::Relaxed);
        2
    }
    unsafe extern "system" fn emit(behavior: usize, kind: u32, _: u8) {
        let fields = behavior as *const u32;
        let event = Event {
            kind,
            index: unsafe { *fields.add(0x4c / 4) } as i32,
            param: unsafe { *fields.add(0x44 / 4) },
            tail: [MaybeUninit::uninit(); 12],
        };
        unsafe { push(0, *fields.add(0x40 / 4), &event) };
    }
    unsafe extern "system" fn emit_action(
        behavior: usize,
        _: usize,
        _: usize,
        flags: u32,
        index: i32,
    ) -> usize {
        let fields = behavior as *const u32;
        let event = Event {
            kind: match flags {
                1 => UNFOCUSED,
                3 => FOCUSED,
                8 => SELECTED,
                _ => HOTKEY,
            },
            index,
            param: unsafe { *fields.add(0x10 / 4) },
            tail: [MaybeUninit::uninit(); 12],
        };
        unsafe { push(0, *fields.add(8 / 4), &event) as usize }
    }
    ORIGINAL_ACTION.store(emit_action as *const () as usize, Ordering::Release);
    ORIGINAL_FOCUS.store(emit as *const () as usize, Ordering::Release);
    ORIGINAL_PUSH.store(receive as *const () as usize, Ordering::Release);
    for (channel, param) in [(0x7ee5dfb9u32, 0x2992cae8u32), (0xe673d836, 0xc568731d)] {
        for i in (0..10).chain((0..10).rev()) {
            let owner = [0usize, 0, widgets[i]];
            let mut behavior = [0usize; 11];
            behavior[6] = owner.as_ptr() as usize;
            behavior[8] = channel as usize | ((param as usize) << 32);
            behavior[9] = i << 32;
            for kind in [FOCUSED, UNFOCUSED] {
                OBSERVED.store(-1, Ordering::Relaxed);
                unsafe { focus(behavior.as_ptr() as usize, kind, 0) };
                assert_eq!(
                    OBSERVED.load(Ordering::Relaxed),
                    [0, 1, 2, 3, 4, -1, 5, 6, 7, 8][i]
                );
                assert_eq!(rail::active(), i == 5);
                assert_eq!(SOURCE.get(), None);
            }
            // Repeat via the generic action dispatcher and a focusable
            // descendant. This route never runs the dedicated focus hook.
            let mut child = [0usize; 16];
            child[0x70 / 8] = widgets[i];
            let mut sender = [0u32; 6];
            sender[2] = channel;
            sender[4] = param ^ 1; // Widget ancestry alone identifies the tab.
            for flags in [3, 8, 1] {
                OBSERVED.store(-1, Ordering::Relaxed);
                let result = unsafe {
                    item_action(
                        sender.as_ptr() as usize,
                        0,
                        child.as_ptr() as usize,
                        flags,
                        i as i32,
                    )
                };
                assert_eq!(result, 2);
                assert_eq!(
                    OBSERVED.load(Ordering::Relaxed),
                    [0, 1, 2, 3, 4, -1, 5, 6, 7, 8][i]
                );
                assert_eq!(rail::active(), i == 5);
                assert_eq!(SOURCE.get(), None);
            }
            // A direct event has no captured widget. Only translate the
            // exact toolbar channel, and keep the original message intact.
            for kind in [FOCUSED, SELECTED, UNFOCUSED] {
                let event = Event {
                    kind,
                    index: i as i32,
                    param,
                    tail: [MaybeUninit::uninit(); 12],
                };
                OBSERVED.store(-1, Ordering::Relaxed);
                unsafe { push(0, channel, &event) };
                assert_eq!(
                    OBSERVED.load(Ordering::Relaxed),
                    [0, 1, 2, 3, 4, -1, 5, 6, 7, 8][i]
                );
                assert_eq!(event.index, i as i32);
                assert_eq!(rail::active(), i == 5);
                unsafe { push(0, channel ^ 1, &event) };
                assert_eq!(OBSERVED.load(Ordering::Relaxed), i as i32);
                let other = Event {
                    param: param ^ 1,
                    ..event
                };
                unsafe { push(0, channel, &other) };
                assert_eq!(OBSERVED.load(Ordering::Relaxed), i as i32);
                assert_eq!(rail::active(), i == 5);
            }
        }
    }
    ORIGINAL_ACTION.store(0, Ordering::Release);
    ORIGINAL_PUSH.store(0, Ordering::Release);
    ORIGINAL_FOCUS.store(0, Ordering::Release);
}
