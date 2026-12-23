// The interpreter's allocator. Its values are small and short-lived, so a
// block up to LARGEST bytes is taken from, and given back to, a list of the
// free ones of its size, each thread's own; a larger one is the system's.
// Blocks are carved from chunks kept until the program ends. A block may be
// given back on another thread than took it: it joins that thread's list.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr::null_mut;

const STEP: usize = 16;
const LARGEST: usize = 256;
const SIZES: usize = LARGEST / STEP;
const CHUNK: usize = 64 * 1024;

struct Free {
    // The first free block of each size; each holds the next one's address.
    first: [*mut u8; SIZES],
    // What is left of the chunk being carved.
    at: *mut u8,
    left: usize,
}
thread_local! {
    // (Made without running code and dropping nothing, so it can be read at
    // any time in a thread's life.)
    static FREE: UnsafeCell<Free> = const { UnsafeCell::new(Free { first: [null_mut(); SIZES], at: null_mut(), left: 0 }) };
}

pub struct Allocator;

// The list a layout's blocks are kept in, for one small enough.
#[inline(always)]
fn list(layout: &Layout) -> Option<usize> {
    (layout.size() <= LARGEST && layout.size() > 0 && layout.align() <= STEP).then(|| (layout.size() - 1) / STEP)
}

#[cold]
unsafe fn carve(free: &mut Free, size: usize) -> *mut u8 {
    if free.left < size {
        let chunk = System.alloc(Layout::from_size_align_unchecked(CHUNK, STEP));
        if chunk.is_null() {
            return chunk;
        }
        free.at = chunk;
        free.left = CHUNK;
    }
    let block = free.at;
    free.at = block.add(size);
    free.left -= size;
    block
}

// SAFETY: a block is of its list's size, aligned to STEP, and in one place at
// a time: with its owner or in one thread's list. The cell is borrowed only
// within a call, which calls nothing that allocates from it.
unsafe impl GlobalAlloc for Allocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let Some(n) = list(&layout) else { return System.alloc(layout) };
        FREE.with(|free| {
            let free = &mut *free.get();
            let block = free.first[n];
            if block.is_null() {
                return carve(free, (n + 1) * STEP);
            }
            free.first[n] = *(block as *mut *mut u8);
            block
        })
    }
    #[inline]
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let Some(n) = list(&layout) else { return System.dealloc(block, layout) };
        FREE.with(|free| {
            let free = &mut *free.get();
            *(block as *mut *mut u8) = free.first[n];
            free.first[n] = block;
        })
    }
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new = Layout::from_size_align_unchecked(size, layout.align());
        match (list(&layout), list(&new)) {
            (None, None) => System.realloc(block, layout, size),
            (Some(a), Some(b)) if a == b => block,
            _ => {
                let to = self.alloc(new);
                if !to.is_null() {
                    std::ptr::copy_nonoverlapping(block, to, layout.size().min(size));
                    self.dealloc(block, layout);
                }
                to
            }
        }
    }
}
