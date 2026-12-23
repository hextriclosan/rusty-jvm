# Garbage collection

> Status: **in progress**. A mark and sweep collector runs when asked to, by `System.gc()` or
> under `-XX:+GCStressAtSafepoints`. The heap has no limit yet, and `java.lang.ref` references
> hold their referents like any other object does. Both are listed in §7.

The collector follows the design of [#1041](https://github.com/hextriclosan/rusty-jvm/pull/1041)
by Emad Fussi (@omd0), which this document owes its outline to.

## 1. The collector

The collector (`vm/gc/mod.rs`) is a **precise, non-moving, stop-the-world mark and sweep**:

- **Stop-the-world.** It does all of its work with every thread stopped at a safepoint
  ([threading.md](threading.md) §11). Nothing changes under it, so it needs no barriers on
  reads or writes.
- **Mark.** It starts from the *roots*, the objects something outside the heap refers to (§2),
  follows every reference from there, and marks each object it finds in a bitmap with one bit
  per reference ever given out.
- **Sweep.** Whatever was not marked is taken off the heap in one pass. The monitors of dead
  objects go with them, and weak global JNI references to them now refer to null.
- **Precise.** It follows a value only if it knows it to be a reference: a frame slot the
  interpreter tagged, a field or an array element of a reference type. An `int` that happens to
  equal a reference keeps nothing alive.
- **Non-moving.** An object keeps its reference, the `i32` key the heap holds it under, for as
  long as it lives, so nothing has to be updated when others die. The reference of a dead
  object is never given to another one: a reference that outlives its object by a VM bug finds
  nothing, not a stranger.

A collection fails **before it has taken anything off the heap** if a reference leads to no
object. That is a VM bug — an object given up too early before, or something taken for a
reference that is none — and nothing can be trusted to be garbage then. The error names the
reference and what held it.

## 2. Roots

Whatever holds a reference outside the heap is a root, and has to be listed, or what it
refers to is taken for garbage once nothing on the heap refers to it.

**Per thread**, listed by the thread itself when it stops (`JavaThread::roots`):

- the tagged slots of every frame in every segment of its stack, and the objects whose
  monitors its frames hold;
- its temporary root scopes, and the objects the VM made for the instruction in progress (§4);
- the local references of its native code;
- its pending exception, its `java.lang.Thread`, its `ScopedValue` cache.

The `Thread` object of a thread that was started but is not up yet is a root from the moment
its parent announces it.

**Global** (`vm/gc/roots.rs`):

- every loaded class: its mirror, its static fields of a reference type, the `Field`,
  `Method` and `Constructor` objects made of its members, and the call sites its
  `invokedynamic` instructions are linked to;
- the constants resolved so far (strings, classes, method types and method handles);
- the modules, the main thread and its thread groups, the platform and system class loaders;
- global JNI references;
- interned strings.

No class is ever unloaded and no interned string is ever dropped, so these two grow with the
program.

## 3. Where a collection may happen

Only where every reference a thread holds is in one of the places above. That is the case

- at a **poll of the interpreter**, between two instructions, which is also where every other
  thread stops; and
- in a call of **`System.gc()`**, with the frame of the native method on the stack.

It is *not* the case inside most VM code, which keeps the reference of what it just made in a
local of its own. So **allocating never collects**. VM code may allocate object after object
without rooting the earlier ones, and nothing has to be rewritten around every allocation.

## 4. Writing VM code that collections cannot break

VM code keeps references in locals of its own, where no root scan looks, and it does get to
safepoints: whenever it runs Java (`Executor::invoke_*`, class initialization, making a
`String` or an exception), and whenever it blocks or waits for a monitor. Two things keep
what it holds alive across those.

**Held for it: what it makes, and what Java returns to it.** Every object a thread allocates,
and every reference a run of Java returns to VM code, is noted as *in flight* and is a root
until the instruction the VM code is working for is done (`JavaThread::hold_in_flight`). The
interpreter loop that handles the instruction forgets them all when it gets to the next one,
by which time whatever is still needed is in a frame. So this needs nothing:

```rust
let array_ref = HEAP.create_array("[Ljava/lang/String;", names.len() as i32);
for (index, name) in names.iter().enumerate() {
    let string_ref = StringPoolHelper::create_string(name)?; // runs Java: `array_ref` is held
    HEAP.set_array_value(array_ref, index as i32, vec![string_ref])?;
}
```

**To be held by hand: what it only took over.** A reference that was neither made nor returned
in the operation, one popped off an operand stack above all, is not noted anywhere. If Java
runs or the thread blocks while VM code holds it, it goes in a temporary root scope first
(`JavaThread::hold_temp_roots`). `InvokeDynamicRunner::run` does so with the arguments of a
call site, which are off the caller's stack and in no frame while the handle runs.

Two more rules come from the collector reading the VM's own tables while the world is
stopped:

- **No lock on such a table is held across Java code or a blocking operation.** A `DashMap`
  entry or a `OnceCell` initializer that runs Java holds its lock for as long as that code
  runs; a thread stopped there leaves the lock taken, and the collector waits for it forever.
  Make the value first, then put it in the table. `InvokeDynamicRunner::resolved` and
  `JavaMethod::reflection_ref` are written this way.
- **A new table that holds references is a new root**, and belongs in `vm/gc/roots.rs`.

## 5. Finding the mistakes: `-XX:+GCStressAtSafepoints`

With this option the interpreter collects at **every** poll and at the start of **every**
run of Java that VM code starts, not only when asked. The second matters because such a run
may block before it ever polls, and another thread may collect meanwhile. A reference that is
held across a safepoint without being rooted then meets a collection at the first chance, and
the program fails right there — with an object that is no longer on the heap, or with the
collector's own report of a reference that leads nowhere — instead of once in a blue moon.

A program must behave the same with the option as without it. It runs a few times slower.

The whole test suite runs under it when the `RUSTY_JVM_TEST_VM_OPTIONS` environment variable
says so. The test harness gives the options in that variable to every VM a test starts, before
the test's own, and never to the reference JVM:

```sh
RUSTY_JVM_TEST_VM_OPTIONS=-XX:+GCStressAtSafepoints \
  cargo nextest run --workspace --release --profile gc-stress
```

It is a release build because a debug one takes about an hour for it, and a release one about
ten minutes. A VM that holds a lock across a collection never finishes, so the `gc-stress`
profile of the test runner kills a VM that is still running after an hour, reports the test as
timed out, and goes on with the others. CI runs the suite this way in the
`build-and-test (GC stress)` job, on the daily schedule and when the workflow is started by
hand.

## 6. Testing

`tests/integration_tests_gc.rs` runs `GcRootsExample`, which holds objects in each of the
ways §2 lists, collects, and reads them back — once collecting when asked, once under
`-XX:+GCStressAtSafepoints`. One of its sections has four threads make garbage and collect at
the same time, each reading a list that only its own frame still holds. `JniReferencesDemo`
checks that a weak global reference does not keep its object from being collected and a global
one does. The outputs match the reference JVM.

`GcStressExample` checks the option itself: an object that only a weak global reference refers
to is still there after a loop without the option, and gone with it, though `System.gc()` is
never called. One of its tests gives the VM no option of its own and expects what the options
the suite runs with make of it. A run of the suite under stress that does not get the option
through to the VMs fails there, and does not pass for having tested nothing.

## 7. What is not there yet

- **A limit on the heap.** `-Xmx` is read and reported, but nothing is held to it, and
  nothing collects by itself. `OutOfMemoryError` is never thrown.
- **`java.lang.ref`.** A `WeakReference`, `SoftReference` or `PhantomReference` holds its
  referent like any other field does, so none is ever cleared, and nothing is enqueued.
  Finalizers do not run.
- **Reuse of references.** A reference is 31 bits and never given out twice, so a program
  can make about two billion objects in its lifetime.
