//! A lock-free triple buffer: the simulation thread writes the newest snapshot while the main thread reads the one
//! before, and neither waits (the plan's replacement for the worker's postMessage). The writer owns one slot, the
//! reader one, and the third is swapped between them through one atomic word holding its index and a "fresh" bit.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

const FRESH: u8 = 0b100;

struct Shared<T> {
    slots: [UnsafeCell<T>; 3],
    /// The middle slot's index, and FRESH when the writer has put a newer value there than the reader has taken.
    middle: AtomicU8,
}

// The slots are only touched by the side that owns their index at the time; the atomic swap hands them over.
unsafe impl<T: Send> Sync for Shared<T> {}

pub struct Writer<T> {
    shared: Arc<Shared<T>>,
    back: u8,
}

pub struct Reader<T> {
    shared: Arc<Shared<T>>,
    front: u8,
}

/// A triple buffer whose three slots start as `init`.
pub fn triple<T: Clone + Send>(init: T) -> (Writer<T>, Reader<T>) {
    let shared = Arc::new(Shared { slots: [UnsafeCell::new(init.clone()), UnsafeCell::new(init.clone()), UnsafeCell::new(init)], middle: AtomicU8::new(1) });
    (Writer { shared: shared.clone(), back: 0 }, Reader { shared, front: 2 })
}

impl<T: Send> Writer<T> {
    /// The slot to fill (it may hold an older value, to be reused in place).
    pub fn back(&mut self) -> &mut T {
        // SAFETY: `back` is owned by the writer alone until `publish` swaps it out.
        unsafe { &mut *self.shared.slots[self.back as usize].get() }
    }

    /// Hands the filled slot to the reader.
    pub fn publish(&mut self) {
        let old = self.shared.middle.swap(self.back | FRESH, Ordering::AcqRel);
        self.back = old & !FRESH;
    }
}

impl<T: Send> Reader<T> {
    /// The newest value published; `true` with it when it is new since the last read.
    pub fn read(&mut self) -> (&T, bool) {
        let fresh = self.shared.middle.load(Ordering::Acquire) & FRESH != 0;
        if fresh {
            let old = self.shared.middle.swap(self.front, Ordering::AcqRel);
            self.front = old & !FRESH;
        }
        // SAFETY: `front` is owned by the reader alone.
        (unsafe { &*self.shared.slots[self.front as usize].get() }, fresh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reader_sees_the_newest_and_never_waits() {
        let (mut w, mut r) = triple(0u64);
        assert_eq!(*r.read().0, 0);
        *w.back() = 1;
        w.publish();
        *w.back() = 2;
        w.publish();
        assert_eq!(r.read(), (&2, true));
        assert_eq!(r.read(), (&2, false));
        let t = std::thread::spawn(move || {
            for i in 3..10_000u64 {
                *w.back() = i;
                w.publish();
            }
        });
        let mut last = 0;
        while last < 9_999 {
            let v = *r.read().0;
            assert!(v >= last);
            last = v;
        }
        t.join().unwrap();
    }
}
