"""Replay the same direct toolbar events against both local source snapshots.
Only the fake receiving script and test fixture are appended to temporary copies.
This does not launch Kitty or read any running process.
"""
from pathlib import Path
import hashlib
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
BUILDS = [
    ('063659', 'cca6e464ad121cdb5821db8c4ccb9bfd430b9f572d230a3af470056604071897'),
    ('065339', '3d077ec907f51987d883257e3321e31c659784569084600529676dfdf60c22be'),
]

DISPATCH = r'''
#[cfg(test)]
pub(crate) fn direct_slot(slot: i32, kind: u32) -> i32 {
    use std::sync::atomic::AtomicI32;
    static RECEIVED: AtomicI32 = AtomicI32::new(-1);
    unsafe extern "system" fn receive(_: usize, _: u32, event: *const Event) -> u32 {
        RECEIVED.store(unsafe { (*event).index }, Ordering::Relaxed);
        2
    }
    let previous = ORIGINAL_PUSH.swap(receive as *const () as usize, Ordering::AcqRel);
    let e = Event { kind, index: slot, param: 0x2992cae8, tail: [MaybeUninit::uninit(); 12] };
    RECEIVED.store(-1, Ordering::Relaxed);
    unsafe { push(0, 0x7ee5dfb9, &e) };
    ORIGINAL_PUSH.store(previous, Ordering::Release);
    assert_eq!(e.index, slot);
    RECEIVED.load(Ordering::Relaxed)
}
'''

FIXTURE = r'''
#[test]
fn direct_toolbar_comparison() {
    configure(crate::page, |_,_| {});
    let original = [11,12,13,14,15,16,17,18,19];
    let extended = [11,12,13,14,15,22,16,17,18,19];
    for kind in [events::FOCUSED, events::SELECTED] {
        for reverse in [false, true] {
            exit();
            assert_eq!(events::direct_slot(5,kind), 5);
            session().toolbar = Toolbar::extended(original, extended).unwrap();
            let mut observed = [-99; 10];
            for i in 0..10 {
                let slot = if reverse {9 - i} else {i};
                observed[slot] = events::direct_slot(slot as i32,kind);
                if active() {
                    assert_eq!(slot, 5);
                    let s = session();
                    assert_eq!(s.menu.current.0, "Collectors Map");
                    assert_eq!(s.menu.current.1.len(), 6);
                    assert_eq!(s.menu.current.1[0].label, "Collectible Cards");
                }
                assert_eq!(active(), observed[slot] == -1);
            }
            println!("ROUTING kind={kind:#x} reverse={reverse} {observed:?}");
        }
    }
    exit();
}
'''

def replay(stamp, digest):
    archive = ROOT.parents[1] / f'Collectors-Map-source-20261218-{stamp}.zip'
    if hashlib.sha256(archive.read_bytes()).hexdigest() != digest:
        raise ValueError(f'Unexpected source snapshot {archive}')
    with tempfile.TemporaryDirectory(dir=ROOT/'target') as temp:
        dest = Path(temp)
        with zipfile.ZipFile(archive) as source:
            for name in source.namelist():
                if name.startswith('src/') or name in ('Cargo.toml', 'Cargo.lock', 'data/rail.tsv'):
                    source.extract(name, dest)
        for file, fixture in [('rail_events.rs', DISPATCH), ('rail.rs', FIXTURE)]:
            with (dest/'src'/file).open('a', encoding='utf8') as f:
                f.write(fixture)
        proc = subprocess.run(['cargo', 'test', '--offline', '--locked', '--lib',
            '--jobs', '1', 'direct_toolbar_comparison', '--', '--nocapture',
            '--test-threads=1'], cwd=dest, text=True, stdout=subprocess.PIPE, check=True)
        lines = [line.split('ROUTING ')[1] for line in proc.stdout.splitlines() if 'ROUTING ' in line]
        if len(lines) != 4:
            raise RuntimeError(proc.stdout)
        for line in lines:
            print(stamp, line)
        return lines

if __name__ == '__main__':
    old, new = [replay(*build) for build in BUILDS]
    assert all(s.endswith('[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]') for s in old)
    assert all(s.endswith('[0, 1, 2, 3, 4, -1, 5, 6, 7, 8]') for s in new)
