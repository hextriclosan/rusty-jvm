# Class Static Initialization

This document describes how `rusty-jvm` implements the class static initialization process ([JVMS §5.5][jvms-5.5]).

---

## Overview

Static initialization runs the `<clinit>` method of a class exactly once, before
the class is first actively used.  The implementation lives in
`src/vm/execution_engine/static_init.rs` (`StaticInit`) and uses a per-class
`ReentrantMutex<InitState>` to guarantee at-most-once execution even under
recursive or re-entrant calls.

---

## Initialization State Machine

Each `JavaClass` tracks its initialization state through three values defined in
`InnerState`:

```
NotInitialized  ──►  Initializing  ──►  Initialized
```

The state is stored inside a `ReentrantMutex<InitState>` so that re-entrant
calls on the same thread (which can happen when a `<clinit>` body itself
triggers another use of the same class) are detected and allowed to proceed
without deadlock.

A class that is `Initialized` stays so. It says so by itself, in a flag next to
the state (`JavaClass::is_initialized`), which the thread that initialized it
sets with the state in hand. So whoever asks for a class to be initialized that
is initialized already is told by one load, and takes no lock.

---

## Initialization Flow

```mermaid
flowchart TD
    ENTRY["StaticInit::initialize(class_name)\nor StaticInit::initialize_java_class(java_class)"]
    FLAG{"the class says it\nis initialized?"}
    LOCK["Acquire ReentrantMutex lock\non class InitState"]
    CHECK{InnerState?}
    DONE_ALREADY([return Ok - already done])
    DONE_RECURSIVE([return Ok - re-entrant call,\nlog trace and continue])
    SET_INIT["Set InnerState → Initializing"]
    SET_CONSTANTS["Set static fields that have\na ConstantValue attribute"]
    HAS_PARENT{has superclass?}
    INIT_PARENT["StaticInit::initialize_java_class(parent)\n(recursive - full flow)"]
    HAS_CLINIT{"&lt;clinit&gt;:()V\nexists?"}
    EXEC["Engine::execute(<clinit> StackFrame)"]
    SET_DONE["Set InnerState → Initialized,\nand the flag of the class"]
    RETURN([return Ok])

    ENTRY --> FLAG
    FLAG -- yes --> DONE_ALREADY
    FLAG -- "no, or not yet" --> LOCK
    LOCK --> CHECK
    CHECK -- Initialized --> DONE_ALREADY
    CHECK -- Initializing --> DONE_RECURSIVE
    CHECK -- NotInitialized --> SET_INIT
    SET_INIT --> SET_CONSTANTS --> HAS_PARENT
    HAS_PARENT -- yes --> INIT_PARENT --> HAS_CLINIT
    HAS_PARENT -- no --> HAS_CLINIT
    HAS_CLINIT -- yes --> EXEC --> SET_DONE
    HAS_CLINIT -- no --> SET_DONE
    SET_DONE --> RETURN
```

---

## Key Design Points

* **At-most-once execution** - the `Initialized` guard in the state machine
  ensures the `<clinit>` body runs exactly once per class, no matter how many
  threads or opcodes request initialization concurrently.

* **Re-entrancy safety** - `ReentrantMutex` allows the same OS thread to
  re-acquire the lock.  If `<clinit>` of class `A` references class `A` again
  (directly or transitively), the inner call sees `Initializing` and returns
  immediately, matching the permissive re-entrancy rule in [JVMS §5.5][jvms-5.5] step 3.

* **Constants before code** - a static field with a `ConstantValue` attribute is
  set to that value as soon as the class is marked `Initializing`: before the
  superclass is initialized and before `<clinit>` runs, as [JVMS §5.5][jvms-5.5]
  step 6 requires.  `javac` compiles no store into `<clinit>` for such a field,
  so this is the only place it gets its value.

* **Parent-first ordering** - the superclass chain is initialized depth-first
  before the subclass's own `<clinit>` runs, honoring [JVMS §5.5][jvms-5.5] step 7.

* **No `<clinit>` → no overhead** - if a class has no static initializer the
  state is still advanced to `Initialized`, and its flag set, so a further
  check is one load of the flag.

* **A static call that needs no look** - `invokestatic` keeps the method it
  calls once the class is `Initialized`, a state a class never leaves
  ([architecture.md](architecture.md) §5.1).  A call that finds the method kept
  does not take the lock.  While the class is `Initializing` nothing is kept:
  the thread that runs `<clinit>` goes through the lock each time, and so does
  every thread that has to wait for it.

* **A static field that needs no look** - `getstatic` and `putstatic` keep
  their field the same way, once the class that declares it is `Initialized`
  ([object_layout.md](object_layout.md) §4).  An instruction that finds its
  field kept reads or writes it at once.  The stores `<clinit>` itself makes
  find their field anew each time, as nothing is kept while it runs.

[jvms-5.5]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-5.html#jvms-5.5
