# Architecture of rusty-jvm

This document describes the internal architecture of `rusty-jvm` - a Java Virtual Machine
implemented from scratch in Rust, targeting the JVM Specification SE 25.

---

## 1. Top-Level Module Map

The VM is split into a set of tightly-scoped modules.
Each module owns exactly one piece of VM state and exposes a narrow, well-typed interface to the rest of the system.

```mermaid
graph TD
    CLI["CLI / lib.rs<br/>(Arguments, run())"]
    VM["vm/mod.rs<br/>(bootstrap & wiring)"]
    MA["method_area<br/>(class loading, vtable, kept call targets)"]
    HEAP["heap<br/>(object & array storage)"]
    EE["execution_engine<br/>(bytecode interpreter)"]
    STACK["stack<br/>(operand stack / frames)"]
    JIT["jit<br/>(the just-in-time compiler:<br/>counts calls and loop rounds,<br/>compiles a hot method)"]
    JNI["jni<br/>(JNI ABI bridge)"]
    SN["system_native<br/>(native method impls)"]
    PROPS["properties<br/>(system props / classpath)"]
    EXC["exception<br/>(exception creation & propagation)"]
    VALID["validation<br/>(bytecode pre-checks)"]

    CLI --> VM
    VM --> MA
    VM --> HEAP
    VM --> EE
    EE --> MA
    EE --> HEAP
    EE --> STACK
    STACK --> JIT
    VM --> JIT
    EE --> SN
    EE --> EXC
    SN --> JNI
    JNI --> HEAP
    JNI --> MA
    MA --> PROPS
    VM --> PROPS
    EE --> VALID
```

---

## 2. Class-Loading Pipeline

Classes are loaded on first reference (lazy loading) and cached forever in `CLASSES`
(`LoadedClasses` in `vm/method_area/loaded_classes.rs`). A class is found there in two ways:

| By | Where | Who asks |
|---|---|---|
| its name, the JVM internal one (`java/lang/String`) | a `DashMap` | an instruction that names a class for the first time, and the VM where it knows a class by its name |
| its id, a number given out to each class in turn | a table with the class at the place of its id (`ById` in `vm/method_area/by_id.rs`) | whoever has an object or a mirror: an object has the id of its class in its layout, and a mirror the id of the class it stands for |

A look by an id is an index, with no hash and no lock. The table is made of buckets, each
twice as large as the one before. A bucket is never moved, so a class is looked at where it
is, for as long as the VM runs.

```mermaid
sequenceDiagram
    participant EE as ExecutionEngine
    participant MA as MethodArea
    participant JI as JImage (JDK rt)
    participant FS as FileSystem (user .class)
    participant CL as CLASSES (cache)

    EE->>MA: load_class("com/example/Foo")
    MA->>CL: already cached?
    alt cached
        CL-->>MA: Arc<JavaClass>
    else not cached
        MA->>JI: find_resource("/java.base/com/example/Foo.class")
        alt found in JImage
            JI-->>MA: raw bytes
        else not in JImage
            MA->>FS: open("com/example/Foo.class")
            FS-->>MA: raw bytes
        end
        MA->>MA: parse (jclassmodel), build JavaClass
        MA->>CL: insert Arc<JavaClass>
        CL-->>MA: Arc<JavaClass>
    end
    MA-->>EE: Arc<JavaClass>
```

### 2.1 From bytes to `JavaClass`

Parsing is a two-stage pipeline provided by the [`jclassmodel`](../jclassmodel/) sub-crate:

1. `jclassmodel::parse(bytes)` returns a `ParsedClass` - the raw JVMS §4 structure, with
   constant-pool entries still referring to each other by `u16` index.
2. `ParsedClass::into_model(internal_name, external_name)` resolves those indexes into a
   `ClassModel`: names and descriptors as strings, methods keyed by name + descriptor, attributes
   grouped by kind, and `Code` with resolved exception handlers and line numbers.

`JavaClass::from_model` then wraps the `ClassModel` with the state the class file cannot
describe - static field values, the instance-field template, initialization state, and the lazy
vtable and field-offset caches. Bytecode operands that name a constant-pool entry (`getfield`,
`invokevirtual`, `ldc`, ...) are resolved through `jclassmodel`'s `ConstantPool`, which returns
already-resolved names and descriptors instead of further indexes. `getfield`, `putfield`,
the four `invoke` instructions and the instructions that name a class do that once for each
constant, and keep what they found ([object_layout.md](object_layout.md) §4, and §4.1 and
§5.1 below). `jclassfile` is a private dependency of `jclassmodel`, not a direct dependency
of the VM.

`ClassModel` does not have the annotations of the parameters of a method, nor the components
of a record, nor the dynamic constants (§4.2). The module `method_area/raw_attributes.rs`
reads them from the class file, for a class whose constant pool names the attribute
`RuntimeVisibleParameterAnnotations` or `Record`, or has a dynamic constant.
Annotations stay bytes: the JDK parses them itself, as it does those of the other annotations.

### 2.2 Class Static Initialization
Refer to the dedicated document [class_static_initialization.md](class_static_initialization.md).

### 2.3 A class that threads load at the same moment

A class is in `CLASSES` under its name and under its id, the number its instances have in
their header. Whatever thread finds a class there finds two things true of it:

- **It is complete.** It has its mirror, the `java.lang.Class` object of the class.
  `LoadedClasses::define` takes the id of the class, makes the mirror, gives it to the class,
  and puts the class in the table after that.
- **It is the one class of its name.** Reading and parsing are not done one thread at a
  time: two threads that find no class of a name each read the bytes and each build a
  `JavaClass`. One thread at a time is in `define`. The first has its class put in the table;
  the second finds that class there and goes on with it, and the `JavaClass` it built is
  dropped. So a class has one `JavaClass`, one mirror and one set of static fields, and is
  initialized once (§2.2).

```mermaid
sequenceDiagram
    participant A as Thread A
    participant B as Thread B
    participant D as define<br/>(one thread at a time)
    participant T as CLASSES

    par no Foo in the table
        A->>A: read, parse, build JavaClass (a)
    and
        B->>B: read, parse, build JavaClass (b)
    end
    A->>D: define(a)
    B->>D: define(b), waits
    D->>T: Foo?
    T-->>D: none
    D->>D: take an id, make the mirror, give it to (a)
    D->>T: put (a) by its id, then by its name
    D-->>A: (a)
    D->>T: Foo?
    T-->>D: (a)
    D-->>B: (a), and (b) is dropped
```

An array class goes the same way, after the class of its elements and after the array
classes between that one and it, from the innermost out: each has its mirror when the next,
whose mirror refers to it as its component type, is made. `java/lang/Object` and
`java/lang/Class` are the two that are in the table before they have their mirrors, as the
VM starts and one thread runs: a mirror is an instance of the second, which is a subclass of
the first.

### 2.4 A class by its name: `Class.forName`

`Class.forName` takes the name of a class with dots between its parts, or the name of a
class of arrays as `Class.getName` gives it: `[I`, `[[D`, `[Ljava.lang.String;`. Its native
(`for_name0` in `vm/system_native/class.rs`) tells first what the name is the name of, as the
native of the JDK does, and goes by that:

| The name | How its class is found |
|---|---|
| of a class or an interface: `java.lang.String` | by the class loader (`ClassLoader.loadClass`), or by the VM itself where the loader is null. It is initialized if the caller asks for that. |
| of a class of arrays of primitives: `[I`, `[[D` | the VM has it, or makes it. No loader is asked. |
| of a class of arrays of objects: `[Ljava.lang.String;` | the loader finds the class of the elements, and the VM makes the class of arrays (§2.3). A loader loads no class of arrays by itself. The class of the elements is not initialized. |
| none of these | no class is looked for |

```mermaid
flowchart TD
    N["Class.forName(name, initialize, loader)"] --> S{"a slash in the name?"}
    S -- yes --> X1["ClassNotFoundException<br/>the name as it is"]
    S -- no --> D["dots to slashes"]
    D --> W{"what is it the name of?"}
    W -- "nothing: [, [X, [Lfoo, int[], 256 dimensions" --> X2["ClassNotFoundException<br/>the name with slashes"]
    W -- "a class" --> L["the loader loads it,<br/>or the VM where there is none"]
    W -- "arrays of primitives" --> A["the class of arrays"]
    W -- "arrays of objects" --> E["the loader loads the class<br/>of the elements"]
    E --> A
    L -- "not found" --> X3["ClassNotFoundException"]
    E -- "not found" --> X3
    L -- "the loader throws" --> X4["the exception of the loader"]
    E -- "the loader throws" --> X4
    L --> I["initialize it, if asked"]
```

What a loader throws goes to the caller of `Class.forName` as it is, of whatever class it is.
A loader that does not find a class throws a `ClassNotFoundException` of its own, which names
the class that it was to load, with dots: `no.such.Class` for `[Lno.such.Class;`. Where there
is no loader, or where it returns null or a class of another name, the VM throws the
`ClassNotFoundException`. It has the name that the VM was asked for, with slashes:
`[Lno/such/Class;`.

No class is found by the name of a primitive type, `int`. The VM has the classes of the primitive
types by those names, for itself. A class in no package can be called `I`, as the descriptor of
`int`: the descriptor of that class is `LI;`, and the VM turns a descriptor into the name of a
class before it looks for the class (`name_of_type`).

### 2.5 Which class loader finds a class

A class that is not loaded is looked for in the modules of the JDK first. Any other class comes
from a class loader. That is the loader that defined the class which names the new one (JVMS §5.3):
the program of a launcher in a JAR is where only the loader of the launcher finds it.

Whoever asks the VM for a class gives only its name. The loader comes from where the thread is
(`vm/method_area/asking_loader.rs`):

| Who asks | The loader |
|---|---|
| an instruction | that of the class of the newest frame, whose method has the instruction |
| a native method of the JDK | that of the newest frame whose class has a loader object: the classes of the bootstrap loader have none |
| the VM, for the superclass and the interfaces of a class that a loader defines | that loader. They are loaded before the class is in the table, as whoever uses it later may be of another loader |
| the VM, for the types of a field, a method or a record component that reflection gives | that of the class that declares it |
| none of them has a loader | the system class loader |

A loader runs Java, which asks for other classes. What the VM said for its own question does not
count there: the thread keeps with it how many runs of Java it was in.

A class of a module of the JDK that the VM found itself has the loader of that module, which its
`Module` names: none for `java.base`, the platform class loader for `java.sql`, and the system class
loader for `jdk.compiler`. If such a loader is asked for the class, it is the same one. So all
classes of a package have one loader, as access between them needs.

A class is in the unnamed module of its loader, if it is in no module of the JDK. A class of arrays
has the loader of its elements.

---

## 3. Heap Memory Model

The heap is represented by a `Heap` wrapper whose backing storage is `objects: Table<Block>`:
a table with a slot for every reference, in which an object is found by counting, with no hash and no lock.
Every object reference in the VM is a plain `i32` (matching the JVM operand-stack word size).
References start at 1; 0 is the JVM null.

```mermaid
classDiagram
    class Heap {
        -objects: Table~Block~
        -ref_by_stringvalue: DashMap~String,i32~
        +create_instance(JavaInstance) i32
        +create_array(type_name, len) i32
        +create_array_of(ArrayType, len) i32
        +get_object_field_value(objectref, class, field) Result~Vec~i32~~
        +set_object_field_value(objectref, class, field, value)
        +get_array_value(arrayref, index) Result~Vec~i32~~
        +set_array_value(arrayref, index, value)
    }

    class Block {
        -where the object is
        +value() HeapValue
    }

    class HeapValue {
        <<enum, lent>>
        Object(&JavaInstance)
        Arr(&Array)
    }

    class JavaInstance {
        -layout: Layout of its class
        -words: header, then a word for every field
    }

    class Layout {
        -kind: an instance
        -klass_id: usize
        -classes: class → field → word and kind
        -references: words that hold a reference
    }

    class Array {
        -of: ArrayType of its type
        -words: its elements, one after the other
    }

    class ArrayType {
        -kind: an array
        -name: &str
        -element_bytes: usize
        -references: bool
        -of_elements: ArrayType, if they are arrays
        -taken: class of an object → whether it is taken as an element
    }

    Heap "1" *-- "N" Block
    Block ..> HeapValue : lends
    HeapValue --> JavaInstance
    HeapValue --> Array
    JavaInstance "N" --> "1" Layout
    Array "N" --> "1" ArrayType
```

A slot of the table is one pointer, to the object, which is one block of memory. The object
tells what it is itself: what describes it comes first in it, its `Layout` or its `ArrayType`,
and that says first whether it describes an instance or an array. The heap lends an object as
what it is, a `HeapValue`, for as long as one of its functions runs.

An instance is a block of 64-bit words, a header and then a word for every field; which field
is in which word is in the `Layout` of its class, once for all its instances. An array is its
elements in words of the same kind, and what its type says of them is in the `ArrayType`,
once for all arrays of the type. Fields and elements are atomics: they are read, written and
compared and swapped with no lock of their own.
See [object_layout.md](object_layout.md) for the whole of it.

Every object has a size in bytes, the one it would have on HotSpot, and the heap counts what its
objects take against a capacity. When the heap is full, a stop-the-world mark and sweep collector
takes the objects nothing can reach off it; `-Xms` sets what the heap starts with, and `-Xmx`
the most it may ever hold.
See [garbage_collection.md](garbage_collection.md) for the full design.

---

## 4. Bytecode Execution Loop

The interpreter is a single `while` loop over a `StackFrames` stack (`Engine::interpret`).
Each turn of it is one step of a run: one instruction of the newest frame, by the handler of
its opcode family. Method calls push a new frame; returns pop it.

A step is a function of its own, `Run::step` (`vm/execution_engine/engine.rs`), with what is
done before an instruction and after it. The loop calls it, and whoever else has an
instruction to do calls the same function, and so does the same:

| When | What a step does |
|---|---|
| before the instruction | forgets what VM code held in flight for the last instruction |
| | counts the instruction, and at every 4,096th polls: the thread stops here if it was asked to, and the collector runs if it is due |
| | notes in the frame the pc of the instruction, which an exception is located by, and forgets the call site that the frame saved for its last call |
| the instruction | runs the handler, which is part of the function for all families but two |
| after it | an error that is a Java exception is thrown at the instruction, and the frames of the run get their turn to handle it (§4.4); any other error ends the run |

The loop is a function of its own, and what the thread holds in flight is handed to it by
whoever starts the run: nothing of the thread's own state is looked up in the loop function.
A `Run` owns nothing that has to be given back: it is a count, a flag and a reference, and
the loop has them in registers. The value that the last frame returns, and the span of an
instruction that somebody traces, belong to whoever starts the run and are handed to each
step.

An instruction is traced by an event of the level `trace` in its handler, which `RUST_LOG`
turns on. Only a build with debug assertions has these events. A build without them, which
is what `cargo build --release` makes, leaves them out (`Cargo.toml`): the interpreter then
asks nothing about the log at an instruction.

Two things that an instruction does to a frame are told to the just-in-time compiler, by the
door of its folder (`vm/jit/mod.rs`): a frame that starts is a call of its method
(`StackFrames::new_frame`), and a branch that goes backward is a round of a loop
(`StackFrame::advance_pc`). Each adds one to the count that the method keeps,
and a method whose count gets to the threshold is hot. With `-Xint` each is the test of
one flag. [jit.md](jit.md) has the design and the plan.

A method that gets hot is compiled. Its code is cut into blocks (`vm/jit/blocks.rs`): the
runs of instructions that are entered at their first one only, the instructions where the
loop can enter compiled code, and the depth of the operand stack at every instruction. The
walk over the instructions that this goes by, and that the map of the reference locals goes
by ([garbage_collection.md](garbage_collection.md)), is in one place: `Instructions` and
`go_on_from` in `vm/execution_engine/bytecode.rs`. Then the blocks become one function of
machine code (`vm/jit/translate/`), which the method keeps.

A run with the compiler on has a loop of its own (`runtime::run` in `vm/jit/runtime.rs`,
which `Engine::interpret_and_enter_code` starts). It works on the same frames:

| Where the newest frame is | What the loop does |
|---|---|
| at a way in, and its method has code | enters the code, which runs until it leaves: a frame is on top that the code does not run, as that of a method with no code |
| anywhere else | interprets up to the next such place: one instruction by `Run::step_out_of_line`, and the rest, if there is more, by one call of `Run::steps_until` |

`Run::steps_until` is a loop of `Run::step`, as the loop of the interpreter is. It looks at
the frame on top only after an instruction that can go elsewhere: a branch, a call, a return,
a throw. So code that is not compiled costs about a tenth more with the compiler on than
without it, which is what the count of its calls and of its loop rounds takes.

A frame notes by itself when it is at a way in: when it starts, when a call returned to it,
when it caught an exception, and, with the compiler on, when a branch of it went backward.
The loop asks for the code of a method only there.

The code does by itself the instructions that work on the slots of the frame alone: the
constants, the loads and the stores of a local, the instructions of the operand stack,
arithmetic and the conversions. It reads and writes the slots where they lie. Where an
instruction has a check that fails, as a division by zero, the code leaves with the frame as
it was before the instruction, and the interpreter does the instruction and throws.

For `getfield` and `putfield` of a field that the interpreter has found, the code reads and
writes the word of the field where it is, and calls nothing. It goes from the reference to
the word as the heap goes ([object_layout.md](object_layout.md) §1): the slot of the
reference, the object, and what describes the object, which has to be an instance
with that word. The word is read and written in one step that no other thread gets into,
as the interpreter does it. For a null reference, and for any other that the heap would fail
for, the code leaves, as for a check that fails. A field that is not found when the method
is compiled goes by the handler.

The array loads, the array stores but `aastore`, and `arraylength` go the same way to the
array, and read or write the element where it is. The code has the null check and the check
of the index, and asks the array whether its elements are of the size that the instruction
takes, and for an element of two bytes of its sign. It leaves where one of these fails, so
that the interpreter does the instruction, and throws the exception with its message.
`aastore` stays with the handler, which asks whether what it stores fits the array.

`new` of a class that is initialized calls `runtime::instance_if_there_is_room` with the layout
that the interpreter keeps for the class. The function makes the instance and returns the
reference to it, and looks at no frame. If the heap has no room, the code calls
`runtime::new_instance`, which writes to the frame where the method is, as the heap is
collected to make room. Where there is no room then either, the code leaves, and the interpreter
throws the `OutOfMemoryError`.

`checkcast` and `instanceof` go by the class that the interpreter keeps for their constant. The
interpreter keeps with it each answer that it found: whether an object of a class is one of
that class. Compiled code looks into a table of 32 answers beside them (`Answers` in
`method_area/class_refs.rs`), by the address of what describes the object, which is one for
each class. A place has that address, with the answer in its last bit. If the place has another
class, the code calls `runtime::cast`, which looks the answer up by the class of the object and
writes the place. Where no answer is kept yet, and where an object cannot be cast, the code leaves, and the
interpreter finds the answer and keeps it, or throws the `ClassCastException`.

`invokestatic` and `invokespecial` of a method that the interpreter keeps for their constant
call `runtime::call_static` and `runtime::call_special`. The function makes the frame of the
method as the handler makes it, with the arguments in its locals. If the method has code, the
function calls that code on the machine stack, and the code runs until it leaves: at its
return, as a rule. The caller goes on if its frame is on top again, at the instruction after
the call. If not, the caller leaves too, and the loop goes on from the frames: a method with
no code is interpreted, and an exception is at its handler. A native method, a
`synchronized` one and a method that the interpreter has not found yet are called by the
handler.

`invokevirtual` and `invokeinterface` by a constant that the interpreter has read call
`runtime::call_virtual` and `runtime::call_interface`. The function takes the method that
the interpreter keeps for the constant and the class of the object (§5.1), and makes the
call in the same way. Where the object is null, where the instruction has not met an object
of its class, and where the method is a native one or a `synchronized` one, the function
has the handler make the call: the handler throws the `NullPointerException`, or finds the
method and keeps it.

A return calls `runtime::return_`, which has the handler of the returns pop the frame, and
the code leaves. The value goes to the operand stack of the frame that made the call. If
code made that call, its function finds the frame of the caller on top again, and the
caller goes on.

A static field that the interpreter keeps for the class of the method is read and written by
the code where it is: its value is one word at a place that stays (`FieldValue::word_at`).
The code does that in one step that no other thread gets into, as the interpreter does, so
that a `volatile` field is what it has to be. The interpreter keeps a static field once the
class that declares it is initialized. Until then `getstatic` and `putstatic` go by the
handler, which initializes the class at the moment it has to be.
Comparisons, branches and switches are machine code as well, and so are `iinc` and the forms
of an instruction that take a local by two bytes. A branch that does not go forward polls:
it looks at the flag that asks its thread to stop and at the flag of an overfull heap, and
calls the VM when one is set ([threading.md](threading.md) §4). Every other instruction it does
by the same `Run::step`, so a poll, an exception and a stack trace are what they are in the
interpreter. While the code runs its own instructions, the frame does not have its pc and
the depth of its operand stack: the code knows both for every instruction, and hands them
to the VM with each call, which writes them to the frame first.

```mermaid
flowchart TD
    START([Engine::execute]) --> PUSH[Push initial StackFrame]
    PUSH --> LOOP{stack_frames empty?}
    LOOP -- "no: Run::step" --> READ["Poll if the count is up,<br/>read bytecode at PC"]
    READ --> DISPATCH{opcode range}
    DISPATCH -- 0-20 constants --> CONST[ops_constant_processor]
    DISPATCH -- 21-53 loads --> LOAD[ops_load_processor]
    DISPATCH -- 54-86 stores --> STORE[ops_store_processor]
    DISPATCH -- 87-95 stack ops --> STACKOP[ops_stack_processor]
    DISPATCH -- 96-131 math --> MATH[ops_math_processor]
    DISPATCH -- 133-147 conversions --> CONV[ops_conversion_processor]
    DISPATCH -- 148-166 comparisons --> CMP[ops_comparison_processor]
    DISPATCH -- 167-177 control --> CTRL[ops_control_processor]
    DISPATCH -- 178-195 references --> REF[ops_reference_processor]
    DISPATCH -- 196-201 extended --> EXT[ops_extended_processor]
    CONST & LOAD & STORE & STACKOP & MATH & CONV & CMP & CTRL & REF & EXT --> LOOP
    LOOP -- yes --> DONE([return last_value])
```

### 4.1 The class an instruction names, found once

`new`, `anewarray`, `multianewarray`, `checkcast` and `instanceof` name a class by a constant
of their class. They read the name out of the pool the first time one of them runs, and never
again. It is kept by the index of the constant in the `ClassRefs` of the class
(`vm/method_area/class_refs.rs`), with what each of them then found for it. A frame has the
`ClassRefs` of its method's class at hand, as it has the `MethodRefs` (§5.1).

| Instruction | What is kept for the constant | What a later run still does |
|---|---|---|
| `new` | the `Layout` of the instances, once the class is initialized | makes the instance |
| `anewarray` | the `ArrayType` of the arrays of the class | makes the array |
| `multianewarray` | the `ArrayType` the constant names | makes the arrays, level by level |
| `checkcast`, `instanceof` | the answer, for every class of object the instruction was run on | asks the heap for the class of the object |

```mermaid
flowchart LR
    N["new #7"] & A["anewarray #7"] & C["checkcast #7<br/>instanceof #7"] --> R7["ClassRef of constant 7<br/>java/lang/String"]
    R7 --> L["Layout of String"]
    R7 --> T["ArrayType<br/>[Ljava/lang/String;"]
    R7 --> Y["String: yes<br/>Integer: no"]
    M["multianewarray #9, 2"] --> R9["ClassRef of constant 9<br/>[[I"]
    R9 --> T2["ArrayType [[I"]
    T2 -- "of its elements" --> T1["ArrayType [I"]

    classDef kept fill:#dff3e4,stroke:#1e8449,color:#000
    class L,T,Y,T2,T1 kept
```

There is one `ArrayType` for all the arrays of a type ([object_layout.md](object_layout.md)
§5). The type of an array of arrays keeps the type of its elements, so `multianewarray` goes
from each level to the next without a name. `newarray` names its type by a number, and the
types of arrays of primitives are there beforehand.

A cast is answered by the `ClassKey` of the object (§5.1): the first two classes of objects
an instruction is run on have their answer in the constant itself, and the later ones in a
map of its own (`ByClass` in `vm/heap/by_class.rs`). `aastore` has no constant to keep an
answer with: what an array takes as an element is kept in the same way with the `ArrayType`
of the array ([object_layout.md](object_layout.md) §5).

### 4.2 The constant an instruction loads, found once

`ldc`, `ldc_w` and `ldc2_w` push a constant of their class: a number, a string, a class, a
method type, a method handle, or a dynamic constant, which a bootstrap method computes. What
a constant loads is the same every time: a number is its bits, and each of the others is one
object for as long as the VM runs. So it is found the first time an instruction loads it,
and kept by the index of the constant in the `ConstantRefs` of the class
(`vm/method_area/constant_refs.rs`). A later run of any instruction of the class that loads
it reads it there.

```mermaid
flowchart LR
    I["ldc #12"] --> K{"kept for<br/>constant 12?"}
    K -- yes --> P["push it"]
    K -- "no: the first load" --> R["LdcResolutionManager:<br/>the string is interned,<br/>the class gets its mirror,<br/>the method type is made"]
    R --> H["held there for good,<br/>a root of the collector"]
    H --> S["kept in ConstantRefs,<br/>constant 12"]
    S --> P
```

| A constant | What is kept |
|---|---|
| an `int`, a `float` | its 32 bits |
| a string, a class, a method type, a method handle | the reference to the object |
| a `long`, a `double` | its 64 bits |
| a dynamic constant | what its descriptor tells: a reference, 32 bits or 64 bits |

Only a constant of these kinds has a place in the table, so the table is as large as what a
class can load, and not as large as its constant pool.

Two threads may load a constant for the first time at once, each with an object of its own
for it. The resolution manager keeps the first one, and both threads go on with that one.
So a constant is one object for every thread, and the object that an instruction keeps is
one that the collector is told of.

#### Dynamic constants

A dynamic constant (JVMS §4.4.10) names a bootstrap method, with static arguments, a name and
a type. Its value is what the method returns. `javac` writes such constants for a `switch`
that has a constant of an enum beside its patterns, and the JDK writes them in classes that
it makes at run time.

```mermaid
flowchart LR
    L["the first load"] --> A["the arguments:<br/>an Object[]"]
    A -- "an argument that is<br/>a dynamic constant" --> L
    A --> J["MethodHandleNatives<br/>.linkDynamicConstant:<br/>the JDK calls the method"]
    J -- "a value" --> U["a primitive type:<br/>out of its box"]
    U --> H["held as any other constant"]
    J -- "a LinkageError" --> F["held as the failure<br/>of the constant"]
```

The module `vm/execution_engine/dynamic_constant.rs` does that. An `invokedynamic` makes the
static arguments of its bootstrap method with the same function. The method runs once for a
constant. If it fails, each later load throws the same error object and does not call it
again. The JDK makes a `BootstrapMethodError` of an exception, so that is a `LinkageError`
too. An error of another kind, as a `StackOverflowError` of a constant that has itself among
its arguments, is not held.

`jclassmodel` has no entry for a dynamic constant. `raw_attributes.rs` reads them from the
class file, with what they name in the attribute `BootstrapMethods`.

### 4.3 Where a switch goes on

A `switch` of Java is one of two instructions. Each has, in the code of its method and after
its opcode, where to go on for each key: a number of bytes from the instruction. The
instruction reads only what it needs for its key, where it is in the code
(`table_switch_offset` and `lookup_switch_offset` in `vm/execution_engine/bytecode.rs`).
Nothing is copied out of the code and nothing is kept.

| Instruction | The compiler makes it for | In the code | What a run reads |
|---|---|---|---|
| `tableswitch` | keys next to each other | a default, the lowest key, the highest key, and an offset for each key from the lowest to the highest | the two keys, and the one offset at the place of the key |
| `lookupswitch` | keys far from each other | a default, the number of pairs, and the pairs of a key and an offset, in the order of the keys | the key of the middle pair of what is left, until the key is found or nothing is left |

```mermaid
flowchart LR
    K["the key, popped off<br/>the operand stack"] --> W{"which<br/>instruction?"}
    W -- tableswitch --> R{"lowest ≤ key ≤ highest?"}
    R -- yes --> T["the offset at place<br/>key - lowest"]
    R -- no --> D["the default"]
    W -- lookupswitch --> H["halve the pairs<br/>by their keys"]
    H -- "a pair has the key" --> P["the offset of the pair"]
    H -- "none has it" --> D
    T & P & D --> G["pc = pc of the instruction + offset"]
```

An offset is a number of four bytes. A method has up to 65,535 bytes of code, so a case can
be further from its switch than a number of two bytes tells.

### 4.4 Where an exception goes on

A method has a table of its handlers (`ExceptionTable` in `vm/stack/stack_frame.rs`). An
entry is for the instructions from one pc to another, for a class of exceptions or for every
exception (a `finally`), and it has the pc of its handler. An exception goes to the first
entry that is for the instruction that threw and that catches the class of the exception
(JVMS §2.10). If the method has none, its frame is left and the method that called it is
asked, at the pc of the call.

```mermaid
flowchart TD
    T["an exception is thrown"] --> F{"a frame left<br/>in this run?"}
    F -- no --> U["the run ends with the exception:<br/>whoever started it goes on with it"]
    F -- yes --> E{"the next entry of its table<br/>that is for the instruction"}
    E -- "none left" --> P["leave the frame,<br/>release its monitor"]
    P --> F
    E -- "for every exception" --> H["pc = the handler of the entry,<br/>the operand stack = the exception alone"]
    E -- "for a class" --> K{"an answer kept for<br/>the class of the exception?"}
    K -- "caught" --> H
    K -- "not caught" --> E
    K -- "none: the first exception<br/>of its class at this entry" --> N["compare the names of the classes,<br/>keep the answer with the entry"]
    N --> K
```

Whether an entry catches an exception is what the class of the exception tells, and it tells
the same every time. So the names of the classes are compared once for an entry and a class
of exceptions, and the answer is kept with the entry, by the `ClassKey` of the exception, as
the answer of a cast is kept (§4.1). The name of the class of an exception is read only for
that first time. A table keeps answers from the first exception that comes to one of its
entries for a class: most methods never see one.

| Who throws | How |
|---|---|
| `athrow` | the object on the operand stack |
| an instruction that fails: a null object, an index outside an array, a division by zero, a cast, a store into an array | the VM makes the exception by its constructor, and throws it at the instruction |
| a native method | it leaves the exception pending for its thread; the call throws it when the native returns |
| a run of the interpreter inside another one (a class initializer, Java code that a native called) that no frame of its own caught the exception in | the exception comes back as the error of that run, and is thrown at the instruction that started the run |

The pc of a handler is a number of 16 bits without a sign: a handler can be anywhere in the
65,535 bytes that a method can have.

---

## 5. Method Dispatch

### 5.1 What an instruction calls, found once

An `invoke` instruction names its method by a constant of its class: the name of a class, the
name of a method, and its descriptor. It reads them out of the pool the first time it runs,
and never again. What it read is kept by the index of the constant in the `MethodRefs` of the
class (`vm/method_area/method_refs.rs`), with what was then found for it, where every later
run of any instruction of the class that means the same method looks it up. A frame has the
`MethodRefs` of its method's class at hand.

| Instruction | What is kept for the constant | What a later run still does |
|---|---|---|
| `invokestatic` | the method, once its class is initialized | nothing: the class needs no look |
| `invokespecial` | the method | looks whether the object is null: such a call throws |
| `invokevirtual`, `invokeinterface` | the method of every class of object the instruction was run on | asks the heap for the class of the object |

```mermaid
flowchart TD
    I["invokevirtual / invokeinterface<br/>constant 23"] --> READ{"constant 23<br/>read before?"}
    READ -- no --> POOL["read class, name and descriptor<br/>out of the pool, and keep them"]
    POOL --> KEY
    READ -- yes --> KEY["the class of the object<br/>HEAP.class_key(reference)"]
    KEY --> KEPT{"a method kept<br/>for that class?"}
    KEPT -- "one of the first two classes" --> HAND["at hand:<br/>no lock, nothing hashed"]
    KEPT -- "a later class" --> MAP["in a map by class:<br/>a lock and a hash"]
    KEPT -- no --> VTABLE["by the name of the class:<br/>its vtable, §5.2"]
    VTABLE --> KEEP["keep it for the class"]
    HAND & MAP & KEEP --> FRAME["new StackFrame<br/>of the method"]
```

The class of an object is told by a `ClassKey`: the address of what describes the object, which
is the `Layout` of the class of an instance, or the type of an array. An object begins with it, so it
is at hand with the object, where the name of the class is a text to copy and to hash.

Nearly every instruction is run on objects of one class or of two, and finds their methods in
the constant itself. An instruction that is run on objects of many classes, as
`key.hashCode()` in `HashMap` is, finds the methods of the later ones in a map of its own.

With the names, the constant keeps what its descriptor says of the arguments: how many
chunks of the operand stack they take, and which of the chunks hold a reference. A call of a
method of a polymorphic signature, `MethodHandle.invokeExact` for one, goes by the second: the
method has no descriptor that tells, only the constant that calls it has the types of the
call. The VM holds the arguments that are objects by it while the call gets to its method,
and reads no descriptor for a call.

What is found once stays true: no class is ever unloaded, and none comes by other methods.
A static method is the one thing that is not kept at once. The call has the class of the
method initialized first ([class_static_initialization.md](class_static_initialization.md)),
and a thread that calls while another thread runs the initializer waits for it to end. So the
method is kept only when the class is initialized, and a call that finds it kept has nothing
to wait for.

### 5.2 The vtable

Each `JavaClass` holds a lazily-initialized vtable: a `OnceCell<IndexMap<String, Arc<JavaMethod>>>`.
The vtable is built by `lookup::build_vtable` and cached by `JavaClass::vtable()`, following the order mandated by [JVMS §5.4.5][jvms-5.4.5]:
parent vtable → interface default methods → own concrete methods.

```mermaid
flowchart TD
    INVOKE["a class the instruction has not met<br/>(§5.1)"] --> LOOKUP[lookup_instance_method\nclass_name + method_sig]
    LOOKUP --> VTABLE{vtable initialised?}
    VTABLE -- no --> BUILD[lookup::build_vtable:\n1. inherit parent vtable\n2. overlay interface defaults\n3. insert own methods]
    BUILD --> STORE_VT[store in OnceCell]
    STORE_VT --> HIT
    VTABLE -- yes --> HIT["O(1) IndexMap lookup"]
    HIT --> METHOD[Arc~JavaMethod~]
    METHOD --> FRAME[Push new StackFrame\nwith method bytecode]
    FRAME --> EE[continue execution loop]
```

Where no class has a method for a signature, the class gets the method of its interfaces
(`lookup::method_of_the_most_specific_interface`, JVMS §5.4.3.3). An interface that declares
the method is one of the most specific if no interface below it declares the method too.

| Of the most specific interfaces | The class gets |
|---|---|
| one has the method with code: a default | that default, wherever the class names the interface |
| none has it with code | a method with no code, which no call can run |
| two or more have it with code | the first of them, in the order that the class names its interfaces |

So the default of an interface goes before the declaration that it implements: a class that
implements `Provider`, which only has the declaration from the interface above it, and
`SelfChecked`, which is below that same interface and gives the default, runs the default.

### 5.3 The frame of a call

A call pushes a `StackFrame` (`vm/stack/stack_frame.rs`) on the `StackFrames` of the run, and
a return pops it. A frame has little of its own:

| A frame has | |
|---|---|
| `method` | a reference to the `FrameMethod` of its method |
| `pc`, `bci`, `ex_pc` | where it is in the instructions of the method |
| its monitors | the one of a `synchronized` method, and those of its `monitorenter`s |
| `slots` | where its locals are, and after them its operand stack: a part of the slots of the thread |
| a note | that it is at a way in to the compiled code of its method (§4), for the loop of a run with the just-in-time compiler on |

What the frames of a method have in common is in the `FrameMethod` of the method: its name
and the name of its class, its bytecode, line numbers and exception table, how many locals and
slots of operand stack a frame of it takes, which of the locals hold a reference at each
instruction ([garbage_collection.md](garbage_collection.md)), the `Refs` of its class
(§5.1), and what the just-in-time compiler keeps for the method: its count, and its code once
it has any. It is made when the method is first called and is never dropped, as no class is ever
unloaded. So a frame refers to it, and neither copies anything of it nor counts itself among
those that hold it.

```mermaid
flowchart LR
    subgraph SEG["StackFrames: a segment of a thread's Java stack"]
        direction TB
        F2["StackFrame of add()<br/>pc, monitors"]
        F1["StackFrame of main()<br/>pc, monitors"]
    end
    subgraph SL["SlotStack: the slots of the thread"]
        direction TB
        S2["of add():<br/>locals | operand stack"]
        S1["of main():<br/>locals | operand stack"]
    end
    F2 --> S2
    F1 --> S1
    F2 -. refers to .-> M2["FrameMethod of add()<br/>bytecode, line numbers,<br/>exception table, sizes, Refs"]
    F1 -. refers to .-> M1["FrameMethod of main()"]
```

The slots of all frames of a thread are in one piece of memory (`vm/stack/slot_stack.rs`), as
large as the Java stack of the thread, of which the system gives a page when a slot of it is first
written. The frame of a call has its slots where the arguments are on the operand stack of the
caller, so the arguments are its first locals where they are, and a call allocates nothing:

```text
 caller:  | locals | operand stack ... arguments |
 callee:                              | locals ................. | operand stack ... |
```

The other locals are cleared: a reference that the frame before left there would be a root for an
object that nobody holds. The operand stack is not, as nobody looks above its top. A frame has
slots in a piece of its own only where the thread has no room for them: past 64 MB of Java stack,
and while a `StackOverflowError` is raised, which may go past the limit.

The frames of a thread are in one piece of memory too (`vm/stack/frame_stack.rs`), one after the
other: a call puts its frame after the newest one, and a return takes it away, each by moving one
pointer. There is room for the smallest frames that fill the Java stack, and for 4,096 more, for the
Java that runs while a `StackOverflowError` is made. The layout of a frame is fixed
(`#[repr(C)]`), for the code of the just-in-time compiler.

**A run of the interpreter has a segment of its own** (`Engine::execute`). The loop of a
thread is one run, and the VM starts more of them inside it: for a class initializer, for a
method that reflection calls before `java.lang.invoke` is in use, for the method of an access
through a var handle, for a callback of native code. The segment is a few numbers: where its frames
and their slots start, right after those of the run below, and where the Java stack ends. So a
run allocates nothing either (`StackFrames::new_segment`).

```text
 frames:  | run of main | run of a class initializer |            room            |
 slots:   | run of main | run of a class initializer |            room            |
```

**How full the Java stack is** nobody counts. A frame takes of it what it takes of the two pieces of
memory: eleven words, and a word for each slot that it does not share with its caller. So the place
of the next frame and the end of the slots of the newest one, added up, tell how far up the stack is
(`thread_stack::place_on_stack`), and a frame that would get past the end raises the
`StackOverflowError`.

A run that ends with an error leaves frames on its segment. They are popped, with their
monitors released, before the next run starts there.

```mermaid
flowchart TD
    INV["an invoke instruction,<br/>its method found (§5.1)"] --> ROOM{"room on the thread's<br/>Java stack?"}
    ROOM -- no --> SOE["StackOverflowError"]
    ROOM -- yes --> LOCALS["the arguments on the operand stack<br/>of the caller are the first locals,<br/>tagged as references by the<br/>descriptor of the method.<br/>The other locals are cleared"]
    LOCALS --> MON["enter the monitor of a<br/>synchronized method"]
    MON --> RUN["run its instructions"]
    RUN --> RET["return: the value goes on the<br/>operand stack of the caller's frame"]
```

- **The arguments** stay where they are, and are the first locals of the new frame
  (`StackFrames::new_frame_of_a_call`). The descriptor of the method says which of them are
  references. The handlers of the four `invoke`
  instructions and the code of the just-in-time compiler make a call by one function,
  `invoker::invoke_from_the_stack`.
- **A native method** gets a frame as well, with its arguments for locals and no operand
  stack: the frame is what shows the method in a stack trace, and what holds its arguments
  for the collector while it runs. Its arguments leave the operand stack of the caller as
  bare values first, as its function takes them: up to eight of them are carried over with
  no memory of their own.
- **The value a method returns** goes straight on the operand stack of the frame that made
  the call. Only the first frame of a run returns it to the VM code that started the run.
- **The first frame of a run** is made by the VM code that starts the run, a class
  initializer or a call by reflection, and has its slots above those of the run below.

### 5.4 A call through a method handle

`MethodHandle.invokeExact`, `invokeBasic` and `invoke` are natives of the VM, and an
`invokedynamic` instruction that is no lambda (§5.8) calls the handle its call site was linked to,
which is kept with the instruction after its first run. All of them come to one function, `invoke_exact`
(`vm/system_native/method_handle_natives/invocation.rs`), which calls what the handle is of.
What that is, the objects of the handle tell: the JDK filled them in when the handle was
made, and `MethodHandleNatives.resolve` put the method in.

```mermaid
flowchart LR
    CALL["invokeExact, invokeBasic,<br/>invokedynamic"] --> KIND{"the class the handle has<br/>below MethodHandle"}
    KIND -- "DirectMethodHandle" --> MEMBER["member<br/>(a MemberName)"]
    KIND -- "any other: a handle<br/>with a form" --> FORM["form<br/>(a LambdaForm)"]
    FORM --> VMENTRY["vmentry<br/>(a MemberName)"]
    MEMBER --> RESOLVED["method<br/>(a ResolvedMethodName)"]
    VMENTRY --> RESOLVED
    RESOLVED -- "vmholder: the class<br/>vmtarget: the number of<br/>the method in it" --> METHOD["the JavaMethod"]
    METHOD --> INVOKE["a frame, as for any call"]
```

The kind of a handle is what its class tells. A class has the classes above it for good, each
at its place below `java.lang.Object`, and a layout has their names in that order. So the
class that a handle has two places below `Object` tells its kind with one look
(`Layout::class_at`): no name of a class is copied, and none is looked up.

- **A direct handle** is of a member of a class, and the VM does what the kind of the member
  says, without the form of the handle:

  | Kind of the member | What is called |
  |---|---|
  | a static method | the method, after its class is initialized; a class that is initialized says so by itself ([class_static_initialization.md](class_static_initialization.md)) |
  | a method called as `invokespecial` calls it | the method |
  | a virtual method, or a method of an interface | what the class of the receiver has for the method (§5.2): the class is at the place of its id (§2), with its table of methods. The method itself if it is private or final, which nothing overrides |
  | a constructor | the constructor, on a new instance of its class, which is initialized first |
  | a field | none: the word of the field is read or written. The handle has its offset (`fieldOffset`, `staticOffset`), and the layout of the object tells whether the word holds a reference, a value of 32 bits or one of 64 ([object_layout.md](object_layout.md)) |

  A member of an object that is called on `null` throws a `NullPointerException`, as the
  Java code of the JDK does that the VM stands for. It has no message, but for a method of
  an interface, where the JDK names the member.
- **A handle with a form** is every other handle: a bound one, one that collects its last
  arguments, one that stands for another. It is called by the method its form was compiled
  to, with the handle itself as the first argument. That method does the rest in bytecode.
- **A `MutableCallSite`** is asked for its target, which is called in its place.

A call reads these objects by where their fields are, not by the names of the fields. Each
field is a `KnownField` (`vm/method_area/known_field.rs`), which finds its word in the layout
of its class the first time it is read ([object_layout.md](object_layout.md) §4). The class
and the method are looked at where they are. The arguments go on as they came, with the handle
or a new object before them where the method takes one, and up to eight chunks of them need no
memory of their own (`Arguments`). A linked call site keeps which chunks of its arguments hold
a reference. So a call through a handle reads a few words and takes the method by its number:
no name is looked up, and no string is made. Nothing is kept of a handle outside the handle, so
nothing has to be forgotten when a handle is collected or its form is changed.

One call reads its member as a whole, with its names: a virtual call of a method of a
polymorphic signature, which looks for what the member names and not for what the method is
declared as.

**The types of the place that calls.** `invokeExact` and `invoke` have no types of their
own: each place in the code is written with its own, in the descriptor of its constant. A
handle has a type too, a `MethodType` object, and the JDK has one such object for a type.
So the VM keeps the `MethodType` of a place, made by the JDK from the descriptor the first
time the place calls, and a handle is of the types of the place if its type is that object
(`invoke_exactly` and `invoke_generic`):

| | The handle is of the types of the place | It is not |
|---|---|---|
| `invokeExact` | the handle is called | a `WrongMethodTypeException` that tells both types: `handle's method type (int)int but found (Integer)int` |
| `invoke` | the handle is called | the handle that `handle.asType(the type of the place)` gives is called in its place. `asType` is Java code of the JDK: it boxes, unboxes, widens and casts the arguments and the result, collects the last arguments for a method with a variable number of them, and throws a `WrongMethodTypeException` for a call that cannot be converted. |
| `invokeBasic` | nothing is compared: the Java code of the JDK that calls by it has seen to the types |

```mermaid
flowchart TD
    I["handle.invoke(args)<br/>at a place written with (Integer)int"] --> K{"the MethodType of the place:<br/>kept with its constant?"}
    K -- "no: the first call" --> M["MethodType.fromMethodDescriptorString,<br/>kept by the VM for good"]
    M --> C
    K -- yes --> C{"the type of the handle<br/>is that object?"}
    C -- yes --> X["call the handle"]
    C -- no --> A["handle.asType(the type of the place)"]
    A -- "cannot be converted" --> W["WrongMethodTypeException"]
    A --> X2["call the handle it gives"]
```

The `MethodType` objects of the places are in a table of the method area by their
descriptors (`MethodTypes`), which is a root of the collector, and the constant of a place has
the reference. Where the JDK cannot make the type of a place, as it finds the classes of a
descriptor by their names, the place calls its handles as they are.

### 5.5 A call by reflection

`Method.invoke` and `Constructor.newInstance` are Java code of the JDK, which calls the
method in one of two ways. The JDK chooses, and the result is the same:

| When | How the JDK calls | In the VM |
|---|---|---|
| before anything of `java.lang.invoke` was used | by a native method, `DirectMethodHandleAccessor$NativeAccessor.invoke0` | `native_accessor.rs` |
| after that | by a method handle it makes of the method | §5.4 |

Either way the method that runs is the one a call written in the program would run:

```mermaid
flowchart TD
    M["the method of the Method object"] --> S{"static?"}
    S -- yes --> AS["the method itself,<br/>on no object"]
    S -- no --> N{"private, final or<br/>a constructor?"}
    N -- yes --> IT["the method itself,<br/>on the object"]
    N -- no --> C["what the class of the object<br/>has for the method:<br/>its own, an inherited one,<br/>or a default of an interface"]
```

A handle made of a `Method` (`MethodHandles.Lookup.unreflect`) is of a member that the VM
gives its kind by the same rule: static, as it is, of an interface, or virtual. A handle made
of a `Field` (`unreflectGetter`, `unreflectSetter`, `unreflectVarHandle`) is of a member
with the class that declares the field, the flags of the field, and the kind of a read of
it, `getstatic` or `getfield`: the JDK makes that the kind of a write for a setter.

#### What the native does

The native takes the method from the `Method` object by two of its fields: the class, and
the number of the method in that class (`clazz` and `slot`, each a `KnownField`). What it
does then, its order and the words of its exceptions are those of the Java code of the JDK
that calls by a method handle:

| Order | The step | If it fails |
|---|---|---|
| 1 | initialize the class that declares the method (JVMS §5.5) | what the initializer throws, as it is: an `ExceptionInInitializerError`, and a `NoClassDefFoundError` from then on |
| 2 | check that a method that is not static has an object of its class | `NullPointerException` for no object, `IllegalArgumentException` `object of type A is not an instance of B` for another one |
| 3 | check that there are as many arguments as parameters | `IllegalArgumentException` `wrong number of arguments: 2 expected: 1` |
| 4 | check that each argument goes as the type of its parameter | `IllegalArgumentException` `argument type mismatch` |
| 5 | run the method | an `InvocationTargetException` that has what the method threw as its cause |

Step 5 wraps every exception of the method, an `Error` too. So a program tells an
`IllegalArgumentException` that the method threw from one that refused the call.

The arguments come as objects in an array. The descriptor of the method tells the type of
each parameter:

```mermaid
flowchart TD
    A["an argument:<br/>an object, or null"] --> P{"the parameter is of<br/>a primitive type?"}
    P -- no --> I{"null, or an object<br/>of the type?"}
    I -- yes --> R["the reference"]
    I -- no --> X["argument type mismatch"]
    P -- yes --> B{"a box of that type<br/>or of a narrower one?"}
    B -- yes --> V["the value in the box,<br/>as the type of the parameter"]
    B -- no --> X
```

A result of a primitive type goes back in a box of its type, a reference as it is, and the
result of a `void` method is null.

#### Boxes

Eight classes of `java.lang` box a primitive value: an `Integer` holds an `int`.
`vm/method_area/boxes.rs` knows them. The native of reflection, the conversions of a method
handle (`asType`) and the static arguments of a bootstrap method open and make boxes with it:

| | How | Found once |
|---|---|---|
| To open a box | a read of its field `value`; the class of the box tells the type of the value | the word of the field (`KnownField`), and the id of the class, from the first box of it |
| To make a box | a run of the `valueOf` of the class, which gives the one box that the class keeps for a small value | the method, when its class is initialized |

A value out of a box goes as a value of its own type or of a wider one (JLS §5.1.2):

| A value of | Goes for |
|---|---|
| `boolean` | `boolean` |
| `byte` | `byte`, `short`, `int`, `long`, `float`, `double` |
| `char` | `char`, `int`, `long`, `float`, `double` |
| `short` | `short`, `int`, `long`, `float`, `double` |
| `int` | `int`, `long`, `float`, `double` |
| `long` | `long`, `float`, `double` |
| `float` | `float`, `double` |
| `double` | `double` |

### 5.6 Who called: `Reflection.getCallerClass`

Some methods of the JDK ask who called them: `Method.invoke` to check access,
`MethodHandles.lookup()` for the class of the lookup it makes. They call the native
`Reflection.getCallerClass`, which walks the frames of the thread from the newest
(`StackFramesUtil::get_caller_class`), as HotSpot's `JVM_GetCallerClass` does:

| Frame | Has to be | Otherwise |
|---|---|---|
| 0 | `Reflection.getCallerClass` itself | `InternalError` |
| 1 | a method that may ask: annotated `@CallerSensitive`, in a class of the bootstrap or of the platform class loader | `InternalError` |
| 2 and on | the caller: the first frame that is not machinery of reflection or of method handles | the walk goes on to the next frame |

What the walk goes by is of the method of a frame, and no call changes it: whether the
method may ask, whether its frames are skipped, and the mirror of its class, which is what the
walk gives. It is found the first time a walk comes by a frame of the method, by the names of
its class and of the method, and kept with what the frames of the method have of it
(`FrameMethod`). A walk after that reads it off each frame.

```mermaid
flowchart LR
    W["a walk comes by<br/>a frame"] --> K{"kept for the method<br/>of the frame?"}
    K -- yes --> R["read off the frame:<br/>may ask? skipped?<br/>the mirror of its class"]
    K -- "no: the first walk<br/>by this method" --> F["look up its class,<br/>its annotations and<br/>the loader of the class"]
    F --> R
```

### 5.7 An access through a var handle

Each access mode of `VarHandle` (`get`, `set`, `compareAndSet`, `getAndAdd` and the others)
is a method of a polymorphic signature: a call is written with the types of the place where
it is, and the method has none of its own. All the modes are one native of the VM,
`var_handle_access` (`vm/system_native/method_handle_natives/var_handle.rs`).

```mermaid
flowchart TD
    C["VALUE.compareAndSet(cell, 1, 2)<br/>written with the types (Cell,int,int)boolean"] --> T["the types of the call"]
    C --> H["the handle"]
    H --> F["its form, and in the table of the form<br/>the member of the access mode"]
    F --> M["the static method of the JDK that does<br/>this access for this kind of variable"]
    T --> Q{"the types of the handle<br/>for this access?"}
    M --> Q
    Q -- yes --> D["a frame of the method above that of the caller:<br/>it returns the result to the caller"]
    Q -- no --> A["each argument as the method takes it"]
    A --> R["a run of the method"]
    R --> B["the result as the call takes it"]
```

| What an access needs | Where it comes from |
|---|---|
| the types of the call | the constant of the call: its descriptor is read into types the first time, and kept with the constant (`MethodRef::types_of_the_call`) |
| the types of the handle for the access | the table of the handle (`methodTypeTable`), by the type of access; the JDK makes them the first time (`VarHandle.accessModeType`) |
| the method that does the access | the form of the handle (`vform`) has a table of members, by the number of the access mode; the JDK resolves a member the first time (`VarForm.getMemberName`) |
| the handle of a static field | the direct handle that a `LazyInitializingVarHandle` wraps: getting it initializes the class of the field |
| the conversions | those of `MethodHandle.asType`: a narrower number goes for a wider one, a primitive value is boxed and a box is opened (§5.5, "Boxes"), a reference is cast |

Most calls are written with the types of the handle. The JDK has one `MethodType` object for a
type, so a look at two references tells it (`type_of_the_call`, `type_of_an_access`). Such a call
has nothing to convert: the method gets a frame above that of the caller, as the target of a
method handle does, and the loop of the interpreter goes on in it.

The fields of the handle and of its form are read by where they are (`KnownField`), and the
types of the call are read once for each place in the code. A call that cannot be converted,
and a call of other types than its own to a handle with exact behavior, throw a
`WrongMethodTypeException` with the words of the JDK.

### 5.8 A lambda

An `invokedynamic` instruction is linked at its first run: a bootstrap method makes a call site, with
a method handle that every later run calls. For a lambda and for a reference to a method the
bootstrap method is one of `LambdaMetafactory`, and the handle can be one of two. The VM looks at the
handle where it links the call site (`vm/execution_engine/lambda_site.rs`), and keeps what the
instruction gives by the index of its constant, in the `CallSiteRefs` of the class
(`vm/method_area/call_site_refs.rs`):

```mermaid
flowchart LR
    SITE["the call site<br/>of a lambda"] --> Q{"captures<br/>something?"}
    Q -- no --> ONE["the handle has<br/>one object bound to it"] --> CONST["the instruction is a constant"]
    Q -- yes --> CTOR["the handle calls<br/>a constructor"] --> STORES["the instruction is a new object<br/>with its arguments in its fields"]
```

The constructor is one that the JDK wrote, for a class that is hidden and of this call site only. The
VM reads its code. If it calls the constructor of `Object`, stores each argument in a field of its own
class and returns, there is nothing else to run, so the VM makes the object and writes the fields. For
a constructor with any other code, and for every other `invokedynamic`, the handle is called (§5.4).

The object of a lambda that captures nothing is held for the collector by its handle, which the class
holds ([garbage_collection.md](garbage_collection.md) §2).

---

## 6. JNI Bridge

A native method declared in a Java class file is one of two kinds:

- **a built-in**, which is a Rust function of the VM. The call hands it the 32-bit
  chunks of the arguments as they are, and a small function made with it
  (`BuiltinNative`, `vm/system_native/dispatcher/builtin_call.rs`) reads each argument
  by its Rust type;
- **a function of a loaded library**, or one that `RegisterNatives` bound. It is a JNI
  function (`extern "system" fn(env, class_or_this, args…)`), called through `libffi`
  by the descriptor of the method, with a JNI reference for each object.

Polymorphic-signature intrinsics (`MethodHandle.invoke*`, `VarHandle.*`) have no
fixed descriptor and are handled by a separate dispatcher instead.

What the calls of a native method have in common is found once and kept with the
method, in its `NativeCall` (`vm/system_native/dispatcher/native_call.rs`):

| Kept with the method | Found |
|---|---|
| the function of the VM's own for it, if there is one | when the method is first called, in the table of built-ins, by the class that declares the method, its name and its descriptor |
| the function a loaded library has for it | when a call first needs it, by the name the JNI gives the method; looked for again until it is found, as the library may be loaded meanwhile. Where no library has one, the call throws `UnsatisfiedLinkError` with the method in its message: `'void java.lang.ProcessImpl.init()'` |
| how a function of its descriptor is called (the `libffi` CIF) | at the first call of a function of a library |
| the `java.lang.Class` that such a function of a static method is handed | at the first call of it |
| what `RegisterNatives` bound to it | whenever native code binds it, and takes it back |

A call looks at the binding of `RegisterNatives` first, which takes precedence as on
HotSpot and may change between two calls, and goes by what is kept for the rest. The
method is found by the class that declares it, whatever class the call names: a static
native method of a class is the same method when it is called by the name of a class
below it.

```mermaid
sequenceDiagram
    participant EE as ExecutionEngine
    participant POLY as polymorphic dispatcher
    participant DISP as invoke (dispatcher)
    participant NC as NativeCall of the method
    participant NLIB as Native .so / .dll
    participant JNI as JNI ABI layer

    alt @PolymorphicSignature (MethodHandle/VarHandle)
        EE->>POLY: invoke_polymorphic(class, method, args)
        POLY-->>EE: Vec<i32>
    else any other native
        EE->>DISP: invoke(method, args)
        DISP->>NC: bound by RegisterNatives?
        alt bound
            NC-->>DISP: the function it was bound to
        else a built-in
            NC-->>DISP: a Rust function, kept
            DISP->>DISP: calls it with the chunks of the arguments
        else third-party
            NC-->>DISP: address, kept once found
            Note over DISP,NLIB: the first time: resolve the symbol<br/>(dlsym / GetProcAddress)
        end
        opt bound or third-party
            DISP->>NLIB: arguments on the stack + the kept CIF: one libffi call
            NLIB->>JNI: JNIEnv* callbacks (FindClass, GetMethodID, …)
        end
        DISP-->>EE: the value returned, or none
    end
```

A built-in is listed in `BUILTIN_NATIVE_TABLE` under the class that declares its
method. A build with debug assertions checks every entry against the JDK's own
classes as the VM starts: that the method is there, is native, has that descriptor,
is static or not as the entry says, and is declared by that class.

The `JNIEnv` callbacks are Rust functions, except for the variadic ones (`NewObject`,
`Call<Type>Method`, … and their `va_list` forms ending in `V`). Those enter through a
small C bridge, `src/vm/jni/variadic.c`, as reading a `va_list` takes C. From there
`src/vm/jni/variadic.rs` resolves the method, has the bridge read one argument for
each parameter of its descriptor, and makes the call as the `jvalue` array forms
ending in `A` do. It returns a result narrower than `jint` widened into the `jvalue`'s
`i`, like HotSpot's `JavaValue`, which the bridge narrows to the type of the function.

---

## 7. Threading and Concurrency

Each Java platform thread is backed by one OS thread. Per-thread state (the
`JNIEnv`, pending exception, current `Thread`, and the live `StackFrames` chain)
lives in a `thread_local!` `JavaThread`, while shared state is safe for any
thread: `HEAP` is a table of objects whose fields and elements are atomics, with
no lock on it, and `CLASSES` and `METHOD_AREA` are behind concurrent maps and
per-class init locks. Object
monitors back `synchronized`/`wait`/`notify`/`join`; interrupts, `sleep`,
`LockSupport`, atomic `Unsafe` CAS, `ThreadLocal`, and `Thread.getState()` are all
implemented. A cooperative safepoint (polled by the interpreter loop) lets a thread
stop the world: every thread stops and puts on file its roots, which is what a
garbage collection starts from, and where its frames are, which is what
`Thread.getStackTrace()` of another thread reads.

See [threading.md](threading.md) for the full design.

---

## 8. Stack Traces

A `Throwable` records where it was made. The record is a backtrace, which is cheap to make:
it has of each frame only what the frame gives by itself. The JDK asks for
`StackTraceElement` objects only when a program looks at the trace, and most exceptions are
caught and never looked at.

```mermaid
flowchart LR
    T["a Throwable is made:<br/>fillInStackTrace"] --> B["the backtrace: one array of longs,<br/>two for each frame"]
    G["Thread.getStackTrace"] -- "its own frames, or those<br/>of another thread<br/>at a safepoint" --> B
    B -- "getStackTrace,<br/>printStackTrace:<br/>initStackTraceElements" --> E["StackTraceElement<br/>objects"]
```

The backtrace is the object that `Throwable.backtrace` refers to. The class library hands it
back to the VM and reads nothing of it, so it is the VM's own: one array of longs with no
reference in it (`build_backtrace` in `system_native/throwable.rs`).

| For each frame | What it is |
|---|---|
| the first long | where the `FrameMethod` of the frame is: what every frame of the method has of it (§5.3), which is there for as long as the VM runs |
| the second long | the line of the instruction the frame was at, and above it the index of that instruction in the code, which the message of a `NullPointerException` is made by |

So a frame is recorded by three reads and two writes, and nothing is looked up by a name.

The backtrace of a `Throwable` starts at the frame that made it. The frames on top that are
of a class of the throwable are left out: first those of `fillInStackTrace`, then those of
the constructors (`StackFramesUtil::collect_stack_trace`). A method of another class with
one of those names is in the trace. A backtrace has the newest 1,024 frames at most, as the
reference JVM has.

A backtrace has the frames of the code that a programmer wrote. Some frames are left out of
it, as the reference JVM leaves them out, whether the trace is of a `Throwable` or of a
thread:

| Left out | Such as |
|---|---|
| each method of a hidden class: a class that the JDK makes while a program runs (`Lookup.defineHiddenClass`) | the class of a lambda, `Main$$Lambda/0x…`, and the classes of method handles, `LambdaForm$MH/0x…` |
| a method that has the annotation `@Hidden`, in a class of the bootstrap or of the platform class loader | `Thread.runWith`, `DirectMethodHandleAccessor.invokeImpl` |

So the body of a lambda is right below the method that called the lambda:

```text
 at samples.Main.lambda$main$0(Main.java:7)
 at samples.Main.main(Main.java:8)
```

`ClassLoader.defineClass0` defines a class for another one (`Lookup.defineClass`,
`defineHiddenClass`) and gives it the module of that class, as the two are in one package. The
JDK says whether the class is a hidden one:

| | A hidden class | A class that is not hidden |
|---|---|---|
| its name | the name of the class file and a number that no other class has, `samples.Main/0x…` | the name of the class file; a second class of that name is a `LinkageError` |
| `Class.isHidden` | true (`JavaClass::is_hidden`); it is false for an array of the class | false |
| its data, `MethodHandles.classData` | the object that the JDK gives, in the field `classData` of the mirror from before the class is initialized | none |

The class is initialized there if the JDK asks for it. Whether a method is left out is found the
first time a stack trace comes by a frame of it, and is kept with what the frames have of
the method (`FrameMethod::is_out_of_stack_traces`).

A nest comes from the class files (`JavaClass::nest_host`). A class names its host, and the
host names its members; if the two do not agree, the class is its own host. A hidden class
that the JDK asks to be a nest mate gets the host of the class that it is defined for, as its
class file cannot name one. `Class.getNestHost`, `getNestMembers` and `isNestmateOf` tell it.

The JDK goes by this itself. When a method called by reflection gets a wrong argument, a
conversion inside the JDK fails. The JDK reads the stack trace of that failure, and its
modules, to tell a refused argument from a failure of the method: it throws an
`IllegalArgumentException` for the first.

`initStackTraceElements` (`system_native/stack_trace_element.rs`) fills an element for each
frame of the backtrace. Here the names are read, and the class is found by its name:

| An element has | From |
|---|---|
| the class and its name | the class of the name that the `FrameMethod` has, and its mirror |
| the name of the method | the name that the `FrameMethod` has |
| the file and the line | the `SourceFile` of the class, and the line kept in the backtrace; a native method has the mark of one in place of a line |
| the name of the class loader | the `name` of the loader of the class: null for the bootstrap loader |
| the name of the module | the `name` of the module of the class: null for an unnamed module |
| the version of the module | the version that the JDK gave when it defined the module (`Module.defineModule0`), kept by the reference to the module (`Modules::version_of`) |

The Java code of `StackTraceElement` makes a line of an element. It leaves out the name of
a class loader of the JDK and the version of a module of the JDK:

```text
 a class of the JDK       at java.base/java.lang.String.substring(String.java:2917)
 a class of the program   at samples.Main.main(Main.java:5)
```

### 8.1 A walk of the stack: `StackWalker`

`java.lang.StackWalker` gives a program the frames of its thread, as a stream or as the
class of a caller (`StackWalker.getCallerClass`). The JDK asks the VM for the frames in
batches (`system_native/stack_walker.rs`):

```mermaid
sequenceDiagram
    participant P as the program
    participant J as StackWalker (JDK)
    participant V as the VM
    P->>J: walk(function)
    J->>V: callStackWalk(mode, buffer)
    Note over V: takes what the frames of the thread<br/>have of themselves, and fills the first batch
    V->>J: doStackWalk(anchor, frames in the buffer)
    J->>P: function(stream of frames)
    J->>V: fetchStackFrames(anchor, buffer): the next batch
    V-->>J: how many frames it filled in
    J-->>V: what the function returned
    V-->>J: the same
```

| | |
|---|---|
| the frames of a walk | those of the thread below the walker itself: the frames of `StackWalker` and of the classes that walk for it on top are not in it. The frames that a stack trace leaves out are not in it either, unless the walker has `SHOW_HIDDEN_FRAMES`. The JDK itself leaves out the frames of reflection. |
| when they are taken | once, when the walk starts. The frames below `callStackWalk` do not change while the function of the walk runs. |
| the anchor | a number of the walk, which the JDK hands back for the next batch. The walks of a thread that are going on are kept for the thread: the function of one walk can start another. |
| what a frame gets | the JDK makes an object for each frame of a batch. The VM writes the class into a `ClassFrameInfo` (a walk for classes alone, as `getCallerClass`), and the method as a `ResolvedMethodName`, with the instruction the frame is at, into a `StackFrameInfo`. Both get the flags of the method: those it is declared with, whether it may ask for its caller, and whether a stack trace leaves it out. |
| the name, the descriptor and the element of a stack trace | found when the program asks for them (`StackFrameInfo.expandStackFrameInfo`, `StackTraceElement.initStackTraceElement`), by the method of the frame |

---

## 9. What is not there yet

- **A stack walk has no locals and no operands of a frame** (`LiveStackFrame`, which only
  the JDK itself can ask for), and no frames of a continuation: every thread has a stack
  of its own.
- **There is one class of a name.** The VM has its classes by their names alone. A second class
  loader that defines a class of a name that is there gets the class that is there, so two
  versions of a library in one program are one. A class loader that defines a class twice gets
  no `LinkageError`.
- **A call by reflection before `java.lang.invoke` is in use shows the native in a stack
  trace:** `DirectMethodHandleAccessor$NativeAccessor.invoke0` and `invoke`. The reference
  JVM has `java.lang.invoke` in use from its start, and shows
  `DirectMethodHandleAccessor.invoke`.
- **A `NullPointerException` of the VM does not always tell what was null.** For a parameter
  and for the result of a call it has `Cannot invoke "String.length()"`, where the reference
  JVM goes on with `because "<parameter3>" is null`.
- **A program sees three options of the VM** by `HotSpotDiagnosticMXBean` (`InitialHeapSize`,
  `MaxHeapSize`, `ThreadStackSize`), and can change none.
- **Other programs start on Linux and macOS** (`system_native/process_impl.rs`), and always by a
  fork, whatever `jdk.lang.Process.launchMechanism` says. Windows has no natives for them, and of
  `ProcessHandle` only what tells of the process of the VM.
- **Sockets are of TCP** (`system_native/net/`). There are no natives for datagrams, for multicast
  and for sockets that are named by a file, and none of the options that only some systems have.
  The VM sends no signal to a thread that waits in a call of the system (`NativeThread`), so on
  Linux such a thread can go on waiting after another thread closes its socket.
- **An uncaught exception ends in an empty line** on the standard error, after its stack
  trace.
- **The `IllegalArgumentException` of the native has less in it.** It has no cause, and it
  has no words where null is given for a primitive value.

[jvms-5.4.5]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-5.html#jvms-5.4.5
