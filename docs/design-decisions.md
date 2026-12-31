# Design Decisions

This document captures the non-obvious architectural choices made in `rusty-jvm` and explains
the reasoning behind them.
Understanding *why* the code is structured as it is helps contributors make consistent decisions
when extending or refactoring.

---

## 1. `i32` as the universal object reference

**Decision:** Every object reference on the heap, on the operand stack, and in local variables is
represented as a plain `i32`.

**Reasoning:**
The JVM Specification ([JVMS §2.6.2][jvms-2.6.2]) defines the operand stack as a sequence of
*values*, each occupying one or two *slots* of 32 bits.
Object references are one-slot values, so an `i32` is the natural Rust type - it requires no
boxing and is copyable without unsafe code.

Keeping references as `i32` also means:
- The stack, local-variable array, and heap can all be `Vec<i32>`,
  which are safe, allocation-efficient, and trivially serialisable for debugging.
- 0 maps cleanly to the JVM `null` reference.
- No pointer arithmetic or lifetime juggling is needed at this stage of the project.

The trade-off is that `i32` references are not *unforgeable* - any code that
can fabricate an integer can produce a seemingly valid reference.
This is acceptable because the only code that touches the heap is the trusted VM core, not
untrusted user code.
The garbage collector does not move objects, so a reference stays what it is for as long as its
object lives. A compacting collector would require changing this to indirect handles, so the
abstraction surface is deliberately kept thin.

---

## 2. Vtable stored as `OnceCell<IndexMap<String, Arc<JavaMethod>>>`

**Decision:** Each `JavaClass` holds its vtable in a `OnceCell<IndexMap<String, Arc<JavaMethod>>>`,
initialised lazily on first method lookup / vtable access.

**Reasoning:**

### Why `OnceCell` (lazy initialisation)?
Class files are loaded on demand, and the full class hierarchy needed to build a vtable may not
yet be available at the moment a class is first parsed.
`OnceCell` lets us defer construction until the first method lookup that
needs the table, at which point all super-classes and super-interfaces are guaranteed to be loaded.
There is no need for a separate "link" phase as in HotSpot.

### Why `IndexMap` (keyed by signature string)?
A vtable keyed by `(name, descriptor)` string has two advantages over a positional `Vec`:

1. **Interface default methods** - interfaces can contribute concrete methods to a class's vtable
   without requiring a fixed slot assignment agreed upon at compile time.
   A name-keyed map lets us overlay defaults from multiple interfaces without index conflicts.

2. **O(1) lookup** - `IndexMap` provides hash-map lookup speed while preserving insertion order,
   which simplifies debugging and makes the vtable deterministic across runs.

The text of a signature is not hashed for every call. An instruction asks the vtable once for
each class of object it is run on, and keeps the answer with the constant that names the
method ([architecture.md](architecture.md) §5.1).

The vtable is built by `lookup::build_vtable` following the priority order mandated by
[JVMS §5.4.5][jvms-5.4.5]:
1. Inherit the parent class's vtable.
2. Overlay interface default methods.
3. Insert (or override) the class's own non-abstract methods.

---

## 3. Object references are numbers of slots in a table, not raw pointers

**Decision:** A reference is the number of a slot in the heap's table (`vm/heap/table.rs`), and
the slot has where the object is. A reference is not a raw `*mut` pointer to its object.

**Reasoning:**
Raw pointers for references would require `unsafe` wherever a reference is used, throughout the
codebase, and any reference that outlived its object would be a use after free.
With a table between the two, the `unsafe` is in one place, the table itself, and the rest of
the VM has numbers. A reference that outlives its object by a VM bug finds an empty slot, or
another object once the number is given out again. Under `-XX:+GCStressAtSafepoints` no number
is given out twice, and it finds nothing.

What the table asks for in return is one rule: objects are freed by the sweep alone, with the
world stopped, and no function of the heap lends out an object for longer than it runs. So no
thread reads an object while it is freed ([object_layout.md](object_layout.md) §1).

A table that is indexed by the number was chosen over a map keyed by it: finding an object
takes two loads, where a concurrent hash map hashes the key and locks a part of itself for
every access. Generated code can do the same two loads.
The numbers start at 1, so that 0 is permanently reserved as the null reference.

The mark and sweep collector ([garbage_collection.md](garbage_collection.md)) takes dead objects
out of their slots and leaves the others where they are. Should objects ever have to move, only
what the slots point to would change, without requiring changes to any code that currently
holds an `i32` reference.

---

## 4. Native method dispatch: built-ins as Rust functions

**Decision:** JDK native methods are implemented in Rust as functions that take
and return values of Rust types. The VM's built-ins are declared with the
`builtin_natives!` macro (`system_native/dispatcher/builtin_natives.rs`), which
registers each one in `BUILTIN_NATIVE_TABLE` keyed by the class that declares the
method, its name and its descriptor. The value is a function of one type for all
built-ins (`BuiltinNative`): it reads the arguments out of the 32-bit chunks of the
call and calls the native. The first call of a native method finds it in that
registry and keeps it with the method. A method that is not there is looked for in
the loaded libraries with `dlsym`/`GetProcAddress`, and called as a JNI function
through `libffi`.

**Reasoning:**
Loading the JDK's *own* native libraries at runtime is impractical — they call
back into a full HotSpot-compatible `JNIEnv`, which would require the entire JNI
ABI before a single `println` could work. Implementing built-ins in Rust lets us
bootstrap the standard library by covering only the methods the tests actually
exercise, adding more incrementally. The types of a built-in are known when the VM
is compiled, so its call needs no `libffi`, which looks at the types of a function
each time it calls it: the compiler of Rust makes the code that reads the arguments.
Natives are the inner part of the atomic classes, of locks and of strings, so their
calls are frequent. `libffi` is for the functions whose types only the running
program has. The macro derives the types of each built-in from the same tokens as its
JVM descriptor (they cannot drift), and `validate_builtin_natives()` checks every
declaration against the real JDK bytecode at startup.

Polymorphic-signature intrinsics (`MethodHandle.invoke*`, `VarHandle.*`) are the
one exception: their descriptor varies per call site, so they have no C-name and
are dispatched by a small dedicated matcher (`dispatcher/polymorphic.rs`).

What the two kinds of native do not share is what a reference argument is.
Third-party native code gets JNI references: a `jobject` is an opaque token for
one local, global or weak global reference, which the VM resolves on every use
(`jni/handles.rs`, `jni/local_frames.rs`). That is how the VM knows which objects
native code still holds. A built-in is part of the VM and is written against the
heap, so it takes and returns the `i32` key of the object itself, and the frame
of the call keeps its arguments reachable while it runs.

---

## 5. Separate sub-crates for reusable components

**Decision:** Parsing and descriptor logic is factored into standalone published crates:
`jclassfile`, `jclassmodel`, `jdescriptor`, `jimage-rs`, and `jniname`.

**Reasoning:**
These components have well-defined, narrow responsibilities and clear public APIs that are
useful independently of a full JVM runtime.
Publishing them separately:
- Enforces clean boundaries - the main crate cannot silently depend on internal details of the
  parser.
- Allows the community to reuse e.g. `jclassfile` for tooling (disassemblers, linters, IDEs)
  without pulling in the entire VM.
- Gives the components their own versioning, so breaking changes in the parser do not force a
  major bump of the main crate.

---

## 6. Class files are consumed through a resolved model, not the raw parse tree

**Decision:** The VM depends on `jclassmodel` and does not use `jclassfile` directly.
`MethodArea` parses bytes into a `ParsedClass`, converts it into a `ClassModel`, and builds
`JavaClass` from that model.

**Reasoning:**
`jclassfile` mirrors [JVMS §4][jvms-4] faithfully: constant-pool entries hold `u16` indexes into
each other, attributes are an untyped list, and a name is only reachable by following an index to
a `Utf8` entry. That is the right shape for a parser and the wrong shape for a consumer.

---

## 7. One OS thread per Java thread; monitors as a side-table

**Decision:** Each Java platform thread is backed by one `std::thread`. Per-thread
runtime state lives in a `thread_local!` `JavaThread`; object monitors are kept in a
global `DashMap<i32, ObjectMonitor>` keyed by the object's heap reference, inflated
lazily, rather than embedded in the object header.

**Reasoning:**
Mapping one Java thread to one OS thread lets each thread run the existing interpreter
loop unchanged — the loop already owns its `StackFrames`, and making the `JNIEnv`,
pending exception, current `Thread`, and stack chain thread-local is all that per-thread
execution needs. The OS `ThreadId` then doubles as the identity of a monitor's owner, so no
separate thread-id scheme is required.

Keeping monitors in a side-table keyed by the `i32` reference (see decision #1) mirrors
HotSpot's lazily-inflated monitors and avoids widening every heap object with lock words;
because the collector never moves an object, the reference key is stable for the object's
lifetime, and the monitor of a dead object goes with it. The
monitor itself is a reentrant `parking_lot::Mutex` + `Condvar` tracking owner/recursion,
which gives `synchronized`, `wait`/`notify`, and `join` directly.

The shared runtime (`HEAP`, `CLASSES`, `METHOD_AREA`) is safe for any thread to use, so the
main correctness addition for lock-free code is a genuinely atomic compare-and-swap: one
instruction on the word of a field, static or not, or on the element of an array.

Stopping the world, for a garbage collection and to read the stack of another thread
(`Thread.getStackTrace`), uses a **cooperative safepoint** — the interpreter polls a
per-thread flag and stops itself — rather than OS-level thread suspension. Cooperative polling
keeps the mechanism portable and lets a thread read its *own* frames and collect its own roots (so no thread ever touches another's live stack). A thread blocked in a native never polls;
it declares itself *safe* before it blocks instead, with its roots and the places of its frames on
file, and is not waited for. Full details are in [threading.md](threading.md).

---

## 8. A release build is one unit of generated code

**Decision:** The release profile of `Cargo.toml` has `codegen-units = 1`. It has no
link-time optimization.

**Reasoning:**
By default a release build splits a crate into sixteen units, and compiles them at the same
time. A function is made a part of the function that calls it only inside its unit, unless it
is marked `#[inline]`. The interpreter loop is one function (`Engine::interpret`), and what it
calls is in many files: the handlers, the frame, the heap. With sixteen units a small
function of another unit stays a call. Which functions share a unit is the build's choice,
and it changes when code is added anywhere in the crate: the same loop then takes a few
machine instructions more or fewer for each bytecode, with no change of its own.

| What one unit gives | |
|---|---|
| the interpreter | 3% to 9% fewer machine instructions for the same work |
| a change of other code | no longer moves a function that the loop calls into another unit |
| the build | the crate is compiled by one thread: a release build takes longer |

Link-time optimization on top of it makes a part of the loop what is in another crate. It was
measured: it gives under 1% more, and is not turned on.

[jvms-2.6.2]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-2.html#jvms-2.6.2
[jvms-4]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-4.html
[jvms-5.4.5]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-5.html#jvms-5.4.5
