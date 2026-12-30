//! The environment of the process, for `System.getenv`. The JDK reads it once, when
//! `java.lang.ProcessEnvironment` is initialized, and keeps it: a Unix gives the names and
//! the values as bytes, and Windows gives them as one string.

use crate::vm::error::Result;
use std::ffi::OsString;

/// `java/lang/ProcessEnvironment:environ:()[[B`
///
/// The name of each variable and then its value, as the bytes the system has them in, in
/// the order of the system.
#[cfg(unix)]
pub(crate) fn environ() -> Result<i32> {
    use crate::vm::heap::heap::HEAP;

    let names_and_values: Vec<i32> = names_and_values(std::env::vars_os())
        .iter()
        .map(|bytes| HEAP.create_byte_array(bytes))
        .collect();
    Ok(HEAP.create_array_with_values("[[B", &names_and_values))
}

/// The name of each of `variables` and then its value, as bytes.
#[cfg(unix)]
fn names_and_values(variables: impl Iterator<Item = (OsString, OsString)>) -> Vec<Vec<u8>> {
    use std::os::unix::ffi::OsStringExt;

    variables
        .flat_map(|(name, value)| [name.into_vec(), value.into_vec()])
        .collect()
}

/// `java/lang/ProcessImpl:init:()V`
///
/// The native of the JDK keeps here where the fields are that it reads when it starts a
/// process. This VM has nothing to keep. The class is initialized for what else it has: the
/// character set of the names of the system, which `System.getenv` asks it for.
#[cfg(unix)]
pub(crate) fn init_process_impl() -> Result<()> {
    Ok(())
}

/// `java/lang/ProcessEnvironment:environmentBlock:()Ljava/lang/String;`
///
/// Every variable as `name=value`, each ended by a character of zero, as the JDK takes the
/// block apart.
#[cfg(windows)]
pub(crate) fn environment_block() -> Result<i32> {
    use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;

    StringPoolHelper::create_string(&block_of(std::env::vars_os()))
}

/// `variables` as one string: each as `name=value`, ended by a character of zero.
#[cfg(any(windows, test))]
fn block_of(variables: impl Iterator<Item = (OsString, OsString)>) -> String {
    variables
        .map(|(name, value)| format!("{}={}\0", name.to_string_lossy(), value.to_string_lossy()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variables() -> impl Iterator<Item = (OsString, OsString)> {
        [
            ("HOME", "/home/duke"),
            ("EMPTY", ""),
            ("WITH_EQUALS", "a=b=c"),
        ]
        .into_iter()
        .map(|(name, value)| (OsString::from(name), OsString::from(value)))
    }

    #[cfg(unix)]
    #[test]
    fn should_give_each_name_and_then_its_value_as_bytes() {
        let expected: Vec<Vec<u8>> = ["HOME", "/home/duke", "EMPTY", "", "WITH_EQUALS", "a=b=c"]
            .iter()
            .map(|text| text.as_bytes().to_vec())
            .collect();
        assert_eq!(names_and_values(variables()), expected);
        assert!(names_and_values(std::iter::empty()).is_empty());
    }

    #[test]
    fn should_give_the_variables_as_one_block_for_windows() {
        assert_eq!(
            block_of(variables()),
            "HOME=/home/duke\0EMPTY=\0WITH_EQUALS=a=b=c\0"
        );
        assert_eq!(block_of(std::iter::empty()), "");
    }
}
