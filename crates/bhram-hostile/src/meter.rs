//! Counts what this thread has allocated. A test binary installs it with
//! `#[global_allocator] static METER: bhram_hostile::Meter = bhram_hostile::Meter;`
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

pub struct Meter;

thread_local! {
    static NOW: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
    static SEEN: Cell<bool> = const { Cell::new(false) };
}

fn count(change: isize) {
    // A thread that is ending has no counters any more.
    let _ = NOW.try_with(|now| {
        let n = now.get().saturating_add(change);
        now.set(n);
        let _ = PEAK.try_with(|p| p.set(p.get().max(n)));
        let _ = SEEN.try_with(|s| s.set(true));
    });
}
fn size(n: usize) -> isize {
    isize::try_from(n).unwrap_or(isize::MAX)
}

// SAFETY: every call goes to the system allocator unchanged; the counters
// are plain cells that never allocate.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(size(l.size()));
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        count(size(l.size()));
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        count(-size(l.size()));
        System.dealloc(p, l);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        // Both blocks exist while the bytes move.
        count(size(new));
        count(-size(l.size()));
        System.realloc(p, l, new)
    }
}

/// Bytes that were held at once by this thread during `f`, beyond those
/// it already had. `None` when no [`Meter`] is installed.
pub fn peak<T>(f: impl FnOnce() -> T) -> (T, Option<usize>) {
    let before = NOW.with(Cell::get);
    PEAK.with(|p| p.set(before));
    let out = f();
    let used = PEAK.with(Cell::get).saturating_sub(before);
    let seen = SEEN.with(Cell::get);
    (out, seen.then(|| usize::try_from(used).unwrap_or(0)))
}
