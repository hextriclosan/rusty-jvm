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
    MA["method_area<br/>(class loading, vtable)"]
    HEAP["heap<br/>(object & array storage)"]
    EE["execution_engine<br/>(bytecode interpreter)"]
    STACK["stack<br/>(operand stack / frames)"]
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

Classes are loaded on first reference (lazy loading) and cached forever in `CLASSES` - a global
`DashMap` keyed by the JVM internal class name (e.g. `java/lang/String`).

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
already-resolved names and descriptors instead of further indexes. `jclassfile` is a private
dependency of `jclassmodel`, not a direct dependency of the VM.

### 2.2 Class Static Initialization
Refer to the dedicated document [class_static_initialization.md](class_static_initialization.md).

---

## 3. Heap Memory Model

The heap is represented by a `Heap` wrapper whose backing storage is `objects: Table<HeapValue>`:
a table with a slot for every reference, in which an object is found by counting, with no hash and no lock.
Every object reference in the VM is a plain `i32` (matching the JVM operand-stack word size).
References start at 1; 0 is the JVM null.

```mermaid
classDiagram
    class Heap {
        -objects: Table~HeapValue~
        -ref_by_stringvalue: DashMap~String,i32~
        +create_instance(JavaInstance) i32
        +create_array(type_name, len) i32
        +get_object_field_value(objectref, class, field) Result~Vec~i32~~
        +set_object_field_value(objectref, class, field, value)
        +get_array_value(arrayref, index) Result~Vec~i32~~
        +set_array_value(arrayref, index, value)
    }

    class HeapValue {
        <<enum>>
        Object(JavaInstance)
        Arr(Array)
    }

    class JavaInstance {
        -layout: Layout of its class
        -words: header, then a word for every field
    }

    class Layout {
        -klass_id: usize
        -classes: class → field → word and kind
        -references: words that hold a reference
    }

    class Array {
        -of: ArrayType of its type
        -words: its elements, one after the other
    }

    class ArrayType {
        -name: &str
        -element_bytes: usize
        -references: bool
    }

    Heap "1" *-- "N" HeapValue
    HeapValue --> JavaInstance
    HeapValue --> Array
    JavaInstance "N" --> "1" Layout
    Array "N" --> "1" ArrayType
```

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

The interpreter is a single `while` loop over a `StackFrames` stack.
Each iteration reads one bytecode, delegates to an opcode-family processor, then loops.
Method calls push a new frame; returns pop it.

```mermaid
flowchart TD
    START([Engine::execute]) --> PUSH[Push initial StackFrame]
    PUSH --> LOOP{stack_frames empty?}
    LOOP -- no --> READ[Read bytecode at PC]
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

---

## 5. Virtual Method Dispatch (vtable)

Each `JavaClass` holds a lazily-initialized vtable: a `OnceCell<IndexMap<String, Arc<JavaMethod>>>`.
The vtable is built by `lookup::build_vtable` and cached by `JavaClass::vtable()`, following the order mandated by [JVMS §5.4.5][jvms-5.4.5]:
parent vtable → interface default methods → own concrete methods.

```mermaid
flowchart TD
    INVOKE[invokevirtual / invokeinterface] --> LOOKUP[lookup_for_implementation\nclass_name + method_sig]
    LOOKUP --> VTABLE{vtable initialised?}
    VTABLE -- no --> BUILD[lookup::build_vtable:\n1. inherit parent vtable\n2. overlay interface defaults\n3. insert own methods]
    BUILD --> STORE_VT[store in OnceCell]
    STORE_VT --> HIT
    VTABLE -- yes --> HIT["O(1) IndexMap lookup"]
    HIT --> METHOD[Arc~JavaMethod~]
    METHOD --> FRAME[Push new StackFrame\nwith method bytecode]
    FRAME --> EE[continue execution loop]
```

---

## 6. JNI Bridge

Native methods declared in Java class files are all dispatched through **one**
`libffi`-based path: they look like JNI functions (`extern "system" fn(env,
class_or_this, args…)`) and differ only in how the function *address* is found —
a hand-maintained registry for the VM's own built-ins, `dlsym`/`GetProcAddress`
for symbols in external `.so`/`.dll` libraries. Polymorphic-signature intrinsics
(`MethodHandle.invoke*`, `VarHandle.*`) have no fixed descriptor and are handled
by a separate dispatcher instead.

```mermaid
sequenceDiagram
    participant EE as ExecutionEngine
    participant POLY as polymorphic dispatcher
    participant DISP as libffi Dispatcher
    participant REG as BUILTIN_NATIVE_TABLE (C-name → addr)
    participant NLIB as Native .so / .dll
    participant JNI as JNI ABI layer

    EE->>EE: invoke_native(class, method, descriptor, args)
    alt @PolymorphicSignature (MethodHandle/VarHandle)
        EE->>POLY: invoke_polymorphic(class, method, args)
        POLY-->>EE: Vec<i32>
    else JNI-shaped native
        EE->>DISP: invoke(class:method:descriptor, args, is_static)
        DISP->>REG: find_builtin_native(c_name)
        alt built-in
            REG-->>DISP: Rust wrapper address
        else third-party
            DISP->>NLIB: resolve symbol (dlsym / GetProcAddress)
            NLIB-->>DISP: address
        end
        DISP->>DISP: build_args + libffi CIF call
        NLIB->>JNI: JNIEnv* callbacks (FindClass, GetMethodID, …)
        DISP-->>EE: Vec<i32>
    end
```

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
implemented. A cooperative safepoint (polled by the interpreter loop) lets one
thread pause another to snapshot its stack for `Thread.getStackTrace()`, and lets
it stop the world: every thread stops and puts its roots on file, which is what a
garbage collection starts from.

See [threading.md](threading.md) for the full design.

[jvms-5.4.5]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-5.html#jvms-5.4.5
