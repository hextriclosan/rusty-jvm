//! The natives behind `java.lang.management` and `com.sun.management`: what a program can ask the
//! VM about itself. HotSpot has them in `libmanagement` and `libmanagement_ext`.

pub(crate) mod memory;
pub(crate) mod operating_system;
pub(crate) mod runtime;
