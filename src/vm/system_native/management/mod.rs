//! The natives behind `java.lang.management` and `com.sun.management`: what a program can ask the
//! VM about itself. HotSpot has them in `libmanagement` and `libmanagement_ext`.

pub(crate) mod diagnostics;
pub(crate) mod memory;
pub(crate) mod operating_system;
pub(crate) mod options;
pub(crate) mod runtime;
pub(crate) mod threads;
