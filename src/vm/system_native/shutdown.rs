use crate::vm::error::Result;

/// `java.lang.Shutdown.beforeHalt()V`
pub(crate) fn before_halt() -> Result<()> {
    // todo: implement me
    Ok(())
}

/// `java.lang.Shutdown.halt0(I)V`
pub(crate) fn halt0(status: i32) -> Result<()> {
    crate::vm::take_the_files_away();
    std::process::exit(status); // fixme: by doing this we skip destructors and other shutdown hooks, later it might be an issue
}
