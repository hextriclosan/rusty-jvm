# Garbage collection

> Status: a mark and sweep collector runs when the heap is full, when `System.gc()` asks for
> it, and all the time under `-XX:+GCStressAtSafepoints`. `-Xmx` limits the heap, and a program
> that keeps more than that gets an `OutOfMemoryError`. Weak, soft and phantom references are
> cleared and get to their queues, and objects with a finalizer are finalized. See §10 for what
> is missing.

The collector follows the design of [#1041](https://github.com/hextriclosan/rusty-jvm/pull/1041)
by Emad Fussi (@omd0), which this document owes its outline to.

## 1. The collector

The collector (`vm/gc/mod.rs`) is a **precise, non-moving, stop-the-world mark and sweep**:

- **Stop-the-world.** It does all of its work with every thread stopped at a safepoint
  ([threading.md](threading.md) §11). Nothing changes under it, so it needs no barriers on
  reads or writes. A thread that is blocked, or in the native code of a library, counts as
  stopped where it is, and is not waited for.
- **Mark.** It starts from the *roots*, the objects something outside the heap refers to (§2),
  follows every reference from there, and marks each object it finds in a bitmap with one bit
  per reference number there is.
- **Sweep.** Whatever was not marked is taken off the heap in one pass. The monitors of dead
  objects go with them, and weak global JNI references to them now refer to null. The numbers
  the dead were known by go to the objects to come (below).
- **Precise.** It follows a value only if it knows it to be a reference: a frame slot the
  interpreter tagged, a field or an array element of a reference type. An `int` that happens to
  equal a reference keeps nothing alive.
- **Non-moving.** An object keeps its reference, the number of its slot in the heap's table,
  for as long as it lives, so nothing has to be updated when others die.

A collection fails **before it has taken anything off the heap** if a reference leads to no
object. That is a VM bug — an object given up too early before, or something taken for a
reference that is none — and nothing can be trusted to be garbage then. The error names the
reference and what held it.

### The threads of a pause

Nothing else runs while the world is stopped, so on a heap with 50,000 objects or more some
threads of the VM work together (`vm/commons/together.rs`): as many as the machine has
processors, up to 8, or as many as `-XX:ParallelGCThreads` says. They are started for a pause and
end with it.

| The step | How it is shared |
|---|---|
| listing the roots of the classes (§2) | each thread takes 64 classes at a time |
| marking (`vm/gc/marks.rs`) | each thread has a list of the objects that it is to go on from. One that has none left takes 256 from a pool, to which the others give while somebody waits there. When all wait, everything is marked. |
| the sweep | each thread takes a piece of the table with 16,384 slots at a time, and frees the dead objects of it |

```mermaid
sequenceDiagram
    participant A as a thread
    participant P as the pool
    participant B as another thread
    A->>P: takes some roots
    B->>P: takes some roots
    Note over A,B: each marks what its objects refer to, and goes on from that
    B->>P: has none left, and waits
    A->>P: gives 256 of its objects
    P->>B: takes them
    A->>P: has none left
    B->>P: has none left: all wait, and all are done
```

The bit of an object is set in one step. So one thread has the object that two find at the same
time, and no object is gone on from twice. Which thread finds what is chance, and a program must
not see it: the reference objects that are found are put in the order of their numbers before any
is cleared (§3), and so are the numbers of the dead.

### Reference numbers

A reference is a number of 31 bits, and there are no more of them than that. So the number of
an object the sweep took off the heap is used again: it goes to an object made later, before
a number is made that no object had yet (`Heap::reuse`).

```mermaid
graph LR
    FRESH(["never given out"]) -->|"an object is made,<br/>and no number is spare"| USED["the reference<br/>of an object"]
    USED -->|"its object is swept"| SPARE["spare"]
    SPARE -->|"an object is made"| USED
    USED -.->|"its object is swept under<br/>GCStressAtSafepoints"| RETIRED(["never given out again"])

    classDef live fill:#dff3e4,stroke:#1e8449,color:#000
    classDef idle fill:#fff3cd,stroke:#b7950b,color:#000
    classDef gone fill:#fde2e2,stroke:#c0392b,color:#000
    class USED live
    class SPARE,FRESH idle
    class RETIRED gone
```

- **A program may make any number of objects in its life.** What is bounded is how many there
  are at a time: two billion, which the heap has no room for below 32 GB.
- **The marks are as many as the heap ever had objects at a time**, not as many as the program
  ever made.
- **Nothing may know a dead object by its number**, or it would take the next object with that
  number for it. The collector sees to that before it hands the numbers over: the monitor of
  a dead object is forgotten, and the weak global references and the reference objects that
  refer to it are cleared (§3). Whatever else holds a reference is a root or an object that
  was reached, and what it refers to is not dead. The slot of a local its method no longer
  holds (§2) does keep the number, where the method cannot get at it.
- **An identity hash code is made of the number**, so a new object may have the hash code a
  collected one had. Two objects that are there at the same time never have the same number.

A reference the VM holds past its object, by a bug, finds another object once the number is
used again, and the program goes wrong somewhere else, much later. That is what
`-XX:+GCStressAtSafepoints` is there to find (§7), and with it no number is given out twice:
such a reference finds nothing, and the VM fails where it is used.

## 2. Roots

Whatever holds a reference outside the heap is a root, and has to be listed, or what it
refers to is taken for garbage once nothing on the heap refers to it.

**Per thread**, listed by the thread itself when it stops (`JavaThread::roots`):

- the tagged slots of every frame in every segment of its stack, less the locals the method
  no longer holds (below), and the objects whose monitors its frames hold;
- its temporary root scopes, and the objects the VM made for the instruction in progress (§6);
- its pending exception, its `java.lang.Thread`, its `ScopedValue` cache.

The local references of a thread's native code are roots as well. The thread does not list
them: the world reads them off the table the thread keeps them in, since native code makes and
deletes them far too often for the thread to hand them over each time.

The `Thread` object of a thread that was started but is not up yet is a root from the moment
its parent announces it.

**Global** (`vm/gc/roots.rs`):

- every loaded class: its mirror, its static fields of a reference type, the `Field`,
  `Method` and `Constructor` objects made of its members, and the call sites its
  `invokedynamic` instructions are linked to;
- the constants resolved so far (strings, classes, method types, method handles, and what
  bootstrap methods computed), and the errors of the dynamic constants that failed;
- the method types of the places in the code that call a method handle
  ([architecture.md](architecture.md) §5.4);
- the modules, the thread groups `system` and `main`, the platform and system class loaders;
- global JNI references;
- the reference objects the collector cleared that the Reference Handler has not taken yet
  (§3);
- interned strings;
- the two beans of the heap that `java.lang.management` gives (§8).

No class is ever unloaded and no interned string is ever dropped, so these two grow with the
program.

### The locals a method no longer holds

A slot keeps the reference that was stored in it until something else is stored there. A
variable declared in a loop leaves its last object behind in its slot when the loop is over,
and the frame would hold that object until the method returns.

So a frame does not go by its slots alone. For each instruction of a method there is a map
of the locals that hold a reference **on every way to that instruction**
(`vm/method_area/reference_locals.rs`): the references among the arguments, and whatever an
`astore` wrote, until another store writes there. Where two ways meet, a local is on the map
only if it is on it on both. A local that is set on one way and not on the other is one the
method cannot read there, by the rules of verification (JVMS §4.10), and what it happens to
refer to is not a root.

| The variable is | and the frame is | Its object is |
|---|---|---|
| declared in a loop, a branch or a case | past it, or in the next round before the variable is set | collected |
| declared in a try block, after something there that may throw | in a handler | collected |
| in scope, and never read again | anywhere | held |
| declared in a block there is one way through | past it | held |
| a parameter | anywhere, until it is set anew | held |

Two variables that take the same slot count as one: where a way with the one meets a way
with the other, the slot holds a reference on both, and whichever object is in it is held.

HotSpot's interpreter finds the roots of its frames the same way (`GenerateOopMap`), and
the outcomes are the same, down to the handler of a try block: it is got to with the locals
as they are at the instructions that may throw, and at no others. It is not liveness. HotSpot's
compiled code lets go of a variable after its last use; the interpreter does not, and neither
does this VM.

- **Where a frame is.** The map is read at the instruction the frame is at: the one it is in
  the middle of, a call for every frame but the top one, or the one it is about to run. The
  interpreter notes that instruction before it polls, since the last one may be the store that
  made a local a reference.
- **When it is made.** The map of a method is worked out when a frame of it is first on a stack
  as roots are listed. Most methods never are.
- **Where there is none.** Code with `jsr` and `ret`, which no compiler has emitted since
  Java 6, is not followed, and a native method has no code: such frames go by their slots.

## 3. Reference objects

A `WeakReference`, a `SoftReference` or a `PhantomReference` has one field the collector does
not follow as it follows every other: its `referent` (`vm/gc/references.rs`).

**Marking.** When the collector gets to a reference object, it follows its other fields and
sets the referent aside. Once it has followed everything else, it looks at what it set aside.

- A referent that was found some other way stays, and its reference is left as it is.
- A referent that was not is garbage like anything else nothing refers to. Its reference is
  **cleared**, so that `get()` gives null from then on, and put on the *pending list*.

A reference object that is garbage itself goes with the rest, and nobody hears of it. Nor of
one the program cleared by hand, which has no referent to set aside.

**The pending list** is how a cleared reference gets to its queue. The VM holds the first of
the cleared references, and each refers to the next by its `discovered` field. The Reference
Handler, a daemon thread the class library starts, waits for the list
(`Reference.waitForReferencePendingList`), takes it whole (`getAndClearReferencePendingList`),
and puts each reference on the `ReferenceQueue` it was made with, if any. The rest is the
library's: a `WeakHashMap` drops its entries, a `Cleaner` runs its actions, a program polls its
queue. Until it is taken, the list is a root.

The class library has cleaners of its own, for what its objects hold outside the heap. A
stream, a `RandomAccessFile` or a channel that was never closed has its file closed once it is
collected, a mapped buffer is unmapped, a direct buffer, an `Inflater` and a `Deflater` have
their memory freed.

**Soft references** keep their referents while the heap has room. An ordinary collection
follows the referent of a soft reference like any field. Only when a collection has left no
room for the object an instruction asks for does a second one run, which treats soft
references like weak ones; the `OutOfMemoryError` comes after that, if there is no room still
(§4). So every soft reference to what nothing else holds has been cleared before the error is
thrown, as the class promises, and none before the heap, grown to its maximum, was full.
HotSpot clears them earlier, by how long ago each was used and how much room is left.

### Finalization

`Object.finalize()` is deprecated for removal from Java, and still there: a class overrides
it to have something done before its instances are collected (`vm/gc/finalization.rs`).

**Which objects.** Those whose class declares a `finalize()` with anything in it, or inherits
one. A `finalize()` that does nothing is none, which is what `Object` has, and a class that
overrides an inherited one with it has none either. This is HotSpot's reading.

**Registering.** When the constructor of `Object` returns for such an object, the VM calls
`Finalizer.register`, and the class library makes a `Finalizer` of it: a reference object, a
`FinalReference`, that sits on a list of its own until the object is finalized.

| The object | Is it finalized? |
|---|---|
| its constructor throws, after the constructor of `Object` has returned | yes |
| no constructor was called for it: an argument of the call threw | no |
| a copy made by `Object.clone()`, which no constructor runs for | yes, the VM registers it |

**Collecting.** The referent of an active `FinalReference` is set aside like that of a weak
one. If it turns out to be garbage, though, the object is not taken.

1. Weak references are cleared, that to the object among them, and soft ones if the
   collection clears them.
2. The collector goes on from the objects to be finalized, and finds them and all they refer
   to after all. A reference object it comes by only now holds its referent like any object
   holds a field: it is too late to clear it.
3. Each `FinalReference` is put on the pending list **with its referent**, and made to refer
   to itself by its `next` field. That makes it inactive, as on HotSpot: from here on it holds
   its referent like any object, and no collection hands it over a second time.
4. Phantom references are cleared, and weak global references of the JNI, to what is garbage
   even so. Those to an object that is to be finalized stay.

**Finalizing.** The Reference Handler puts the `Finalizer` on its queue, and the Finalizer
thread, another daemon thread of the class library, calls `finalize()` on the object and
clears the reference. What a finalizer throws is ignored. At the next collection the object is
garbage like any other, and its phantom references are cleared then. Unless its finalizer has
put it where the program gets at it: then it stays until it is dropped again, and is not
finalized a second time.

`--finalization=disabled` turns all of it off, as on HotSpot: nothing is registered, the
Finalizer thread is not started, and an object with a finalizer is collected like any other.

The constructor of `Object` returns for every object there is. It looks at what it
constructed only once a class that declares a finalizer has been loaded, and the class library
has none of its own left in `java.base`: a program without finalizers pays a test of a flag.

## 4. The heap and its limit

### What an object takes

The heap is measured in bytes: those its objects would take on HotSpot with its default
settings (`vm/heap/object_size.rs`).

- An object takes a header of 12 bytes and its fields: 1 byte for a `boolean` or a `byte`, 2
  for a `char` or a `short`, 4 for an `int`, a `float` or a reference, 8 for a `long` or a
  `double`.
- An array takes a header of 16 bytes and its elements, at the same sizes.
- Both are rounded up to a multiple of 8.

So `new Object()` takes 16 bytes, a `String` 24 besides its `byte[]`, and `new byte[1 << 20]`
16 bytes more than a megabyte. HotSpot pads between fields of different sizes as well, which
is left out. A program fills the heap about as fast as it does on HotSpot, and an `-Xmx` that
suits it there suits it here.

These bytes are **not the memory of the process**. The VM keeps an object in a block of its
own and in a map ([object_layout.md](object_layout.md)): a small object takes some five times
its size that way, an array of primitives little more than its size. `-Xmx` bounds the Java
heap, not the process.

### Capacity and maximum

Two numbers bound the heap.

- The **maximum** is what `-Xmx` sets and `Runtime.maxMemory()` reports; without the option,
  a quarter of the physical memory, as on HotSpot (`vm/heap/heap_size.rs`).
- The **capacity** is how much the heap may hold before it is collected, and what
  `Runtime.totalMemory()` reports. It starts at what `-Xms` sets; without one at 8 MB, or at
  the maximum if that is less. After every collection it is set to **twice what survived**,
  never below what it started with and never above the maximum.

An `-Xms` above the maximum an `-Xmx` sets is refused, as on HotSpot; one above the default
maximum raises it.

`Runtime.freeMemory()` is what is left of the capacity.

Twice what survived: the next collection then comes when the program has allocated as much
again as it keeps. A collection takes time in proportion to what is on the heap, so the time
spent collecting stays in proportion to what the program allocates, whether it keeps a
megabyte or a gigabyte. Without an `-Xms` the heap starts low, where HotSpot starts with 1/64
of the physical memory, because of what its objects really take: 8 MB of small objects are
some 40 MB of the process.

### When a collection runs, and when there is no room

An instruction that allocates — `new`, `newarray`, `anewarray`, `multianewarray` — first sees
whether its object fits within the capacity (`gc::make_room`). If it does not, the garbage is
collected and the capacity set anew, with the object counted in. If the object does not fit
even then, the heap is at its maximum with too much alive on it: what only soft references
hold is collected as well (§3), and if that makes no room either, the instruction throws
`java.lang.OutOfMemoryError: Java heap space`.

- `multianewarray` makes room for all of its arrays at once, and makes all of them or none.
- Whatever else makes an object for Java does as the instructions do: `Object.clone()` and
  `Array.newInstance()`, a constructor called by reflection or through a method handle, and
  the functions of the JNI by which native code allocates (`AllocObject`, `NewObject`,
  `NewObjectArray`, `New<Type>Array`, `NewString`), which return null with the error pending.
- An array of more than `Integer.MAX_VALUE - 2` elements is an
  `OutOfMemoryError: Requested array size exceeds VM limit` whatever room there is, as on
  HotSpot, whose longest array that is.
- The room is not set aside. Two threads may both find room where there is room for one, and
  both make their objects; the heap is collected at the next poll then.

The error is made like any other exception, by its constructor, and has a stack trace. The
limit is suspended for the thread while that runs, or making the error would run out of
memory in turn. (HotSpot keeps a few of them ready made instead.)

### What the VM allocates for itself

A stack trace, the `Method` reflection asks for, the `Field` a function of the JNI returns:
what VM code puts on the heap by itself goes there whatever the capacity. Such code is in no
position to collect (§5), nor to throw. If it takes the heap past its capacity, the
interpreter collects at its next poll. Native code polls as well, at every 64th call it makes
into the VM: it may call in a loop with no Java in between, or with too little of it for the
interpreter to get to a poll. The heap can therefore be past its maximum for a while; the next
object Java allocates finds no room then, and gets the error.

Where the VM runs Java code for what it makes, as it does for a `String`, the instructions of
that code are held to the limit like any others.

## 5. Where a collection may happen

Only where every reference a thread holds is in one of the places §2 lists. That is the case

- at a **poll of the interpreter**, between two instructions, which is also where every other
  thread stops;
- in an **instruction that allocates**, before it makes its object: all it has in hand by then
  is the lengths it popped;
- in a call of **`System.gc()`**, or of a native method that allocates for Java
  (`Object.clone()`, `Array.newInstance()`, the constructor call of reflection), with the
  frame of the native method on the stack, which holds the arguments; and
- at a **call from native code into the VM**, before the function called has taken an object
  out of a reference: native code holds what it has by references, which are roots.

It is *not* the case inside most VM code, which keeps the reference of what it just made in a
local of its own. So **what the VM allocates for itself never collects**. VM code may allocate
object after object without rooting the earlier ones, and nothing has to be rewritten around
every allocation.

## 6. Writing VM code that collections cannot break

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

Three more rules come from the collector reading the VM's own tables and freeing objects
while the world is stopped, and a fourth from where it runs:

- **No lock on such a table is held across Java code or a blocking operation.** A `DashMap`
  entry or a `OnceCell` initializer that runs Java holds its lock for as long as that code
  runs; a thread stopped there leaves the lock taken, and the collector waits for it forever.
  Make the value first, then put it in the table. `InvokeDynamicRunner::resolved` and
  `JavaMethod::reflection_ref` are written this way.
- **A new table that holds references is a new root**, and belongs in `vm/gc/roots.rs`.
- **No object is in hand across a safepoint.** The sweep frees what is dead, and nothing
  looks whether a thread is reading it: no thread is, with the world stopped. The heap's
  functions return copies of what they read, and `Heap::inspect` lends an object for as long
  as its closure runs. Such a closure must not run Java or block.
- **Making room is a collection.** Code that calls `gc::make_room` has to be where a
  collection may happen (§5), like code that calls `gc::collect`. A native method makes room
  first thing, with its arguments in its frame and nothing else in hand.

## 7. Finding the mistakes: `-XX:+GCStressAtSafepoints`

With this option the interpreter collects at **every** poll and at the start of **every**
run of Java that VM code starts, not only when the heap is full, and so does native code at
every poll of its own (§4). The second matters because such a run
may block before it ever polls, and another thread may collect meanwhile. A reference that is
held across a safepoint without being rooted then meets a collection at the first chance, and
the program fails right there — with an object that is no longer on the heap, or with the
collector's own report of a reference that leads nowhere — instead of once in a blue moon.

For the same end, the number of a collected object is not given to another one under the
option (§1). The reference that was held too long keeps leading nowhere, however many objects
are made after. A run with the option can therefore make two billion objects and no more.

A program must behave the same with the option as without it. It runs a few times slower.

The whole test suite runs under it when the `RUSTY_JVM_TEST_VM_OPTIONS` environment variable
says so. The test harness gives the options in that variable to every VM a test starts, before
the test's own, and never to the reference JVM:

```sh
RUSTY_JVM_TEST_VM_OPTIONS=-XX:+GCStressAtSafepoints \
  cargo nextest run --workspace --release --profile gc-stress
```

It is a release build, as CI's runs of the suite all are: on a debug one the suite takes seven
times as long. A VM that holds a lock across a collection never finishes, so the `gc-stress`
profile of the test runner kills a VM that is still running after an hour, reports the test as
timed out, and goes on with the others. CI runs the suite this way in the
`build-and-test (GC stress)` job, on the daily schedule and when the workflow is started by
hand.

## 8. Watching it: `-Xlog:gc`

With `-Xlog:gc`, every collection writes a line to the standard output, in the form HotSpot's
unified logging gives a full collection:

```text
[0.413s][info][gc] GC(0) Pause Full (Allocation Failure) 7M->1M(8M) 2.566ms
[0.417s][info][gc] GC(3) Pause Full (System.gc()) 6M->1M(8M) 1.011ms
```

That is the time since the VM started; the number of the collection; why it ran, which is
`Allocation Failure` for a full heap, `System.gc()` or `GCStressAtSafepoints`; what was on the
heap before and after it, with the capacity it was given in parentheses, in megabytes rounded
down; and how long the collection took once the world was stopped.

`-Xlog:gc*` does the same. Nothing else of what `-Xlog` takes on HotSpot is read: no other
tags, levels, outputs or decorations.

### From the program: `java.lang.management`

A program asks the same of the beans of the platform. The natives are in
`vm/system_native/management/memory.rs`, and `vm/gc/history.rs` has what the collections did.

| Bean | What it is here |
|---|---|
| `MemoryMXBean` | the heap: what its objects take, its capacity and its maximum (§4). `setVerbose` turns `-Xlog:gc` on and off |
| `MemoryPoolMXBean` | one pool of the heap, `Heap`: the same, with the peak, and with what the last collection left |
| `GarbageCollectorMXBean` | one collector, `Mark Sweep`: how many collections there were, how long the world was stopped for them, and the `GcInfo` of the last one |

HotSpot has a pool for each generation, and some outside the heap, and names them and its
collectors differently.

## 9. Testing

`tests/integration_tests_gc.rs` runs `GcRootsExample`, which holds objects in each of the
ways §2 lists, collects, and reads them back — once collecting when asked, once under
`-XX:+GCStressAtSafepoints`. One of its sections has four threads make garbage and collect at
the same time, each reading a list that only its own frame still holds. `JniReferencesDemo`
checks that a weak global reference does not keep its object from being collected and a global
one does. The outputs match the reference JVM.

`HeapLimitExample` runs with `-Xmx32m`, again both ways. It allocates ten times the limit in
arrays it drops, and several times the starting capacity in plain objects, without asking for
a collection. It keeps megabytes until the `OutOfMemoryError`, catches it and goes on; gets
the same from `multianewarray`, `clone()` and `Array.newInstance()`; reads the sizes of an
array and of an object off `Runtime`, and sees `totalMemory()` grow and shrink with what it
keeps; and fills the heap from four threads at once. Run with an argument, it ends with the
error uncaught, and the trace of the allocation.

`GcLogExample` is collected for want of room and once when it asks, and its test reads the
lines `-Xlog:gc` writes of that. In `GcVmAllocationExample` only the VM allocates, the stack
traces of an exception it fills in thousands of times. The log shows that the polls of the
interpreter collected them as they filled the heap, long before an instruction asked for room.

`ArraySizesExample` (`tests/integration_tests.rs`) asks for arrays of negative lengths and of
lengths past the longest array, by each of the instructions and by `Array.newInstance()`.
The messages match the reference JVM.

`GcReferencesExample` makes weak, soft and phantom references to objects it keeps and to
objects it drops, collects, and tells what became of them: which were cleared, which got to
their queues, what a `WeakHashMap` and a `Cleaner` made of it, with thousands of references
and from four threads at once. It fills the heap to see the soft references go before the
`OutOfMemoryError`. It runs with `-Xmx32m`, both ways, and its output is the reference JVM's.

`GcNativeCodeExample` has a thread stay in native code while the heap is collected, when
asked and as it fills, and has native code call back into the VM two hundred times while
another thread collects all the time, with arrays in hand that only its local references
hold. It also has native code make and drop twice the heap in arrays, and sees them collected
while that code still runs.

`GcNativeAllocationExample` has native code make and drop twice the heap in arrays with no
Java in between, and looks whether the heap was collected under it. It asks the JNI for
arrays and a string there is no room for. With the heap all but full it has the VM make
`Field`s for native code, which are refused to nobody, and looks for the collection again:
that one comes from the poll of native code. Then it fills a heap that is a megabyte short of
full with objects made by `AllocObject`, `NewObjectA`, reflection and a method handle, each
until the `OutOfMemoryError`. `InitialHeapSizeExample` (`tests/integration_tests.rs`) reads what `-Xms`
makes of `Runtime.totalMemory()`, and sees the heap grow past it and come back.

`GcFinalizationExample` drops objects with a finalizer and waits for the Finalizer thread:
one that is finalized once, with its weak references cleared and its phantom one not; one its
finalizer saves; one that holds a weak reference of its own, which is whole or cleared as its
finalizer reads it, and never broken; a clone, a pair that refer to
each other, two hundred at once; and those that are not finalized, for an empty `finalize()`
or a constructor that was never called. With `--finalization=disabled` it finds its object
gone at the first collection.

`GcDeadLocalsExample` makes an object that only a local variable refers to, in some twenty
shapes, and tells whether a collection takes it: declared in a loop, a branch, a case, a
block or a try block, a parameter, set to null, in a slot another variable takes, in the
frame of a caller and of a thread that waits.

`GcReferenceNumbersExample` makes and drops objects in ten rounds with a collection after
each, so that the numbers of what it dropped go round (§1), and looks at what it kept: the
fields, the hash codes, the places in an `IdentityHashMap`. The weak references to what it
dropped find nothing, the monitors of new objects are free, and new threads are unparked by
their own objects. That the numbers do go round it tells by the hash codes of new objects,
which are those of collected ones, and are not under `-XX:+GCStressAtSafepoints`.

`GcResourcesExample` leaves files open, mapped buffers mapped and native memory taken, drops
the objects, and counts the files the process has open until they are closed again.

`GcStressExample` checks the stress option itself: an object that only a weak global reference
refers to is still there after a loop that allocates nothing without the option, and gone with
it, though `System.gc()` is never called. One of its tests gives the VM no option of its own
and expects what the options the suite runs with make of it. A run of the suite under stress
that does not get the option through to the VMs fails there, and does not pass for having
tested nothing.

## 10. What is not there yet

- **Letting go of a variable after its last use.** A variable that is in scope holds its
  object whether it is read again or not (§2). HotSpot's compiled code does not hold it; its
  interpreter does.
- **The memory outside the heap for a program.** `MemoryMXBean.getNonHeapMemoryUsage()` has
  nothing in use, and there is no pool for it.
- **Thresholds and notifications of the beans.** The pool supports no threshold, and nobody
  is told of a collection. There is no dump of the heap.
- **A limit on what the VM allocates for itself.** It is collected at the next poll at the
  earliest, and never refused (§4).
- **A bound on the memory of the process.** `-Xmx` bounds the heap in the sizes its objects
  have on HotSpot (§4), which is several times less than they take here.
