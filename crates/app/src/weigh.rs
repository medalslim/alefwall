//! For tests only: how much memory a thread holds, to the byte, and the most it ever held.
//! Windows' own numbers also have the room between the blocks, which is never twice the same.

use std::{alloc::{GlobalAlloc, Layout, System}, cell::Cell};

thread_local! {
    static HELD: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
}

struct Weigh;

#[global_allocator]
static ALL: Weigh = Weigh;

fn note(bytes: isize) {
    // A thread that is ending has no place to note it any more.
    let _ = HELD.try_with(|held| {
        let now = held.get().0 + bytes;
        held.set((now, held.get().1.max(now)));
    });
}

// SAFETY: everything is handed on to Windows' own memory, unchanged.
unsafe impl GlobalAlloc for Weigh {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        note(-(layout.size() as isize));
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        note(size as isize - layout.size() as isize);
        unsafe { System.realloc(at, layout, size) }
    }
}

/// Bytes that this thread holds now. Less than nothing if it gave back what others took.
pub fn held() -> isize {
    HELD.get().0
}

/// What the work leaves behind, the most it held on the way, and its result.
pub fn weigh<T>(work: impl FnOnce() -> T) -> (isize, isize, T) {
    let before = held();
    HELD.set((before, before));
    let result = work();
    let (now, most) = HELD.get();
    (now - before, most - before, result)
}
