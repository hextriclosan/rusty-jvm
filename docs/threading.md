# Threading and concurrency

> Status: **implemented**. Platform threads spawn and run; `synchronized`,
> `wait`/`notify`/`notifyAll`, `join`, `sleep`, `yield`, `interrupt`, `LockSupport`,
> `ThreadLocal`, atomic `Unsafe` CAS, `Thread.getState()`, and stack traces (own
> thread, and other running threads via cooperative safepoints) all work for real
> multithreaded programs, and all their threads can be stopped at once (§11).
> Known boundaries are listed in §13.

## 1. The model

Each Java **platform thread is backed by one OS thread** (`std::thread`). One
logical Java thread therefore maps to exactly one Rust `ThreadId`, which is what
identifies the owner of a monitor, the target of an unpark, and so on. There are
no virtual threads (yet).

Two kinds of state have to be kept straight:

- **Shared VM state** — already concurrency-safe and untouched by this work:
  `HEAP` (`LazyLock<Heap>`, a table of objects whose fields and elements are atomics), `CLASSES`
  (`LazyLock<LoadedClasses>`, a `DashMap` by name, a table by id that is read with no lock,
  atomics, and a lock for the one thread at a time that puts a class in, see
  [architecture.md](architecture.md) §2 and §2.3), `METHOD_AREA`
  (`OnceCell<MethodArea>`), and class initialization, which already takes a
  per-class lock (`JavaClass::static_fields_init_state().lock()`, the JVMS §5.5
  init lock).
- **Per-thread state** — held in a `thread_local!` `JavaThread`
  (`src/vm/jni/java_thread.rs`): the `JNIEnv` function-table pointer, the pending
  exception, the current `java.lang.Thread` reference, the chain of live
  `StackFrames` segments, and the memory for the frames of all of them
  ([architecture.md](architecture.md) §5.3). Because every OS
  thread gets its own `JavaThread`, a freshly spawned thread can run the
  interpreter with no extra plumbing.

The interpreter loop (`Engine::execute`) has a `StackFrames` of its own for each
invocation, in the memory for frames of its thread, and is entirely
per-thread; nothing about it is shared. That is the property the whole milestone
rests on.

## 2. Per-thread infrastructure (`vm/threads.rs`)

A small module owns the VM-side bookkeeping for live threads:

- **`eetop` tokens.** `Thread.isAlive()` is defined as `eetop != 0`, so every
  started thread, and the main thread, is stamped with a unique non-zero token on start and cleared to
  `0` on termination. (The value is otherwise opaque; HotSpot stores a native
  pointer here.)
- **Non-daemon join registry.** The `JoinHandle` of every non-daemon thread is
  recorded so the VM can wait for all of them before exiting (§3).
- **Parker registry.** A `DashMap<thread_ref, Arc<Parker>>` gives each thread what
  it parks and sleeps by, so `LockSupport.unpark` and `Thread.interrupt` can wake
  a specific thread (§8).
- **Thread-status writer.** `set_thread_status` writes the JVMTI-encoded
  `Thread$FieldHolder.threadStatus` that backs `getState()` (§6).

## 3. Spawning, run, and shutdown (`system_native/thread.rs`)

`Thread.start()` (Java) calls the `start0()` native, which:

1. reads the daemon flag,
2. sets `eetop` (alive) and `threadStatus = RUNNABLE` **synchronously, before
   spawning** — so `isAlive()`/`getState()` are correct the instant `start()`
   returns and a second `start()` is rejected (`Thread.start` checks
   `threadStatus != 0`),
3. registers the parker of the thread to come and then `std::thread::spawn`s the
   worker, so an unpark finds the parker from the worker's first instruction on,
4. records the handle for shutdown if the thread is non-daemon.

The spawned body (`run_thread`) binds the thread's identity, resolves `run()`
**virtually** on the object's actual class (honoring subclass overrides), and
dispatches it. On return it routes any uncaught exception through the *offending*
thread's own `Thread.dispatchUncaughtException` (so the message reads
`Exception in thread "<name>"` with the right name), runs `Thread.exit()`, clears
`eetop`, sets `threadStatus = TERMINATED`, wakes any joiners (§4), and unregisters
its parker.

**The main thread** gets its `java.lang.Thread` when the VM starts
(`Executor::attach_current_thread`), and ends as the others do, when `main` returns
or throws: its uncaught exception is dispatched then, and whoever joins it goes on.

**Shutdown.** Per the Java Language Specification ([JLS §12.8][jls-12.8]) the
process stays alive until the last non-daemon thread dies. After the main thread
ended, a thread of the name `DestroyJavaVM` takes its place on the same OS thread,
as in HotSpot. There the VM calls `join_all_non_daemon()` (which
loops until the registry drains, so threads spawned *by* other threads are awaited
too) before running shutdown hooks — regardless of how `main` itself finished.
Daemon threads are not tracked and are abandoned at process exit, matching Java
semantics. If `start0` fails to spawn the OS thread, the "started" markers
(`eetop`, `threadStatus`) are rolled back so the thread returns cleanly to `NEW`.

## 4. Object monitors (`vm/monitor.rs`)

Every object can be a monitor. One is inflated lazily on first use and keyed by
the object's heap reference in a `DashMap` (objects never move, so the `i32` key
is stable; the monitor of an object that is collected goes with it). A monitor is
a **reentrant** lock (owner `ThreadId` + recursion count) plus a condition queue:

```rust
struct MonitorState { owner: Option<ThreadId>, count: u32, waiters: u32, to_wake: u32 }
struct ObjectMonitor { state: Mutex<MonitorState>, cv: Condvar }   // parking_lot
```

- **`monitorenter` / `monitorexit`** acquire/release reentrantly.
- **`Object.wait(timeout)`** fully releases the monitor (remembering the recursion
  depth), blocks on the condvar until notified/timed-out/interrupted, then
  re-acquires and restores the depth. `notify`/`notifyAll` hand out wake tokens via
  the `to_wake` counter; every waiter re-checks its condition on wake, so a
  broadcast that also disturbs threads contending to enter is merely inefficient,
  never incorrect. Spurious wakeups are permitted by the contract.
- **`Thread.holdsLock`** reports whether the caller owns the monitor.
- **`join()`** needs no special native: it is Java that sits in
  `synchronized(thread) { while (isAlive()) wait(); }`, and a terminating thread
  calls `wake_all_on_exit` (after clearing `eetop`) so joiners observe termination
  — mirroring HotSpot's `lock.notify_all` in `JavaThread::exit`.

`wait`/`notify` share a single condvar between the entry set and the wait set;
callers own the monitor when they call these (else `IllegalMonitorStateException`).

## 5. Interrupts

Interrupts follow the JDK's split exactly: `Thread.interrupt()` (Java) sets the
`interrupted` field itself, then calls `interrupt0()`, whose only job is to **wake**
the target so it observes the flag. `interrupt0` therefore does
`threads::interrupt(target)` (covers `LockSupport.park` and `Thread.sleep`, §8) plus
`monitor::interrupt_waiter` (covers `Object.wait`, by targeting the exact monitor the
thread registered when it began waiting).

The blocking primitives check-and-clear the flag on wake and throw
`InterruptedException`:

- The flag is read+cleared atomically (`take_current_interrupt`) via a single
  compare-and-exchange on the `interrupted` field — the same entry lock
  `interrupt()`'s write takes — so an interrupt racing the clear is never lost.
- `Object.wait` checks on entry and each wake; on interrupt it **re-acquires the
  monitor first** (per spec) and then throws.
- `Thread.sleep` (`sleepNanos0`) waits by the thread's parker (§8) toward a deadline
  computed with `Instant::elapsed` (no `Instant + Duration` overflow for the huge
  values a `long` permits) and throws if interrupted.

## 6. Thread state (`getState`)

`getState()` reads `Thread$FieldHolder.threadStatus`, decoded by
`jdk.internal.misc.VM.toThreadState`. The VM maintains it across the lifecycle
using that exact JVMTI bit encoding:

| State | Value | Set when |
|---|---|---|
| `NEW` | `0x00` | field default / spawn rollback |
| `RUNNABLE` | `0x05` | at `start0` (before spawn), for the main thread, and after a wait |
| `BLOCKED` | `0x401` | contending for a monitor (`enter`, and re-entry after `wait`) |
| `WAITING` | `0x11` | `Object.wait()` and `LockSupport.park()` with no timeout |
| `TIMED_WAITING` | `0x21` | `Object.wait(t)`, `LockSupport.parkNanos` and `Thread.sleep` |
| `TERMINATED` | `0x02` | thread exit |

`BLOCKED` is written only when a monitor is actually contended, so the uncontended
lock path is untouched. So is a `park` that finds its permit granted. A waiter's full sequence is
`RUNNABLE → WAITING/TIMED_WAITING → BLOCKED (re-acquiring) → RUNNABLE`, matching
HotSpot (since `notify` is usually issued while still holding the lock, the
re-acquire window is real).

## 7. Atomicity and the memory model

A field of an object and an element of an array are atomics
([object_layout.md](object_layout.md) §4, §5): a read is a load and a write a store. A static
field is such an atomic word too. The interpreter and the natives order each access as strictly as one
to a `volatile` variable has to be. Compiled code does so for the fields that are `volatile`, and has a
weaker order for the others ([jit.md](jit.md) §4.6). `OrderOfAccessesExample` looks for what no thread
may see. The one thing that needs more than a single access is **compare-and-swap**,
which must be atomic across its read-compare-write:

- `JavaInstance::exchange` and `Array::exchange_at` are one compare-and-exchange of the
  word of a field or of the bytes of an element.
- `FieldValue::compare_and_exchange` is the same for a static field: one
  compare-and-exchange of its word.
- `Unsafe.compareAndSet{Int,Long,Reference}` / `compareAndExchangeLong` are built on
  these (including the `java/lang/Class` static-field case): the object and the offset
  tell which of the three the access goes to ([object_layout.md](object_layout.md) §4).

This is what makes lock-free code (`AtomicInteger`, `ForkJoinPool`'s control word,
`java.util.concurrent` locks) correct; a non-atomic CAS silently drops updates and
deadlocks such algorithms.

## 8. `LockSupport` (`Unsafe.park`/`unpark`) and what a thread sleeps by

Every thread has a `Parker` (`vm/threads.rs`): a permit for `LockSupport`, a mark
that ends a sleep, and a condition variable the thread waits on for either.

```mermaid
graph LR
    UNPARK["LockSupport.unpark"] -->|grants| PERMIT["the permit"]
    INTERRUPT["Thread.interrupt"] -->|grants| PERMIT
    INTERRUPT -->|sets| WOKEN["the mark of a sleep"]
    PERMIT -->|"taken by, or waited for by"| PARK["LockSupport.park"]
    WOKEN -->|"taken by, or waited for by"| SLEEP["a stretch of Thread.sleep"]

    classDef own fill:#fde2e2,stroke:#c0392b,color:#000
    class PERMIT,WOKEN own
```

- **`unpark` grants the permit, and the next `park` takes it** and returns at once,
  however long after and whatever the thread did in between. A permit that is
  granted already stays one. `park` waits for it otherwise, with an optional
  relative-nanos or absolute-millis deadline; spurious wakeups are allowed, as the
  contract requires.
- **The permit is the thread's own.** It is not the token of `std::thread::park`,
  which belongs to whatever code of the standard library or of a crate parks the
  thread: a lazily made value (`OnceLock`, `LazyLock`, `once_cell`) parks a thread
  that waits for another to make it, and takes a token it finds for its own. A
  permit kept there would be gone when the thread parks, and the thread would
  not wake.
- **A sleep leaves the permit alone.** It waits by its own mark, which only an
  interrupt sets. An interrupt wakes a thread from either, and grants the permit
  as an unpark does, as on HotSpot.
- **A thread has its parker before it starts.** Whoever starts it registers the
  parker and then spawns it (§3), so no unpark comes too early to be kept.

| | The permit | The mark of a sleep |
|---|---|---|
| `LockSupport.unpark` | granted | |
| `Thread.interrupt` | granted | set |
| `LockSupport.park` | taken, or waited for | |
| `Thread.sleep` | | taken, or waited for until the time is over |

A thread that parks or sleeps is safe meanwhile (§11): the world stops without it.

## 9. `ThreadLocal` and references

`ThreadLocalMap.getEntry` matches a key with `Entry.refersTo(key)` →
`Reference.refersTo0`, so working `ThreadLocal` depends on correct reference
semantics. Those need no GC here:

- `Reference.refersTo0(o)` returns `referent == o` (read the `referent` field);
- `Reference.clear0()` nulls `referent`;
- `Reference.get()` reads `referent` directly (no native involved).

With these, `ThreadLocal` get/set/`remove` work with proper per-thread isolation.
Making references work also lets `Cleaner`s actually run — including ones that free
native memory via `Unsafe.freeMemory0`, which is implemented against a size-tracking
table so `allocateMemory0` blocks can be freed with the right `Layout`.

## 10. Testing

The behaviour is covered by focused integration tests plus one orchestrated
edge-case suite (`tests/test_data/*` under `samples.concurrency.threads`,
asserted in `tests/integration_tests.rs`): spawning + per-thread `currentThread`,
per-thread uncaught-exception dispatch, `join`, `synchronized` mutual exclusion,
`wait`/`notify`, `notifyAll` waking *all* waiters, `sleep`, interrupting a
sleeping/waiting thread, `getState` transitions, `ThreadLocal` isolation +
`remove`, current-thread `getStackTrace`, the stack of a running thread and
of one that waits in each way there is (`WaitingThreadStacksExample`), and a bounded `ThreadEdgeCasesDemo`
covering reentrant `wait` depth restore, interrupt-status semantics, timed-wait
timeout, `BLOCKED` observation, double-`start` rejection, and atomic CAS under
contention. Each edge-case scenario is deterministic and bounded — it throws a
diagnostic on regression rather than hanging.

## 11. Safepoints, cross-thread stack traces and stopping the world (`vm/safepoint.rs`)

A garbage collection needs the whole heap to keep still, and reading another
thread's call stack needs that thread not to be mid-instruction, changing its
frames. For both, *every* thread stops, at a point where its state is consistent, a
**cooperative safepoint**: no thread is ever
stopped from outside. The interpreter [`poll`](vm/safepoint.rs)s a per-thread flag
periodically (every ~4096 bytecodes — a local counter test each iteration, so the
hot loop pays only a register increment; the poll is measurably free), and a
thread that finds the flag raised stops itself. Compiled code, which the interpreter
does not count, reads the same flag at every branch that does not go forward, and
calls the VM to poll when it is raised ([jit.md](jit.md) §4.5). Only data a thread collected of
itself ever crosses threads — never a live pointer into another thread's frames.

**The two states of a thread.** Every thread that runs Java is known to the
*world*, the registry of such threads, as either

- **running**: it interprets bytecode or runs VM code, and may use the heap; or
- **safe**: it is blocked, is in the native code of a library, or waits for the
  world to start. It stays away from the heap, and has put its *roots* on file —
  every reference it holds: in its frames, its temporary root scopes, its pending
  exception, its `Thread` object — and where each of its frames is. The local references of its native code it does
  not put on file: the world reads them off the table the thread keeps them in.

A thread only ever changes its own state. It becomes safe before it blocks —
`sleep`, `park`, `Object.wait`, waiting to enter a monitor or for a class another
thread is initializing, a read or a write that may not return — and running again
once that is over. A blocked thread never reaches a poll, and it does not have to:
it is safe where it is. If it comes back while the world is stopped, it waits for
the world to start before it runs again.

**Native code.** A native method of a loaded library is none of the VM's business
for as long as it runs: it may block, or compute for minutes, and tells nobody.
The thread is safe from the call to the return (`safepoint::in_native`). Such code
knows nothing of the heap but the references it was handed, and has no way to it
but the functions of the JNI. Each of those gets the thread running again for as
long as it takes (`safepoint::in_vm`), after waiting for the world to start if it
is stopped, and makes it safe again when it returns.

That happens at every call native code makes, so little is done for it. The roots
and the places of the frames are kept from the call of the native method: the frames of a thread
do not change while it is in native code. What the VM noted as in flight for the
function is forgotten when it returns, so that what native code drops is garbage
then, not only when the native method is over. And the local references, by which
native code keeps what it was given, are not copied anywhere: that is why the
world reads them itself. A call from native code into the VM costs some sixty
nanoseconds more for all this than it would without.

**Stopping the world.** `safepoint::stop_the_world()` raises every thread's flag
and waits until none is running: the running ones reach a poll, put their roots on
file and become safe; the blocked ones are safe already. It returns the roots of
them all, and the world starts again when what it returned is dropped. One stop
happens at a time. A thread is known to the world from before it exists — its
parent announces it in `Thread.start()`, with its `Thread` object as its root, so
the object survives until the thread itself is up — until it ends.

`System.gc()` (`Runtime.gc()`) stops the world and collects the garbage, which
[garbage_collection.md](garbage_collection.md) describes.

**Taking turns.** A thread that wants to run again while the world is stopped is
*held back* until the world starts: it came back from a sleep, a wait, a lock, a
blocking call or native code, or it stopped at a poll. A thread that stops the world
again and again, as one that collects in a loop does, is back to stop it before a
thread that it held back has woken up. Two rules keep it from holding the others
back for good:

| Rule | What it means |
|---|---|
| a stop waits for the threads that the last stop held back | Each of them runs again before the world stops anew. It needs only the lock of the world for that, so the wait is short. |
| the stops happen in the order in which they were asked for | A thread that waits to stop the world, as one that has to collect, goes before a thread that asks later. |

```mermaid
sequenceDiagram
    participant C as a thread that collects in a loop
    participant W as the world
    participant T as a thread that slept
    C->>W: stop
    T->>W: the sleep is over
    Note over T: held back
    C->>W: start
    C->>W: stop again
    Note over W: T was held back: it goes first
    W->>T: run
    T->>W: stops at its next poll, or is safe again
    W->>C: stopped
```

A thread that came back with a lock gave the lock up while it was held back, as
whoever stopped the world may need it. When it runs, it takes the lock again:

| The lock | How the thread takes it again |
|---|---|
| of a condition (`safepoint::wait`, `wait_for`) | with a plain `lock()`, as a running thread takes it anywhere. Its holders keep it for a moment only. |
| one whose holder may run Java (`safepoint::lock`) | only if it is free. If another thread has it by then, the thread is safe again and waits for it anew: it never waits for such a lock while it runs. |

**Stack traces.** A thread that becomes safe puts on file, with its roots, **where
each of its frames is**: the method and the instruction (`FramePlace`), which it
has at hand as it goes through its frames for the roots anyway.
`Thread.getStackTrace()` on another thread stops the world, copies the places of
that thread and starts the world again. So it makes no difference whether the
thread runs, or is blocked in `park`, `wait`, `sleep`, on a monitor or in a read.
`getStackTrace0` then finds the lines and turns the frames into
`StackTraceElement`s through the same backtrace path as `fillInStackTrace`. The
current thread reads its frames directly.

### What a program asks of its threads: `ThreadMXBean`

The natives are in `vm/system_native/management/threads.rs`. Each part of the answer comes from
the place that knows it:

| What | Where it comes from |
|---|---|
| the live threads, how many there were, the most at a time | the parkers of `vm/threads.rs` (§8): a thread has one for as long as it lives |
| the state | `threadStatus` of the thread (§6) |
| the lock it waits for | `monitor::awaited_by`, which a thread sets while it is blocked or in `Object.wait`; for a parked thread, what it gave to `LockSupport.park` |
| the owner of that lock | the monitor, whose owner is a thread of the system, and `threads::thread_of` for its `Thread`; `exclusiveOwnerThread` of an `AbstractOwnableSynchronizer` |
| the stack, and the monitors by frame | what the thread put on file for the stop. Unlike other traces, this one has the hidden frames |
| the locks of `java.util.concurrent` it owns | a look at every object of the heap |
| how often it stood still, and for how long | `vm/contention.rs`, at each change of the state. The time is measured only if the program asks for that |
| the time it had a processor | the system, by its number of the thread (`vm/os_thread.rs`) |

`findDeadlockedThreads` follows from each thread to the owner of the lock it waits for, and gives
the threads that it gets back to. The world runs meanwhile: the answer for threads that are not in
a deadlock is that of a moment.

## 12. Writing VM code that can be stopped

A stop of the world only works if every thread either gets to a poll or is safe.
VM code keeps that true by five rules:

1. **Whatever may block goes in `safepoint::blocking(|| ...)`**: a read from a
   pipe, a sleep, a join. Whatever waits on a condition variable uses
   `safepoint::wait` or `wait_for`. A thread that blocks while running keeps the
   world from ever stopping. The lock of such a condition is one of those that
   are only ever held for a moment (rule 2): a thread that comes back from the
   wait while the world is stopped takes it again as it is, when it runs.
2. **A lock whose holder may run Java while holding it is taken with
   `safepoint::lock`**, as the class initialization lock is. Its
   holder can be stopped at a poll with the lock still held; a thread that waited
   for the lock while running would then wait forever, and so would the stop. A
   lock that is only ever held for a moment, with no Java, no blocking and no wait
   inside, is taken as it is.
3. **A safe thread stays away from the heap and runs no Java.** What goes in
   `blocking` is host work only: copy what it needs out of the heap before, and
   put its results in after. `RandomAccessFile.readBytes0` reads into a buffer of
   its own and fills the array afterwards for this reason. The interpreter asserts,
   in debug builds, that the thread it runs on is not safe.
4. **No lock that whoever stops the world may need is held across any of the
   above** — a guard on an entry of the heap above all. Take such a guard, use it,
   and drop it before calling into Java or blocking.
5. **Whatever native code can call of the VM starts with `safepoint::in_vm()`.**
   A function of the JNI is written as an ordinary Rust function, and gets into
   the function table by `jni::entry::entry`, which makes it one of the platform's
   calling convention and starts it that way; the table takes nothing else. The
   one way in besides, the C code behind the variadic functions, calls it itself.

A native method of the VM's own runs as *running* unless it says otherwise, so a
new native that can block needs rule 1. `StopTheWorldExample` blocks a thread in
each way the VM knows and stops the world over them; a new way to block belongs
there too.

## 13. Known boundaries

- **What a thread allocates** is not counted, so `com.sun.management.ThreadMXBean` does not
  support it.
- **`Thread.getAllStackTraces`** / `dumpThreads` (all-thread enumeration) are not
  wired up yet. The stack of any one thread is there (§11).
- **Parallel streams / `ForkJoinPool`** are *correct* (atomic CAS fixed the
  coordination) but too slow to run reliably under interpretation — the pool
  over-provisions one busy-spinning worker per core. The `should_support_java_streams`
  test is `#[ignore]`d for this reason (performance, not correctness).
- **Priorities** (`setPriority0`) are advisory no-ops.
- **`clearInterruptEvent`** is a no-op — the `interrupted` field is the sole
  interrupt source of truth.

[//]: # (links)
[jls-12.8]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-12.html#jls-12.8
