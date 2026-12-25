# Object layout

> How an object is kept on the heap: an instance as a block of words, the layout its class has
> for all its instances, and an array. What the collector does with them is in
> [garbage_collection.md](garbage_collection.md).

## 1. The heap at a glance

A reference is a number: an `i32`, zero for null. An object has its number for as long as it
lives, and the number of a collected object goes to one made later
([garbage_collection.md](garbage_collection.md) §1). The heap is a map from that number to
what it refers to (`vm/heap/heap.rs`).

```mermaid
graph LR
    REF["reference<br/>i32"] --> HEAP["the heap<br/>DashMap&lt;i32, HeapValue&gt;"]
    HEAP --> OBJ["an instance<br/>JavaInstance"]
    HEAP --> ARR["an array<br/>Array"]
    OBJ --> BLOCK["a block of words<br/>header · field · field · …"]
    OBJ -.-> LAYOUT["the Layout of its class<br/>which field is in which word"]
    ARR --> BYTES["its elements<br/>in words"]
    ARR -.-> TYPE["the ArrayType of its type<br/>its name, the size of an element"]

    classDef own fill:#fde2e2,stroke:#c0392b,color:#000
    classDef shared fill:#dff3e4,stroke:#1e8449,color:#000
    class OBJ,ARR,BLOCK,BYTES own
    class LAYOUT,TYPE shared
```

Red is there once for every object, green once for every class or type of array.

## 2. An instance

An instance is a block of 64-bit words (`vm/heap/java_instance.rs`): a header, then one word
for every field. The block has the values and nothing else. The blocks of a class with two
`int` fields, and of one with a `long`, a reference and a `boolean`:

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

### Either way

- **No lock per field, and none for writing.** Every access finds its object under the lock
  for reading of one part of the heap's map, which any number of threads hold at once. The
  field itself is an atomic word: a write is one store, and a compare and swap one
  instruction.
- **Ordered like `volatile`.** Every read and write of a field is ordered as strictly as that
  of a `volatile` one has to be (JLS §17.4.5). The interpreter does not tell the two kinds of
  field apart.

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

An array is its elements, one after the other, and how many bytes they take together (`Array`
in `vm/heap/java_instance.rs`). What every array of its type has in common is kept once, in
the `ArrayType`: the name of the type, how many bytes an element takes, whether the elements
are references, and whether an element of two bytes has a sign.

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

- **No lock per element, and none for writing.** An access finds its array under the lock for
  reading of one part of the heap's map, as an access to a field does (§4). The element is
  an atomic: a write is one store, and a compare and swap one instruction.
- **A thread that writes an element leaves its neighbours alone**, eight bytes of one word as
  much as two longs (JLS §17.6), and no thread reads half of what another wrote, a `long` and
  a `double` included.
- **Ordered like `volatile`**, as the fields are (§4).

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

**Of the process**, it takes its block and its entry in the heap's map. Measured on a release
build: 200 000 objects of one shape, all kept, and the peak memory of the process against
that of the same program keeping none.

| An object of | Java heap | Process | |
|---|---:|---:|:---|
| `new Object()` | 16 B | 106 B | `████▏` |
| two `int` fields | 24 B | 121 B | `████▊` |
| three references and an `int` | 32 B | 140 B | `█████▌` |
| six fields, over three classes | 40 B | 174 B | `██████▉` |
| twelve fields | 80 B | 232 B | `█████████▎` |
| an `Integer` | 16 B | 108 B | `████▎` |
| a short `String`, with its `byte[]` | 49 B | 229 B | `█████████▏` |
| an `ArrayList` of three `Integer`s | 128 B | 636 B | `█████████████████████████▍` |
| `new byte[16]` | 32 B | 105 B | `████▏` |
| `new int[16]` | 80 B | 179 B | `███████▏` |
| `new Object[16]` | 80 B | 181 B | `███████▏` |
| `new byte[1024]` | 1 040 B | 1 119 B | `████████████████████████████████████████████▊` |

A block is 25 B of the process. Where the 121 B of an object with two `int` fields are:

```text
 the entry in the heap's map   ████████████████████████████████▌  about 80 B
 the block: header, x, y       █████████▌                         24 B
 what the allocator keeps      ██████▊                            the rest
```

An entry is 40 B: the reference, and room for an instance or an array, which take 24 B and
32 B. The table the entries are in is between half and seven eighths full, so an entry comes
to twice its size at worst.

## 8. What is not there yet

- **A static field found once.** `getstatic` and `putstatic` still find their field by the
  names of its class and of itself each time they run, as `getfield` and `putfield` did.
- **Fields packed by their size.** A `boolean` takes a word of 64 bits (§2).
- **A table in place of the map.** The heap finds an object by hashing its number and
  locking a part of a map. A table indexed by the number would need neither, and generated
  code could get from a reference to its block with one load.
- **Static fields in a block.** Each static field is a value of its own with a lock, as the
  fields of instances were.
