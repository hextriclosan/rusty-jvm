# Object layout

> How an object is kept on the heap: an instance as a block of words, the layout its class has
> for all its instances, and an array. What the collector does with them is in
> [garbage_collection.md](garbage_collection.md).

## 1. The heap at a glance

A reference is a number: an `i32`, zero for null. An object has its number for as long as it
lives, and the number of a collected object goes to one made later
([garbage_collection.md](garbage_collection.md) §1). The heap has a table with a slot for
every number, and the slot has where the object is (`vm/heap/heap.rs`, `vm/heap/table.rs`).

```mermaid
graph LR
    REF["reference<br/>i32"] --> HEAP["the table<br/>a slot for every reference"]
    HEAP --> OBJ["an instance, in one block<br/>JavaInstance: header · field · field · …"]
    HEAP --> ARR["an array, in one block<br/>Array: how many bytes · elements · …"]
    OBJ -.-> LAYOUT["the Layout of its class<br/>which field is in which word"]
    ARR -.-> TYPE["the ArrayType of its type<br/>its name, the size of an element"]

    classDef own fill:#fde2e2,stroke:#c0392b,color:#000
    classDef shared fill:#dff3e4,stroke:#1e8449,color:#000
    class OBJ,ARR own
    class LAYOUT,TYPE shared
```

Red is there once for every object, green once for every class or type of array.

### The table

A reference is not looked up, it is counted off: the slot of reference *n* is the *n*th of
the table. Nothing is hashed and nothing is locked on the way from a reference to its object.

```text
  the slots, one after the other                    addresses with no memory yet
 ┌───────┬───────┬───────┬───────┬─────   ─────┬── ── ── ── ── ── ── ── ── ──
 │   0   │   1   │   2   │   3   │               │
 └───────┴───────┴───────┴───┬───┴─────   ─────┴── ── ── ── ── ── ── ── ── ──
    null                     ▼
                         the object of reference 3
```

- **The table is one piece of addresses**, with a slot for each number of 32 bits
  (`vm/heap/reserved.rs`). To reserve addresses takes no memory. A slot never moves, and
  neither does an object.
- **It gets memory for a million slots at a time**, when the references get there. The memory is
  zeros, of which the system gives the pages as slots in them are filled. The table takes eight
  bytes for every reference that was ever given out, and nothing for the two billion there
  could be. On Linux and macOS a slot with no memory reads as null. On Windows it cannot be
  read, so whoever goes by a number that can be no reference asks first how many slots were made.
- **A slot is a pointer to the object, or null.** A reference that was never given out, or
  whose object was collected, finds null there, which the heap's functions make an error of.

| | Who, and when | How |
|---|---|---|
| finding an object | any thread, at any time | one load, from the slot. The code of the just-in-time compiler makes it by itself for a field, for an element of an array and for a call on an object ([jit.md](jit.md) §4.4, §4.6). |
| putting one in | any thread, at any time | a number that is spare, or a new one; then one store |
| taking the dead off | the collector, with the world stopped | each slot the marks do not vouch for is emptied, and its object freed |

Only the last frees anything, and nothing looks whether a thread is reading what is freed.
What makes that right is that no thread is: the world is stopped, and no function of the
heap lends out an object for longer than it runs
([garbage_collection.md](garbage_collection.md) §6).

### What an object is

A slot says where an object is and nothing more: it is the same pointer for an instance and
for an array. The object tells the rest itself. What describes it comes first in it, the
`Layout` of its class or its `ArrayType`, and what describes it says first which of the two
kinds it describes (`ObjectKind` in `vm/heap/java_instance.rs`).

```text
  a slot ──▶ ┌──────────────┬────────────────────
             │ described by │ its words                  a JavaInstance, or an Array
             └──────┬───────┴────────────────────
                    ▼
             ┌──────────────┬────────────────────
             │ its kind     │ the fields, or the         a Layout, or an ArrayType
             │              │ size of an element
             └──────────────┴────────────────────
```

So a reference of a dead object can go to an object of the other kind, and whoever asks the
heap by it gets an instance or an array as it is now: a `HeapValue`, lent for as long as the
function of the heap runs.

## 2. An instance

An instance is one block of memory (`vm/heap/java_instance.rs`): what describes it, the
`Layout` of its class (§3), and then 64-bit words: a header, and one word for every field.
The words have the values and nothing else. The block is taken zeroed from the allocator, so
every field of a new instance is zero, null or false with nothing written to it. The words
of a class with two `int` fields, and of one with a `long`, a reference and a `boolean`:

```text
 offset   0                 8                 16                24
        ┌─────────────────┬─────────────────┬─────────────────┐
 Point  │ header          │ x               │ y               │
        │ class id        │ int             │ int             │
        └─────────────────┴─────────────────┴─────────────────┘
        ┌─────────────────┬─────────────────┬─────────────────┬─────────────────┐
 Entry  │ header          │ stamp           │ next            │ live            │
        │ class id        │ long            │ reference       │ boolean         │
        └─────────────────┴─────────────────┴─────────────────┴─────────────────┘
          word 0            word 1            word 2            word 3
```

### The header

```text
  63                              32 31                               0
 ┌──────────────────────────────────┬──────────────────────────────────┐
 │ for a class mirror:              │ the id of the class              │
 │ the id of the class it mirrors,  │                                  │
 │ plus one. Zero otherwise.        │                                  │
 └──────────────────────────────────┴──────────────────────────────────┘
```

A class mirror is an instance of `java.lang.Class`, and the one thing it has that other
instances do not is which class it stands for.

### A word for every field

Every field takes a whole word, whatever its type.

| The field is | Its word holds | Kind |
|---|---|---|
| a `boolean`, `byte`, `char`, `short`, `int` or `float` | the value in the lower half, the upper half zero | `Narrow` |
| a reference, to an object or an array | the reference in the lower half, zero for null | `Reference` |
| a `long` or a `double` | the value, in all of it | `Wide` |

HotSpot packs a `boolean` into a byte and an `int` into four; this takes eight for each. What
it gets for that:

- **Every field is one atomic word.** It is read, written and compared and swapped whole, so
  a `volatile` field, `Unsafe.compareAndSetLong` and the atomic classes built on it need no
  lock, and two threads cannot tear a `long`.
- **Every field is at a fixed offset**, eight times its place, from the start of the block,
  and all are of one width. A field is one load away from its object, for the interpreter
  now and for generated code later.

### The order of the words

The fields of `java.lang.Object` come first, though it has none, then those of each class
down to the instance's own, each class's in the order of its class file. A subclass adds
words at the end and moves none.

```text
 class Parent { int count; String name; long stamp; }
 class Child extends Parent { Object name; double ratio; }

          word 0     word 1     word 2     word 3     word 4     word 5
        ┌──────────┬──────────┬──────────┬──────────┬──────────┬──────────┐
 Child  │ header   │ count    │ name     │ stamp    │ name     │ ratio    │
        └──────────┴──────────┴──────────┴──────────┴──────────┴──────────┘
                   └──────────── Parent ───────────┘└────── Child ───────┘
```

`Child` has two fields called `name`, its own and the one it inherits, and each has its word.

## 3. The layout of a class

Which field is in which word is the business of the class, not of the instance. A class has
one `Layout` for all its instances (`vm/heap/layout.rs`).

```mermaid
classDiagram
    class JavaClass {
        layout() Layout
    }
    class Layout {
        klass_id
        size : bytes of the Java heap
        words : header and fields
        classes : class → field → Field
        references : the words the collector follows
        field(class, name) Field
        declared_field(class, name) Field
        field_at(word) class, name
    }
    class Field {
        word
        kind : Narrow | Reference | Wide
    }
    class JavaInstance {
        layout
        words : a block
    }
    JavaClass "1" --> "1" Layout : makes once
    Layout "1" *-- "N" Field
    JavaInstance "N" --> "1" Layout
```

- **Made once.** The layout is worked out when the class is first asked for it, to make its
  first instance or to tell the offset of a field, and lives as long as the VM does. No class
  is ever unloaded.
- **By the class that is named.** Code names a field by a class and a name, and means the
  field that class declares or, if it declares none of that name, the one the nearest class
  above it does (JVMS §5.4.3.2). `Layout::field` finds it that way:

  | Asked for | In an instance of `Child` | Word |
  |---|---|---|
  | `Child.name` | its own | 4 |
  | `Parent.name` | the one it hides | 2 |
  | `Child.count` | the one it inherits | 1 |
  | `Parent.ratio` | none: `Parent` knows of no such field | |

## 4. Reading and writing a field

There are two ways to a field: by its word, and by its name.

### By its word: `getfield` and `putfield`

An instruction names its field by a constant of its class: the name of a class, the name of a
field, and its type. It finds the field by those names the first time it runs, and never
again. What it found, the word and the kind, is kept by the index of the constant in the
`FieldRefs` of the class (`vm/method_area/field_refs.rs`), where every later run of any
instruction of the class that means the same field looks it up.

```mermaid
sequenceDiagram
    participant I as getfield
    participant R as the FieldRefs of its class
    participant L as the Layout of the class it names
    participant H as the heap

    I->>R: the field of constant 17?
    alt the first time
        R-->>I: not found yet
        I->>L: field(class, name)
        L-->>I: word 2, a reference
        I->>R: constant 17 is word 2, a reference
    else every time after
        R-->>I: word 2, a reference
    end
    I->>H: get_object_field_word(reference, 2)
    H-->>I: what the word holds
```

That works because the word of a field is the same in every instance the instruction can
come by. It may meet a `Parent` or a `Child`, and a `Child` has the words of a `Parent` where
a `Parent` has them (§2).

```text
 getfield Parent.name            word 0     word 1     word 2     word 3
                               ┌──────────┬──────────┬──────────┬──────────┐
 run on a Parent               │ header   │ count    │ name  ◀  │ stamp    │
                               └──────────┴──────────┴──────────┴──────────┘
                               ┌──────────┬──────────┬──────────┬──────────┬──────────┬──────────┐
 run on a Child                │ header   │ count    │ name  ◀  │ stamp    │ name     │ ratio    │
                               └──────────┴──────────┴──────────┴──────────┴──────────┴──────────┘
```

A frame has the `FieldRefs` of its method's class at hand, so finding a field again is one
look into a table.

### By its name: natives and the rest of the VM

The heap's functions that take a reference, a class and a name
(`HEAP.get_object_field_value`, `set_object_field_value`,
`compare_and_exchange_object_field`) are what natives and the VM's own code call. They look
the name up in the layout each time.

```mermaid
sequenceDiagram
    participant N as a native
    participant H as the heap
    participant J as the instance
    participant L as the Layout of its class

    N->>H: get_object_field_value(reference, class, name)
    H->>J: get_field_value(class, name)
    J->>L: field(class, name)
    L-->>J: word 2, a reference
    J-->>N: the value, as one or two 32-bit chunks
```

Values travel as chunks of 32 bits this way, as they do on the operand stack: one for a
narrow field or a reference, two for a `long` or a `double`, the upper one first.

### By its word, found once: a field the VM reads again and again

Some fields of the JDK's own classes the VM reads at every call of a kind: the form of a
method handle, the method of a member name. Each of these is a `KnownField`
(`vm/method_area/known_field.rs`): a class and the name of a field it declares. It looks its
word up in the layout of that class the first time it is read, and reads that word after.

```text
 static FORM: KnownField = KnownField::new("java/lang/invoke/MethodHandle", "form");

 first read    the layout of MethodHandle ──▶ form is word 2, a reference      kept
 every read    the object ──▶ word 2 ──▶ what it refers to
```

The word is right for an instance of a subclass too, as a subclass moves no word (§2). That
the object is of the class is for the caller to know: a build that is not optimized looks
whether it is so, and an optimized one does not.

### By its offset: `Unsafe`

The JDK reads, writes and compares and sets by an object and an offset in it
(`jdk.internal.misc.Unsafe`): the atomic classes do, and `ConcurrentHashMap`, the locks and
the buffers. The object and the offset tell where an access goes, in one look at the object
(`Part::of` in `system_native/unsafe_.rs`). No name is read or looked up: not the name of the
class of the object, and not the name of the field.

```mermaid
flowchart LR
    U["Unsafe.getInt(object, offset)"] --> K{"the object is"}
    K -- "an array" --> A["its bytes,<br/>from the offset on"]
    K -- "a class mirror, and the offset<br/>is that of a static field" --> S["the static field of the<br/>class that it mirrors"]
    K -- "any other object" --> W["the word offset / 8<br/>of the instance"]
```

A value of eight bytes is all of the word of its field. A smaller one is in the lower half
of the word, extended to an `int` as its type has it, which is how `putfield` leaves it
there. A compare and set is one compare-and-exchange of the word, or of the bytes of an
array ("A value of another size", §5).

### Either way

- **No lock.** An access finds its object by counting off its slot in the table (§1). The
  field itself is an atomic word: a read is one load, a write one store, and a compare and
  swap one instruction.
- **Ordered like `volatile`** by the interpreter and the natives. Every read and write of a field is
  ordered as strictly as that of a `volatile` one has to be (JLS §17.4.5). They do not tell the two
  kinds of field apart. Compiled code does ([jit.md](jit.md) §4.6): the constant of an instruction
  has whether its field is `volatile` (`FieldRefs::is_volatile`, `FieldValue::is_volatile`).

### A static field: `getstatic` and `putstatic`

A static field is not in any object. It is a word of its own, kept with the class that
declares it (`FieldValue` in `vm/method_area/field.rs`), and that word is what a field of an
instance is: an atomic, with an `int`, a reference or anything smaller in its lower half and
a `long` or a `double` in all of it. It is read with one load and written with one store, and
no lock is taken for it.

`getstatic` and `putstatic` name their field by a constant, as `getfield` does, and find it
the same way: once. What is kept in the `FieldRefs` of the class is the value itself, for the
constant that names it.

```mermaid
flowchart TD
    I["getstatic / putstatic<br/>constant 9"] --> KEPT{"a static field kept<br/>for constant 9?"}
    KEPT -- yes --> WORD["its word:<br/>one load, or one store"]
    KEPT -- no --> FIND["read the names out of the pool, and find<br/>the field in the class or one above it"]
    FIND --> INIT["initialize the class<br/>that declares it"]
    INIT --> DONE{"is the class<br/>initialized now?"}
    DONE -- yes --> KEEP["keep the field<br/>for constant 9"]
    DONE -- "no: this thread<br/>runs its initializer" --> WORD
    KEEP --> WORD
```

A field is kept only once the class that declares it is initialized
([class_static_initialization.md](class_static_initialization.md)): an instruction that
finds its field kept reads it at once, and a thread that comes by the field while another
thread runs the initializer has to wait for that to end.

The VM's own code and natives go by the name of the field, or by its offset, and take the
value in chunks of 32 bits, as they take a field of an instance.

### Offsets

`Unsafe.objectFieldOffset`, the field offsets of method handles and the JNI's field IDs are
all the same number: the offset of the field's word from the start of the block.

```text
 Point    header     x          y
 offset   0          8          16
```

Every field has a word to itself, so the sub-word operations of `Unsafe`
(`compareAndSetBoolean` and the like, which align the offset down and mask a byte in) work on
their field and on no neighbour. The offsets of static fields are numbered apart from these.

## 5. An array

An array is one block of memory: what describes it, how many bytes its elements take
together, and then the elements, one after the other (`Array` in
`vm/heap/java_instance.rs`).

```text
  a slot ──▶ ┌──────────────┬──────────────┬─────────────────┬─────────────────┐
             │ its type     │ bytes        │ elements        │ elements        │ ...
             └──────────────┴──────────────┴─────────────────┴─────────────────┘
               8 bytes        8 bytes        words of 8 bytes, as many as the elements take
```

The block is taken zeroed from the allocator, and only the two words in front are written:
an array of any length is made without a write to its elements. What every array of its type
has in common is kept once, in
the `ArrayType`: the name of the type, how many bytes an element takes, whether the elements
are references, and whether an element of two bytes has a sign. An instruction that makes
arrays finds the `ArrayType` once and keeps it
([architecture.md](architecture.md) §4.1).

```mermaid
graph LR
    A1["int[3]<br/>12 bytes"] -.-> T1["ArrayType [I<br/>4 bytes an element"]
    A2["int[100]<br/>400 bytes"] -.-> T1
    A3["String[2]<br/>8 bytes"] -.-> T2["ArrayType [Ljava/lang/String;<br/>4 bytes an element, references"]

    classDef own fill:#fde2e2,stroke:#c0392b,color:#000
    classDef shared fill:#dff3e4,stroke:#1e8449,color:#000
    class A1,A2,A3 own
    class T1,T2 shared
```

| Elements | Bytes each |
|---|---:|
| `boolean`, `byte` | 1 |
| `char`, `short` | 2 |
| `int`, `float`, a reference | 4 |
| `long`, `double` | 8 |

- **The types** of arrays of primitives are eight and known beforehand. Any other is noted
  the first time an array of it is made, and kept as long as the VM runs.
- **The length is not kept**: it is the number of bytes by the size of an element.
- **An array of arrays** is an array of references to arrays, each a block of its own.
  `multianewarray` and `Array.newInstance(Class, int...)` make the outermost array and those
  below it, level by level, for as many levels as they have lengths for
  (`Heap::create_array_of_arrays`). A length of zero leaves the arrays below it unmade.
- **By reflection** the type of an array is known only as the program runs:
  `Array.newInstance` names it by the component type and by how many lengths it is given
  (`system_native/reflect_array.rs`). The dimensions go on top of those of a component type
  that is a type of arrays itself. An array has 255 dimensions at the most, and none of
  `void`.

### The elements

The bytes of the elements are in words of 64 bits, like the fields of an instance, and the
words are atomics. An element lies in them as it would in the memory of an array of C, in
the byte order of the machine, so one of any size is where the machine reads and writes it
at once.

```text
 byte       0   1   2   3   4   5   6   7   8   9   10  11  12  13  14  15
          ├──────────── word 0 ───────────┼──────────── word 1 ───────────┤
 byte[5]  │[0]│[1]│[2]│[3]│[4]│     ·     │
 char[6]  │  [0]  │  [1]  │  [2]  │  [3]  │  [4]  │  [5]  │       ·       │
 int[3]   │      [0]      │      [1]      │      [2]      │       ·       │
 long[2]  │              [0]              │              [1]              │
```

The dot is what is left of the last word, which is nobody's. Each element is read and written
by an atomic of its own size, a view of the same words:

```mermaid
graph LR
    W["the words<br/>Box&lt;[AtomicU64]&gt;"]
    W --> B["as AtomicU8<br/>boolean, byte"]
    W --> S["as AtomicU16<br/>char, short"]
    W --> I["as AtomicU32<br/>int, float, a reference"]
    W --> L["as AtomicU64<br/>long, double"]

    classDef own fill:#fde2e2,stroke:#c0392b,color:#000
    class W own
```

- **No lock.** An access finds its array as an access to a field finds its object (§4), and
  the element is an atomic: a write is one store, and a compare and swap one instruction.
- **A thread that writes an element leaves its neighbours alone**, eight bytes of one word as
  much as two longs (JLS §17.6), and no thread reads half of what another wrote, a `long` and
  a `double` included.
- **Ordered like `volatile`** by the interpreter and the natives, as the fields are (§4). To compiled
  code no element is `volatile`.

### An instruction on an element

An instruction that loads an element or stores one looks at its array once
(`HEAP.get_array_element`, `set_array_element`). The look gives the element, or says that the
array has none at that index, and only then is the array asked how long it is, for the
message of the exception.

```mermaid
flowchart TD
    I["iaload / iastore<br/>array, index"] --> NULL{"an array?"}
    NULL -- "no: null" --> NPE["NullPointerException"]
    NULL -- yes --> LOOK["one look at the array:<br/>the element at the index"]
    LOOK --> THERE{"is there one?"}
    THERE -- no --> AIOOBE["ArrayIndexOutOfBoundsException<br/>Index 7 out of bounds for length 3"]
    THERE -- yes --> VALUE["the value itself:<br/>one chunk, or the two of a long or a double"]
```

The element goes to the operand stack and comes off it as a value, with no memory taken for
it on the way. What is smaller than an `int` gets its sign as it is loaded, and a `char` none;
what is stored is cut to the size of an element.

### A reference as an element: `aastore`

An array of references takes an object only if the object is of the class of its elements:
of that class, of a class below it, or of a class that implements it (JVMS §6.5, `aastore`).
The array is of the type it was made with, whatever the type of the variable that holds it:
a `String[]` is still one when the program has it as an `Object[]`. So a store of a
reference asks first, and throws an `ArrayStoreException` for an object the array does not
take.

The class of the object tells, and it tells the same every time. So the answer is found
once and kept with the `ArrayType`, by the class of the object
(`InstanceChecker::can_store_in_array`):

| What is stored | What a store looks at |
|---|---|
| `null` | nothing |
| any object, into an `Object[]` | nothing: the type takes every object |
| an object of a class the type was asked of before | the class of the object, and the answer the type keeps for it |
| an object of a class that is new to the type | the names of the two classes and of the classes above them, once |

```mermaid
flowchart TD
    S["aastore<br/>array, index, object"] --> L["one look at the array:<br/>the element at the index, and the ArrayType"]
    L -- "no such element" --> A["ArrayIndexOutOfBoundsException"]
    L --> N{"null, or an<br/>array of Object?"}
    N -- yes --> ST["store the reference"]
    N -- no --> K{"an answer kept for<br/>the class of the object?"}
    K -- "taken" --> ST
    K -- "not taken" --> E["ArrayStoreException<br/>java.lang.Integer"]
    K -- "none: the first object<br/>of its class" --> F["compare the names of the classes,<br/>keep the answer with the type"]
    F --> K
```

The answers are kept as those of a cast are ([architecture.md](architecture.md) §4.1): for
the first two classes at hand, for the later ones in a map. A copy of an array that goes
element by element (below), and `SetObjectArrayElement` of JNI, ask in the same way.

### A value of another size

`Unsafe` reads and writes the bytes of an array in sizes other than its elements have: a
`long` out of a `byte[]` for a `ByteBuffer` or a view `VarHandle`, an `int` for a compare and
swap of a `byte`.

| The value lies | It is read and written |
|---|---|
| at a multiple of its size | at once, by the atomic of its size |
| anywhere else | byte by byte: another thread may see half of it, as on the machine itself |

A compare and swap is only for a value that lies at a multiple of its size, as it is on
HotSpot.

### Bytes by the lot

Natives that want many bytes of an array take a copy of them, and put a copy back
(`HEAP.get_array_bytes`, `set_array_bytes`): a file is read into a buffer of the VM's own
and then into the array. No native holds on to an array while it works or waits, so a thread
blocked in a read or a write keeps no other from the heap.

```mermaid
sequenceDiagram
    participant N as FileInputStream.readBytes
    participant F as the file
    participant H as the heap

    N->>F: read into a buffer of the VM's own, for as long as it takes
    F-->>N: n bytes
    N->>H: set_array_bytes(array, offset, the n bytes)
```

Whole elements are copied as elements are, each at once. Such a copy is not ordered like
`volatile`: no program can ask for that of a copy.

### A copy from one array to another

`System.arraycopy` goes by the types of its two arrays (`system_native/system.rs`). An
`ArrayType` is one place for all the arrays of the type, so two arrays are of one type when
they have the same one, and no name is read for that:

| The two arrays | Their elements are copied |
|---|---|
| of primitives, of one type | by the lot |
| of references, of one type | by the lot |
| of references, into an `Object[]` | by the lot |
| of references, of two types, where the destination takes all that the source can have: a `String[]` into a `CharSequence[]` | by the lot. The names of the two types tell the first time, and the answer is kept with the type of the destination (`ArrayType::takes_all_of`). |
| of references, of any other two types: an `Object[]` into a `String[]` | reference by reference, as far as the first that the destination does not take |
| of primitives of two types, or of primitives and of references | not at all: `ArrayStoreException` |

```mermaid
flowchart TD
    C["System.arraycopy<br/>src, srcPos, dest, destPos, length"] --> L["one look at each array:<br/>its ArrayType and its length"]
    L --> P{"of primitives?"}
    P -- "both, of one type" --> B["by the lot:<br/>element by element, each at once"]
    P -- "one of them, or two types" --> X["ArrayStoreException"]
    P -- "both of references" --> T{"one type, or into Object[],<br/>or an answer kept: takes all"}
    T -- yes --> B
    T -- "no answer yet" --> N["compare the names of the two types,<br/>keep the answer with the type"]
    N --> T
    T -- "kept: not all" --> R["reference by reference:<br/>the class of each object is asked about"]
    R -- "one that does not fit" --> X
```

The bounds are checked after the types and before an element is copied, as on HotSpot.

**By the lot** (`HEAP.copy_array_elements`): each element is read from one array and written
to the other at once, as an element is, and no memory is taken in between. An array is copied
onto itself as if by way of another: from its last element back, when those that are written
lie after those that are read. `Object.clone()` of an array fills the new array the same way.

**Reference by reference** (`HEAP.copy_array_references`): the heap copies for as long as
the type of the destination has the answer for the class of each object at hand, as a store
of `aastore` has it (above). At the first object of a class that is new to the type, the
names tell, once, and the copy goes on from there. The references before the one that does
not fit are copied.

## 6. What the collector reads

The collector follows references and nothing else
([garbage_collection.md](garbage_collection.md) §1), and the layout tells it where they are.

- **Of an instance**, the words `Layout::references` lists: those of kind `Reference`. For a
  reference object of `java.lang.ref` one of them is the referent, which it sets aside.
- **Of an array**, every element if its elements are references, and none otherwise.

## 7. What an object takes

Two different numbers.

**Of the Java heap**, an object takes what it would take on HotSpot: a header of 12 bytes and
its fields at their Java sizes, rounded up to 8 (`vm/heap/object_size.rs`). This is what
`-Xmx`, `Runtime.totalMemory()` and the collector's log count, so that an `-Xmx` means here
what it means there. It is kept in the layout and has nothing to do with the block.

**Of the process**, an object takes its one block and its slot in the table (§1).
Measured on a release build on macOS: 200 000 objects of one shape, all
kept, with no collection on the way, and the memory of the process against that of the same
program keeping none.

| An object of | Java heap | Process | |
|---|---:|---:|:---|
| `new Object()` | 16 B | 27 B | `█▏` |
| two `int` fields | 24 B | 43 B | `█▊` |
| three references and an `int` | 32 B | 60 B | `██▍` |
| six fields, over three classes | 40 B | 100 B | `████` |
| twelve fields | 80 B | 155 B | `██████▎` |
| an `Integer` | 16 B | 43 B | `█▊` |
| a short `String`, with its `byte[]` | 49 B | 123 B | `████▉` |
| an `ArrayList` of three `Integer`s | 128 B | 245 B | `█████████▊` |
| `new byte[16]` | 32 B | 43 B | `█▊` |
| `new int[16]` | 80 B | 123 B | `████▉` |
| `new Object[16]` | 80 B | 122 B | `████▉` |
| `new byte[1024]` | 1 040 B | 1 405 B | `████████████████████████████████████████████████████████▏` |

Where the 43 B of an object with two `int` fields are:

```text
 its slot in the table           ███▎           8 B
 the block: what describes it    ███▎           8 B
 the block: header, x, y         █████████▋     24 B
 the reference that keeps it     █▋             4 B, in the array of the measurement
```

- **The slot** is a pointer, for every reference that was ever given out (§1).
- **The block** is what describes the object and its words, and the allocator rounds it up
  to a size of its own: a multiple of 16 B for a small one.

Where the 43 B of a `byte[16]` are:

```text
 its slot in the table           ███▎           8 B
 the block: type, bytes          ██████▍        16 B
 the block: its sixteen bytes    ██████▍        16 B
 the reference that keeps it     █▋             4 B, in the array of the measurement
```

The allocator gives out blocks in sizes of its own. That of macOS has a size for every 16 B
up to 128 B, and four sizes for every doubling above that: a block of 1 040 B is given as one
of 1 280 B. So an array whose elements take a power of two of bytes, from 256 B on, takes up
to a quarter more than its elements for the two words in front of them. The allocator of
glibc on Linux has a size for every 16 B, and takes nothing more for them.

While the heap is collected, the collector keeps a list of the objects it has found and not
yet followed, 24 B for each. An array of 200 000 references puts as many on it at once.

## 8. What is not there yet

- **Fields packed by their size.** A `boolean` takes a word of 64 bits (§2).
- **Blocks of its own.** Every block is taken from the allocator of the system when its
  object is made, and given back when the object is collected. The block has the size that
  allocator gives it, which on macOS is more than the object asks for above 128 bytes (§7).
- **Static fields in a block.** Each static field is a word of its own on the heap of the
  process, apart from the other fields of its class.
