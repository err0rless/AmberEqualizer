//! Memory for vector code.

use std::ops::{Deref, DerefMut};

/// Numbers that start at a cache line: reading a vector that lies across two lines
/// takes twice as long.
#[derive(Default)]
pub(crate) struct Aligned<T> {
    /// A bit more than needed, the numbers start at `start`.
    all: Vec<T>,
    start: usize,
    len: usize,
}

impl<T: Copy + Default> Aligned<T> {
    const LINE: usize = 64;

    pub(crate) fn zeroed(len: usize) -> Self {
        let mut all = vec![T::default(); len + Self::LINE / size_of::<T>()];
        let start = all.as_mut_ptr().align_offset(Self::LINE);
        // The offset is only not known if the numbers cannot be aligned at all.
        let start = if start <= all.len() - len { start } else { 0 };
        Self { all, start, len }
    }

    pub(crate) fn new(x: &[T]) -> Self {
        let mut this = Self::zeroed(x.len());
        this.copy_from_slice(x);
        this
    }

    /// Changes the size. What the numbers are after that is not defined.
    pub(crate) fn resize(&mut self, len: usize) {
        if self.len != len {
            *self = Self::zeroed(len);
        }
    }
}

impl<T> Deref for Aligned<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.all[self.start..self.start + self.len]
    }
}

impl<T> DerefMut for Aligned<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.all[self.start..self.start + self.len]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_at_a_cache_line() {
        for len in [0, 1, 7, 500] {
            let x: Vec<u16> = (0..len).collect();
            let mut y = Aligned::new(&x);
            assert_eq!(*y, *x);
            assert_eq!(y.as_ptr() as usize % 64, 0);
            y.resize(40);
            assert_eq!((y.len(), y.as_ptr() as usize % 64), (40, 0));
        }
    }
}
