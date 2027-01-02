use crate::vm::commons::tables::DashMap;
use crate::vm::contention::{self, Contention};
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::i64_to_vec;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::os_thread::OsThread;
use crate::vm::safepoint;
use parking_lot::{Condvar, Mutex};
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, OnceLock};
use std::thread::{JoinHandle, ThreadId};
use std::time::{Duration, Instant};
use tracing::{debug, error};

/// `Thread.State` encodings written to `Thread$FieldHolder.threadStatus`, using the JVMTI bit
/// layout that `jdk.internal.misc.VM.toThreadState` decodes (`getState()` reads it). `ALIVE` (1) is
/// set for every live state so `isAlive`-style checks see it; `NEW` is the field's default of 0.
pub(crate) mod thread_status {
    pub(crate) const NEW: i32 = 0x00; // no bits set (the field's default)
    pub(crate) const RUNNABLE: i32 = 0x05; // ALIVE | RUNNABLE(4)
    pub(crate) const BLOCKED: i32 = 0x401; // ALIVE | BLOCKED_ON_MONITOR_ENTER(1024)
    pub(crate) const WAITING: i32 = 0x11; // ALIVE | WAITING_INDEFINITELY(16)
    pub(crate) const TIMED_WAITING: i32 = 0x21; // ALIVE | WAITING_WITH_TIMEOUT(32)
    pub(crate) const TERMINATED: i32 = 0x02; // TERMINATED(2)
}

/// Monotonic source of non-zero `Thread.eetop` tokens.
///
/// `Thread.isAlive()` is defined as `eetop != 0`, so every started thread is stamped with a unique
/// non-zero value on start and cleared back to `0` on termination. The concrete value is otherwise
/// opaque (HotSpot stores the native thread pointer here); we only need it to be non-zero and
/// distinct per thread.
static NEXT_EETOP: AtomicI64 = AtomicI64::new(1);

/// Join handles of live **non-daemon** platform threads.
///
/// Per the JVM spec the VM keeps running until the last non-daemon thread dies, so the main thread
/// awaits all of these (via [`join_all_non_daemon`]) before running shutdown hooks. Daemon threads
/// are intentionally *not* tracked: they are abandoned at process exit, matching Java semantics.
static NON_DAEMON_THREADS: LazyLock<Mutex<Vec<JoinHandle<()>>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

/// What a thread parks and sleeps by: its permit for `LockSupport`, and what wakes it early.
///
/// ```text
///                      unpark            interrupt
///                        │                │      │
///                        ▼                ▼      ▼
///                   ┌──────────┐      ┌──────────────┐
///                   │  permit  │      │    woken     │
///                   └──────────┘      └──────────────┘
///                        ▲                    ▲
///              park takes it,         sleep takes it,
///           or waits until it is     or waits until it is
/// ```
///
/// **The permit is the thread's own.** `unpark` grants it, and the next `park` takes it and
/// returns at once, however long after and whatever the thread did in between. It is not the
/// token `std::thread::park` goes by: that one belongs to whatever code of the standard library
/// or of a crate parks the thread, a lazily made value that waits for another thread to make it
/// among them, and such code takes a token it finds as its own. A permit kept there would be
/// gone by the time the thread parks, and the thread would not wake.
///
/// **A sleep leaves the permit alone.** It waits by a mark of its own, which only an interrupt
/// sets. An interrupt wakes a thread from either, and grants the permit as an unpark does.
#[derive(Debug, Default)]
pub(crate) struct Parker {
    waking: Mutex<Waking>,
    changed: Condvar,
    /// How often the thread was blocked and waited.
    contention: Mutex<Contention>,
    /// The thread of the system it is on, once it is up.
    os_thread: OnceLock<OsThread>,
}

/// What a [`Parker`] has for its thread to find.
#[derive(Debug, Default)]
struct Waking {
    /// The permit of `LockSupport`: granted, and not taken yet.
    permit: bool,
    /// Whether the thread was interrupted since its sleep last looked.
    woken: bool,
}

impl Parker {
    /// `LockSupport.park`: takes the permit if it is granted, and waits for it otherwise, for
    /// `timeout` at most. Returns with the permit taken, whether it was granted or not: the
    /// wait may end for no reason, as that of `park` may. The thread has the state of one that
    /// waits only if it does.
    pub(crate) fn park(&self, timeout: Option<Duration>) {
        let mut waking = self.waking.lock();
        if !waking.permit {
            set_current_thread_status(match timeout {
                Some(_) => thread_status::TIMED_WAITING,
                None => thread_status::WAITING,
            });
            self.wait(&mut waking, timeout);
            set_current_thread_status(thread_status::RUNNABLE);
        }
        waking.permit = false;
    }

    /// `LockSupport.unpark`: grants the permit, and wakes the thread if it waits for it. A
    /// permit that is granted already stays the one it is.
    pub(crate) fn unpark(&self) {
        self.waking.lock().permit = true;
        self.changed.notify_all();
    }

    /// A stretch of `Thread.sleep`: waits for `timeout`, or until the thread is interrupted. It
    /// may return early for no reason, so whoever sleeps looks at the clock again.
    pub(crate) fn sleep(&self, timeout: Duration) {
        let mut waking = self.waking.lock();
        if !waking.woken {
            self.wait(&mut waking, Some(timeout));
        }
        waking.woken = false;
    }

    /// `Thread.interrupt`: wakes the thread from a sleep, and from a `park` as an unpark does.
    pub(crate) fn interrupt(&self) {
        let mut waking = self.waking.lock();
        waking.permit = true;
        waking.woken = true;
        drop(waking);
        self.changed.notify_all();
    }

    /// Waits until something changes, for `timeout` at most, with the thread safe meanwhile:
    /// the world may stop under a thread that is parked or asleep.
    fn wait(&self, waking: &mut parking_lot::MutexGuard<'_, Waking>, timeout: Option<Duration>) {
        match timeout {
            Some(timeout) => {
                safepoint::wait_for(&self.changed, waking, timeout);
            }
            None => safepoint::wait(&self.changed, waking),
        }
    }
}

/// The [`Parker`] of each live thread, by its `java.lang.Thread`. A thread has one from before it
/// starts until it ends: whoever starts it makes it, so that an unpark finds it however early.
static PARKERS: LazyLock<DashMap<i32, Arc<Parker>>> = LazyLock::new(DashMap::default);

/// Returns the next non-zero `eetop` token for a starting thread.
pub(crate) fn next_eetop() -> i64 {
    NEXT_EETOP.fetch_add(1, Ordering::Relaxed)
}

/// Writes `Thread.eetop` (a `long`), whose non-zero-ness is what `Thread.isAlive()` reports.
pub(crate) fn set_eetop(this: i32, value: i64) -> crate::vm::error::Result<()> {
    HEAP.set_object_field_value(this, "java/lang/Thread", "eetop", i64_to_vec(value))
}

static HOLDER_OF_A_THREAD: KnownField = KnownField::new("java/lang/Thread", "holder");
static STATUS_OF_A_HOLDER: KnownField =
    KnownField::new("java/lang/Thread$FieldHolder", "threadStatus");

/// Writes `status` (a [`thread_status`] value) into `thread_ref`'s `Thread$FieldHolder.threadStatus`,
/// which is what `Thread.getState()` reports. Best-effort: any failure to reach the field is ignored
/// (thread state is observational and must never break the operation that updates it).
pub(crate) fn set_thread_status(thread_ref: i32, status: i32) {
    match HOLDER_OF_A_THREAD.reference(thread_ref) {
        // A live thread always has its FieldHolder; only write when it's actually present.
        Ok(holder_ref) if holder_ref != 0 => {
            let _ = STATUS_OF_A_HOLDER.set_int(holder_ref, status);
        }
        _ => {
            debug!("set_thread_status: thread {thread_ref} has no holder; skipping status update")
        }
    }
}

/// [`set_thread_status`] for the calling thread (e.g. entering `wait`/`sleep`/`blocked`).
pub(crate) fn set_current_thread_status(status: i32) {
    if let Some(thread_ref) = JavaThread::current_thread() {
        set_thread_status(thread_ref, status);
        if let Some(parker) = parker_of(thread_ref) {
            let mut contention = parker.contention.lock();
            contention.enter(status, Instant::now(), contention::is_timed());
        }
    }
}

/// The status of the thread `thread_ref` is the `java.lang.Thread` of.
pub(crate) fn status_of(thread_ref: i32) -> crate::vm::error::Result<i32> {
    match HOLDER_OF_A_THREAD.reference(thread_ref)? {
        0 => Ok(thread_status::NEW),
        holder_ref => STATUS_OF_A_HOLDER.int(holder_ref),
    }
}

static DAEMON_OF_A_HOLDER: KnownField = KnownField::new("java/lang/Thread$FieldHolder", "daemon");

/// Whether the thread `thread_ref` is the `java.lang.Thread` of is a daemon.
pub(crate) fn is_daemon(thread_ref: i32) -> crate::vm::error::Result<bool> {
    match HOLDER_OF_A_THREAD.reference(thread_ref)? {
        0 => Ok(false),
        holder_ref => Ok(DAEMON_OF_A_HOLDER.int(holder_ref)? != 0),
    }
}

/// Makes the thread `thread_ref` is the `java.lang.Thread` of a daemon, though it is up already.
#[cfg(unix)]
pub(crate) fn make_daemon(thread_ref: i32) -> crate::vm::error::Result<()> {
    DAEMON_OF_A_HOLDER.set_int(HOLDER_OF_A_THREAD.reference(thread_ref)?, 1)
}

/// Gives the thread `thread_ref` is the `java.lang.Thread` of its [`Parker`]. The thread that
/// starts another does this *before* it spawns it, so that no `unpark` comes too early to be
/// kept, not even one from the Java the new thread runs first.
pub(crate) fn register_parker(thread_ref: i32) {
    PARKERS.insert(thread_ref, Arc::default());
    STARTED.fetch_add(1, Ordering::Relaxed);
    MOST_AT_A_TIME.fetch_max(PARKERS.len(), Ordering::Relaxed);
}

/// How many threads there have been, those that ended with them.
static STARTED: AtomicU64 = AtomicU64::new(0);

/// The most threads that there were at a time, since the start or since [`reset_peak_count`].
static MOST_AT_A_TIME: AtomicUsize = AtomicUsize::new(0);

/// The `java.lang.Thread` of each thread of the VM by the identity that a monitor knows its owner
/// by.
static BY_IDENTITY: LazyLock<DashMap<ThreadId, i32>> = LazyLock::new(DashMap::default);

/// What the calling thread, which has its [`Parker`], tells of itself when it is up: what others
/// find it by.
pub(crate) fn introduce_current_thread(thread_ref: i32) {
    BY_IDENTITY.insert(std::thread::current().id(), thread_ref);
    if let Some(parker) = parker_of(thread_ref) {
        let _ = parker.os_thread.set(OsThread::current());
    }
}

/// The `java.lang.Thread` of the thread that `identity` is of, if it is alive.
pub(crate) fn thread_of(identity: ThreadId) -> Option<i32> {
    BY_IDENTITY.get(&identity).map(|thread_ref| *thread_ref)
}

/// The `java.lang.Thread` of each live thread, in no order. Nothing holds one but its thread:
/// whoever goes on with them roots them before the world can stop.
pub(crate) fn live_threads() -> Vec<i32> {
    PARKERS.iter().map(|parker| *parker.key()).collect()
}

/// How many threads are alive.
pub(crate) fn live_count() -> usize {
    PARKERS.len()
}

/// How many threads there have been.
pub(crate) fn started_count() -> u64 {
    STARTED.load(Ordering::Relaxed)
}

/// The most threads that were alive at a time.
pub(crate) fn peak_count() -> usize {
    MOST_AT_A_TIME.load(Ordering::Relaxed)
}

/// Starts to look for the [`peak_count`] anew, from the threads that are alive now.
pub(crate) fn reset_peak_count() {
    MOST_AT_A_TIME.store(PARKERS.len(), Ordering::Relaxed);
}

/// How often the thread was blocked and waited, `None` if it is not alive.
pub(crate) fn contention_of(thread_ref: i32) -> Option<Contention> {
    let parker = parker_of(thread_ref)?;
    let contention = *parker.contention.lock();
    Some(contention.up_to(Instant::now()))
}

/// Forgets for how long the thread was blocked and waited.
pub(crate) fn reset_contention_times(thread_ref: i32) {
    if let Some(parker) = parker_of(thread_ref) {
        parker.contention.lock().reset_times();
    }
}

/// The thread of the system that the thread is on, `None` if it is not up.
pub(crate) fn os_thread_of(thread_ref: i32) -> Option<OsThread> {
    parker_of(thread_ref)?.os_thread.get().copied()
}

/// Drops the parker of a terminated thread, or of one that never started.
pub(crate) fn unregister_parker(thread_ref: i32) {
    PARKERS.remove(&thread_ref);
    BY_IDENTITY.retain(|_, of_a_thread| *of_a_thread != thread_ref);
}

/// The parker of the thread `thread_ref` is the `java.lang.Thread` of, if it has one. The map is
/// let go of before the parker is used: a thread waits by it for as long as it likes.
fn parker_of(thread_ref: i32) -> Option<Arc<Parker>> {
    PARKERS.get(&thread_ref).map(|parker| Arc::clone(&parker))
}

/// The parker of the current thread. A thread that runs Java has one; any other parks by none,
/// and its `park` returns at once, which a `park` may.
fn current_parker() -> Option<Arc<Parker>> {
    parker_of(JavaThread::current_thread()?)
}

/// `LockSupport.park` for the current thread, for `timeout` at most ([`Parker::park`]).
pub(crate) fn park(timeout: Option<Duration>) {
    if let Some(parker) = current_parker() {
        parker.park(timeout);
    }
}

/// A stretch of `Thread.sleep` for the current thread ([`Parker::sleep`]).
pub(crate) fn sleep(timeout: Duration) {
    match current_parker() {
        Some(parker) => parker.sleep(timeout),
        None => safepoint::blocking(|| std::thread::sleep(timeout)),
    }
}

/// Grants a parking permit to the thread identified by `thread_ref` (waking it if parked), or does
/// nothing if that thread is not currently registered. Backs `Unsafe.unpark` / `LockSupport.unpark`.
pub(crate) fn unpark(thread_ref: i32) {
    if let Some(parker) = parker_of(thread_ref) {
        parker.unpark();
    }
}

/// Wakes the thread identified by `thread_ref` from a sleep or a `park`, for `Thread.interrupt`
/// ([`Parker::interrupt`]).
pub(crate) fn interrupt(thread_ref: i32) {
    if let Some(parker) = parker_of(thread_ref) {
        parker.interrupt();
    }
}

/// Records a non-daemon thread's join handle so the VM waits for it before exiting.
pub(crate) fn register_non_daemon(handle: JoinHandle<()>) {
    NON_DAEMON_THREADS.lock().push(handle);
}

/// Blocks until every non-daemon thread has terminated.
///
/// Called once by the thread that shuts the VM down, after `main` ended. Loops until the registry
/// drains, so that threads spawned *by* other non-daemon threads while we are joining are awaited
/// too. A thread that terminated by panicking is logged and otherwise ignored (a panic is already
/// contained by the OS thread boundary and cannot poison shared state — locks here are
/// `parking_lot`).
pub(crate) fn join_all_non_daemon() {
    loop {
        let handles: Vec<JoinHandle<()>> = std::mem::take(&mut *NON_DAEMON_THREADS.lock());
        if handles.is_empty() {
            break;
        }
        for handle in handles {
            // the threads waited for are still running Java, and may stop the world meanwhile
            if let Err(panic) = safepoint::blocking(|| handle.join()) {
                error!("a non-daemon thread terminated by panicking: {panic:?}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    /// Longer than any wait here that is to end by itself would be left to take.
    const LONG: Duration = Duration::from_secs(60);
    /// A wait that is to run out.
    const SHORT: Duration = Duration::from_millis(50);

    #[test]
    fn should_not_block_a_park_that_was_unparked_before() {
        let parker = Parker::default();
        parker.unpark();

        let started = Instant::now();
        parker.park(Some(LONG));

        assert!(started.elapsed() < LONG / 2);
    }

    #[test]
    fn should_grant_one_permit_however_often_it_is_unparked() {
        let parker = Parker::default();
        parker.unpark();
        parker.unpark();
        parker.park(Some(LONG));

        // the one permit is taken, and the next park waits its time
        let started = Instant::now();
        parker.park(Some(SHORT));
        assert!(started.elapsed() >= SHORT);
    }

    #[test]
    fn should_park_until_another_thread_unparks() {
        let parker = Parker::default();
        let parked = AtomicBool::new(true);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                parker.park(None);
                parked.store(false, Ordering::SeqCst);
            });
            std::thread::sleep(SHORT);
            assert!(parked.load(Ordering::SeqCst));
            parker.unpark();
        });
        assert!(!parked.load(Ordering::SeqCst));
    }

    #[test]
    fn should_keep_the_permit_from_whoever_else_parks_the_thread() {
        let parker = Parker::default();
        parker.unpark();

        // Code of the standard library or of a crate that waits for another thread parks the
        // thread by its token, and takes a token it finds for its own: a lazily made value does,
        // while another thread makes it.
        std::thread::current().unpark();
        std::thread::park();
        std::thread::park_timeout(Duration::from_millis(1));

        // the permit is none of that, and is still there
        let started = Instant::now();
        parker.park(Some(LONG));
        assert!(started.elapsed() < LONG / 2);
    }

    #[test]
    fn should_keep_the_permit_through_a_sleep() {
        let parker = Parker::default();
        parker.unpark();

        let started = Instant::now();
        parker.sleep(SHORT);
        assert!(
            started.elapsed() >= SHORT,
            "an unpark is not what ends a sleep"
        );

        let started = Instant::now();
        parker.park(Some(LONG));
        assert!(started.elapsed() < LONG / 2);
    }

    #[test]
    fn should_sleep_its_time_out_when_nothing_interrupts() {
        let parker = Parker::default();
        let started = Instant::now();
        parker.sleep(SHORT);
        assert!(started.elapsed() >= SHORT);
    }

    #[test]
    fn should_end_a_sleep_and_a_park_by_an_interrupt() {
        let parker = Parker::default();

        // one that came before the sleep began
        parker.interrupt();
        let started = Instant::now();
        parker.sleep(LONG);
        assert!(started.elapsed() < LONG / 2);
        // and it granted the permit, as an unpark would have
        parker.park(Some(LONG));
        assert!(started.elapsed() < LONG / 2);

        // one that comes while the thread sleeps, and while it is parked
        std::thread::scope(|scope| {
            let sleeper = scope.spawn(|| {
                let started = Instant::now();
                parker.sleep(LONG);
                parker.park(Some(LONG));
                started.elapsed()
            });
            std::thread::sleep(SHORT);
            parker.interrupt();
            assert!(sleeper.join().unwrap() < LONG / 2);
        });
    }

    #[test]
    fn should_park_no_thread_that_runs_no_java() {
        // a thread the VM knows nothing of has nothing to park by, and is not kept
        let started = Instant::now();
        park(Some(LONG));
        park(None);
        assert!(started.elapsed() < LONG / 2);

        sleep(SHORT);
        assert!(started.elapsed() >= SHORT);
    }

    #[test]
    fn should_unpark_a_thread_by_the_parker_it_was_given() {
        // references no test of the heap would make
        let (thread, unknown) = (i32::MAX - 11, i32::MAX - 12);
        register_parker(thread);
        let parker = parker_of(thread).unwrap();

        unpark(thread);
        let started = Instant::now();
        parker.park(Some(LONG));
        assert!(started.elapsed() < LONG / 2);

        interrupt(thread);
        parker.sleep(LONG);
        assert!(started.elapsed() < LONG / 2);

        // a thread that has none is not unparked, and nothing comes of trying
        unpark(unknown);
        interrupt(unknown);
        unregister_parker(thread);
        assert!(parker_of(thread).is_none());
        unpark(thread);
    }
}
