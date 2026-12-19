//! Pre-title bindings for the one supported local game build. All entry
//! signatures below cover whole position-independent prologue instructions.
//! Validate everything before making a single change to the mapped title.
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::System::{
    Diagnostics::Debug::FlushInstructionCache, Memory::*, Threading::GetCurrentProcess,
};
struct Patch {
    at: usize,
    old: Vec<u8>,
    new: Vec<u8>,
}
#[derive(Default)]
struct Plan {
    patches: Vec<Patch>,
    page: usize,
    used: usize,
}
thread_local! { static PLAN:RefCell<Plan>=RefCell::new(Plan::default()); }
fn check(at: usize, old: &[u8]) -> Result<(), String> {
    if unsafe { std::slice::from_raw_parts(at as *const u8, old.len()) } != old {
        return Err(format!("unexpected code at {at:#x}"));
    }
    Ok(())
}
fn reserve(at: usize, buf: &[u8]) -> Result<usize, String> {
    PLAN.with_borrow_mut(|plan| {
        if plan.page == 0 {
            // The game is already mapped. Reserve a single page outside it
            // within rel32 reach. It becomes read/execute only at commit.
            for i in 1..=0x7000usize {
                let Some(addr) = (at & !0xffff).checked_sub(i * 65536) else {
                    break;
                };
                let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
                if unsafe {
                    VirtualQuery(
                        addr as *const _,
                        &mut mbi,
                        size_of::<MEMORY_BASIC_INFORMATION>(),
                    )
                } == 0
                    || mbi.State != MEM_FREE
                {
                    continue;
                }
                let p = unsafe {
                    VirtualAlloc(
                        addr as *const _,
                        4096,
                        MEM_RESERVE | MEM_COMMIT,
                        PAGE_READWRITE,
                    )
                };
                if !p.is_null() {
                    plan.page = p as usize;
                    break;
                }
            }
        }
        let p = plan.page + plan.used;
        if plan.page == 0 || plan.used + buf.len() > 4096 || p.abs_diff(at) > 0x7fff_ff00 {
            return Err("no nearby title relay space".into());
        }
        unsafe { std::ptr::copy_nonoverlapping(buf.as_ptr(), p as *mut u8, buf.len()) };
        plan.used += (buf.len() + 15) & !15;
        Ok(p)
    })
}
fn jump(dest: usize) -> Vec<u8> {
    let mut op = vec![0xff, 0x25, 0, 0, 0, 0];
    op.extend_from_slice(&dest.to_le_bytes());
    op
}
fn schedule(at: usize, old: &[u8], new: Vec<u8>) -> Result<(), String> {
    check(at, old)?;
    PLAN.with_borrow_mut(|p| {
        p.patches.push(Patch {
            at,
            old: old.to_vec(),
            new,
        })
    });
    Ok(())
}
fn redirect(at: usize, old: &[u8], hook: usize, code: u8) -> Result<(), String> {
    let relay = reserve(at, &jump(hook))?;
    let diff =
        i32::try_from(relay as isize - (at + 5) as isize).map_err(|_| "relay out of range")?;
    let mut new = vec![0x90; old.len()];
    new[0] = code;
    new[1..5].copy_from_slice(&diff.to_le_bytes());
    schedule(at, old, new)
}
pub(crate) fn call_site(at: usize, old: &[u8; 5], hook: usize) -> Result<(), String> {
    if old[0] != 0xe8 {
        return Err("unexpected title call".into());
    }
    redirect(at, old, hook, 0xe8)
}
// Only the property publisher's "call [r8+280h]". The replacement calls
// the original virtual method before converting its return value. The
// return address lands on the two padding NOPs before the comparison.
pub(crate) fn linear_index_call(at: usize, hook: usize) -> Result<(), String> {
    redirect(at, &[0x41, 0xff, 0x90, 0x80, 0x02, 0, 0], hook, 0xe8)
}
pub(crate) fn detour(
    at: usize,
    old: &[u8],
    hook: usize,
    original: &AtomicUsize,
) -> Result<(), String> {
    if old.len() < 5 {
        return Err("truncated prologue".into());
    }
    check(at, old)?;
    let mut prologue = old.to_vec();
    prologue.extend(jump(at + old.len()));
    original.store(reserve(at, &prologue)?, Ordering::Release);
    redirect(at, old, hook, 0xe9)
}
pub(crate) fn slot(at: usize, expected: usize, hook: usize) -> Result<(), String> {
    schedule(at, &expected.to_le_bytes(), hook.to_le_bytes().to_vec())
}
fn write(at: usize, buf: &[u8]) -> bool {
    let mut prev = 0;
    unsafe {
        if VirtualProtect(at as *const _, buf.len(), PAGE_READWRITE, &mut prev) == 0 {
            return false;
        }
        std::ptr::copy_nonoverlapping(buf.as_ptr(), at as *mut u8, buf.len());
        let mut ignored = 0;
        VirtualProtect(at as *const _, buf.len(), prev, &mut ignored);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, buf.len());
    }
    true
}
pub(crate) fn commit() -> Result<(), String> {
    let plan = PLAN.take();
    for p in &plan.patches {
        check(p.at, &p.old)?
    }
    let mut prev = 0;
    unsafe {
        if VirtualProtect(plan.page as *const _, 4096, PAGE_EXECUTE_READ, &mut prev) == 0 {
            return Err("title relay protection".into());
        }
        FlushInstructionCache(GetCurrentProcess(), plan.page as *const _, plan.used);
    }
    for (i, p) in plan.patches.iter().enumerate() {
        if !write(p.at, &p.new) {
            for q in plan.patches[..i].iter().rev() {
                write(q.at, &q.old);
            }
            return Err("unwritable title binding".into());
        }
    }
    Ok(())
}
