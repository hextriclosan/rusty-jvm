use crate::vm::error::Result;

/// `sun.nio.ch.NativeThread.init()V`
pub(crate) fn init() -> Result<()> {
    Ok(()) // todo: implement me
}

/// `sun.nio.ch.NativeThread.supportPendingSignals0()Z`
///
/// Whether a signal that is sent to a thread before it waits in the system is still there
/// when it waits, as it is on a Unix but AIX. The VM signals no thread yet ([`current0`]), so
/// the answer changes nothing.
pub(crate) fn support_pending_signals0() -> Result<bool> {
    Ok(true)
}

/// `sun.nio.ch.NativeThread.current0()J`
pub(crate) fn current0() -> Result<i64> {
    Ok(0) // todo: implement this (by 0 we say that the platform can not signal native threads)
}
