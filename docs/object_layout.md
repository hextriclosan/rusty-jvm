# Object layout

> How an object is kept on the heap: an instance as a block of words, the layout its class has
> for all its instances, and an array. What the collector does with them is in
> [garbage_collection.md](garbage_collection.md).

## 1. The heap at a glance

A reference is a number: an `i32`, zero for null, given out once and never again. The heap
is a map from that number to what it refers to (`vm/heap/heap.rs`).

```mermaid
graph LR
    REF["reference<br/>i32"] --> HEAP["the heap<br/>DashMap&lt;i32, HeapValue&gt;"]
    HEAP --> OBJ["an instance<br/>JavaInstance"]
    HEAP --> ARR["an array<br/>Array"]
    OBJ --> BLOCK["a block of words<br/>header · field · field · …"]
    OBJ -.-> LAYOUT["the Layout of its class<br/>which field is in which word"]
    ARR --> NAME["the name of its type"]
    ARR --> BYTES["its elements<br/>bytes"]

    classDef own fill:#fde2e2,stroke:#c0392b,color:#000
    classDef shared fill:#dff3e4,stroke:#1e8449,color:#000
    class OBJ,ARR,BLOCK,NAME,BYTES own
    class LAYOUT shared
```

Red is there once for every object, green once for every class.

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

The heap's functions take a reference, a class and a name
(`HEAP.get_object_field_value`, `set_object_field_value`,
`compare_and_exchange_object_field`), and are what the interpreter and the natives call.

```mermaid
sequenceDiagram
    participant I as getfield
    participant H as the heap
    participant J as the instance
    participant L as the Layout of its class

    I->>H: get_object_field_value(reference, class, name)
    H->>H: find the entry, its part of the map locked for reading
    H->>J: get_field_value(class, name)
    J->>L: field(class, name)
    L-->>J: word 2, a reference
    J->>J: load word 2, atomically
    J-->>I: the value, as one or two 32-bit chunks
```

- **Values travel as chunks of 32 bits**, as they do on the operand stack: one for a narrow
  field or a reference, two for a `long` or a `double`, the upper one first.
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

An array is the name of its type and its elements as bytes (`Array` in
`vm/heap/java_instance.rs`).

```text
 int[3]     type name "[I"     ┌────────────┬────────────┬────────────┐
                               │ 4 bytes    │ 4 bytes    │ 4 bytes    │
                               └────────────┴────────────┴────────────┘
```

| Elements | Bytes each |
|---|---:|
| `boolean`, `byte` | 1 |
| `char`, `short` | 2 |
| `int`, `float`, a reference | 4 |
| `long`, `double` | 8 |

The length is not kept: it is the number of bytes by the size of an element. Elements are
read under the lock for reading of the array's part of the heap's map and written under the
lock for writing, which is also what makes a compare and swap of an element atomic.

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
| `new Object()` | 16 B | 136 B | `█████▍` |
| two `int` fields | 24 B | 145 B | `█████▊` |
| three references and an `int` | 32 B | 162 B | `██████▍` |
| six fields, over three classes | 40 B | 199 B | `███████▉` |
| twelve fields | 80 B | 257 B | `██████████▎` |
| an `Integer` | 16 B | 136 B | `█████▍` |
| a short `String`, with its `byte[]` | 49 B | 301 B | `████████████` |
| an `ArrayList` of three `Integer`s | 128 B | 872 B | `██████████████████████████████████▉` |
| `new byte[16]` | 32 B | 151 B | `██████` |
| `new int[16]` | 80 B | 221 B | `████████▊` |
| `new Object[16]` | 80 B | 240 B | `█████████▌` |
| `new byte[1024]` | 1 040 B | 1 157 B | `██████████████████████████████████████████████▎` |

A block is 25 B of the process. Where the 145 B of an object with two `int` fields are:

```text
 the entry in the heap's map   ████████████████████████████████████████████▌  about 110 B
 the block: header, x, y       █████████▌                                     24 B
 what the allocator keeps      ████▍                                          the rest
```

An entry is 56 B: the reference, and room for an instance or an array, whichever is larger.
An array is the larger, with its name and its vector, so an instance pays for that room too.
The table the entries are in is between half and seven eighths full.

## 8. What is not there yet

- **An array without a name of its own.** Every array has a `String` with the name of its
  type and a `Vec` for its elements, where the id of its class and a boxed slice would do. It
  makes every entry of the heap's map larger, those of instances included (§7).
- **A field found once.** `getfield` and `putfield` find their field by the names of its
  class and of itself each time they run, and its type again. The word and the kind could be
  kept with the instruction's constant after the first time.
- **Fields packed by their size.** A `boolean` takes a word of 64 bits (§2).
- **Reference numbers used again.** A number is never given out twice, so a program can make
  two billion objects in its life, and the collector's marks are a bit for every number ever
  given out ([garbage_collection.md](garbage_collection.md) §10).
- **A table in place of the map.** The heap finds an object by hashing its number and
  locking a part of a map. A table indexed by the number would need neither, and generated
  code could get from a reference to its block with one load.
- **Static fields in a block.** Each static field is a value of its own with a lock, as the
  fields of instances were.
