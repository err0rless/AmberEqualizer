//! Stands in for the shared memory on systems that have no Windows audio engine,
//! so that everything else can be tested there.

use std::convert::Infallible;
use std::ops::Deref;

use crate::protocol::Section;

pub fn now() -> u64 {
    0
}

pub struct Memory(Infallible);

impl Memory {
    pub fn create(_scope: &str) -> Result<Self, &'static str> {
        Err("only available on Windows")
    }

    pub fn wake(&self) {}
}

impl Deref for Memory {
    type Target = Section;

    fn deref(&self) -> &Section {
        match self.0 {}
    }
}
