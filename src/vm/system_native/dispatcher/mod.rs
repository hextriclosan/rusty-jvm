mod args;
mod builtin_call;
mod builtin_natives;
mod cif_cache;
pub(crate) mod invoke;
pub(crate) mod native_call;
pub(crate) mod polymorphic;
mod utils;

pub(crate) use builtin_natives::{is_intrinsic, validate_builtin_natives};
