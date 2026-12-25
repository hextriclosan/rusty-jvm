use crate::vm::error::Result;
use crate::vm::gc::finalization;

/// `java.lang.ref.Finalizer.isFinalizationEnabled()Z`
pub(crate) fn is_finalization_enabled() -> Result<bool> {
    Ok(finalization::enabled())
}

/// `java.lang.ref.Finalizer.reportComplete(Ljava/lang/Object;)V`
///
/// Tells the VM that the finalizer of `_finalizee` has run, which HotSpot counts for its flight
/// recorder. There is nothing here that counts it.
pub(crate) fn report_complete(_finalizee: i32) -> Result<()> {
    Ok(())
}
